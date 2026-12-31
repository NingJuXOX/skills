use crate::{helpers::quote_arg, Win32Error};
use std::{
    cell::RefCell,
    collections::{BTreeMap, HashMap},
    ffi::OsString,
    os::windows::ffi::OsStrExt,
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc, Arc, Mutex, Once,
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};
use win_ui_pilot_protocol::{CoordUnit, LaunchConfig, Rect, WindowInfo};
use windows::{
    core::{PCWSTR, PWSTR},
    Win32::{
        Foundation::{
            CloseHandle, GetLastError, SetLastError, BOOL, COLORREF, ERROR_SUCCESS, HANDLE, HWND, LPARAM, POINT, RECT,
            WAIT_OBJECT_0, WPARAM,
        },
        Graphics::Dwm::{DwmSetWindowAttribute, DWMWA_TRANSITIONS_FORCEDISABLED},
        System::Threading::*,
        UI::{Accessibility::*, HiDpi::*, WindowsAndMessaging::*},
    },
};

static DPI_ONCE: Once = Once::new();

pub(crate) fn ensure_dpi() {
    DPI_ONCE.call_once(|| unsafe {
        // A host application may already have set awareness; ERROR_ACCESS_DENIED is benign.
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    });
}

pub(crate) fn api_error(message: impl Into<String>) -> Win32Error {
    Win32Error::Api(message.into())
}

fn wide(value: &str) -> Result<Vec<u16>, Win32Error> {
    if value.contains('\0') {
        return Err(api_error("Windows strings cannot contain NUL"));
    }
    Ok(value.encode_utf16().chain(Some(0)).collect())
}

fn hwnd(value: isize) -> HWND {
    HWND(value as *mut _)
}

pub(crate) fn window_pid(window: HWND) -> u32 {
    let mut pid = 0;
    unsafe {
        GetWindowThreadProcessId(window, Some(&mut pid));
    }
    pid
}

fn virtual_bounds() -> Rect {
    unsafe {
        let left = GetSystemMetrics(SM_XVIRTUALSCREEN);
        let top = GetSystemMetrics(SM_YVIRTUALSCREEN);
        Rect {
            left,
            top,
            right: left.saturating_add(GetSystemMetrics(SM_CXVIRTUALSCREEN)),
            bottom: top.saturating_add(GetSystemMetrics(SM_CYVIRTUALSCREEN)),
        }
    }
}

fn intersects(rect: &RECT, bounds: &Rect) -> bool {
    rect.left < bounds.right && rect.right > bounds.left && rect.top < bounds.bottom && rect.bottom > bounds.top
}

pub(crate) fn class_name(window: HWND) -> String {
    let mut text = [0; 256];
    let length = unsafe { GetClassNameW(window, &mut text) }.max(0) as usize;
    String::from_utf16_lossy(&text[..length])
}

fn is_target_top_level(window: HWND, pid: u32) -> bool {
    unsafe {
        IsWindow(window).as_bool()
            && window_pid(window) == pid
            && (GetWindowLongPtrW(window, GWL_STYLE) as u32 & WS_CHILD.0) == 0
            && ![
                "IME",
                "MSCTFIME UI",
                "OleMainThreadWndClass",
                "CicMarshalWndClass",
                "SystemUserAdapterWindowClass",
            ]
            .iter()
            .any(|s| class_name(window).eq_ignore_ascii_case(s))
    }
}

struct ForegroundLock;
impl ForegroundLock {
    fn acquire() -> Self {
        unsafe {
            // Windows permits only the foreground process to take this lock. A
            // background automation host gets ACCESS_DENIED; startup flags and
            // the already-installed PID hooks still provide the launch policy.
            let _ = LockSetForegroundWindow(LSFW_LOCK);
        }
        Self
    }
}
impl Drop for ForegroundLock {
    fn drop(&mut self) {
        unsafe {
            let _ = LockSetForegroundWindow(LSFW_UNLOCK);
        }
    }
}

/// A process handle is never obtained by name and never represents an attached process.
struct SpawnedProcess(HANDLE);
impl Drop for SpawnedProcess {
    fn drop(&mut self) {
        unsafe {
            if WaitForSingleObject(self.0, 0) != WAIT_OBJECT_0 {
                let _ = TerminateProcess(self.0, 0);
                let _ = WaitForSingleObject(self.0, 500);
            }
            let _ = CloseHandle(self.0);
        }
    }
}

struct ThreadHandle(HANDLE);
impl Drop for ThreadHandle {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseHandle(self.0);
        }
    }
}

#[derive(Default)]
struct WindowState {
    cloaked: bool,
}

struct HookState {
    pid: u32,
    previous_foreground: isize,
    off_x: i32,
    off_y: i32,
    bounds: Rect,
    stolen: AtomicBool,
    windows: Mutex<HashMap<isize, WindowState>>,
}

impl HookState {
    fn pin(&self, window: HWND, foreground_event: bool) {
        if !is_target_top_level(window, self.pid) {
            return;
        }
        // Focus restoration must also run when another thread holds the cloak lock.
        if foreground_event && window_pid(unsafe { GetForegroundWindow() }) == self.pid {
            self.stolen.store(true, Ordering::Relaxed);
            let previous = hwnd(self.previous_foreground);
            if unsafe { IsWindow(previous) }.as_bool() && window_pid(previous) != self.pid {
                unsafe {
                    let _ = SetForegroundWindow(previous);
                }
            }
        }
        // Out-of-context hooks may reenter. Never block a nested callback on this lock.
        let Ok(mut windows) = self.windows.try_lock() else {
            return;
        };
        let key = window.0 as isize;
        let first = !windows.contains_key(&key);
        let state = windows.entry(key).or_default();
        unsafe {
            if first {
                let disable = 1u32;
                let _ = DwmSetWindowAttribute(
                    window,
                    DWMWA_TRANSITIONS_FORCEDISABLED,
                    (&disable as *const u32).cast(),
                    size_of::<u32>() as u32,
                );
                let style = GetWindowLongPtrW(window, GWL_EXSTYLE);
                SetWindowLongPtrW(
                    window,
                    GWL_EXSTYLE,
                    (style & !(WS_EX_APPWINDOW.0 as isize)) | (WS_EX_NOACTIVATE.0 | WS_EX_TOOLWINDOW.0) as isize,
                );
            }
            let mut rect = RECT::default();
            if GetWindowRect(window, &mut rect).is_ok() && intersects(&rect, &self.bounds) {
                let style = GetWindowLongPtrW(window, GWL_EXSTYLE);
                if IsWindowVisible(window).as_bool() && style & WS_EX_LAYERED.0 as isize == 0 {
                    SetWindowLongPtrW(window, GWL_EXSTYLE, style | WS_EX_LAYERED.0 as isize);
                    // Record before changing alpha, so every exit path can undo the style.
                    state.cloaked = true;
                    let _ = SetLayeredWindowAttributes(window, COLORREF(0), 0, LWA_ALPHA);
                }
                let _ = SetWindowPos(
                    window,
                    HWND_BOTTOM,
                    self.off_x,
                    self.off_y,
                    0,
                    0,
                    SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOOWNERZORDER | SWP_ASYNCWINDOWPOS,
                );
            } else if GetWindowRect(window, &mut rect).is_ok() && !intersects(&rect, &self.bounds) {
                let _ = Self::uncloak(window, state);
            }
        }
    }

    unsafe fn uncloak(window: HWND, state: &mut WindowState) -> Result<(), Win32Error> {
        if state.cloaked {
            let style = GetWindowLongPtrW(window, GWL_EXSTYLE);
            if style & WS_EX_LAYERED.0 as isize != 0 {
                SetLayeredWindowAttributes(window, COLORREF(0), 255, LWA_ALPHA)?;
                SetLastError(ERROR_SUCCESS);
                if SetWindowLongPtrW(window, GWL_EXSTYLE, style & !(WS_EX_LAYERED.0 as isize)) == 0
                    && GetLastError() != ERROR_SUCCESS
                {
                    return Err(windows::core::Error::from_win32().into());
                }
            }
            state.cloaked = false;
        }
        Ok(())
    }

    fn restore_offscreen_cloaks(&self) -> Result<(), Win32Error> {
        let mut windows = self.windows.lock().unwrap_or_else(|p| p.into_inner());
        let mut failure = None;
        for (&key, state) in windows.iter_mut() {
            let window = hwnd(key);
            if !is_target_top_level(window, self.pid) {
                continue;
            }
            unsafe {
                let mut rect = RECT::default();
                if GetWindowRect(window, &mut rect).is_ok() && !intersects(&rect, &self.bounds) {
                    if let Err(error) = Self::uncloak(window, state) {
                        failure = Some(error);
                    }
                }
            }
        }
        failure.map_or(Ok(()), Err)
    }
}

thread_local! { static HOOK_STATE: RefCell<Option<Arc<HookState>>> = const { RefCell::new(None) }; }

unsafe extern "system" fn event_callback(
    _hook: HWINEVENTHOOK,
    event: u32,
    window: HWND,
    object: i32,
    child: i32,
    _thread: u32,
    _time: u32,
) {
    // No Rust unwind is allowed to cross the Win32 callback boundary.
    let _ = std::panic::catch_unwind(|| {
        if event != EVENT_SYSTEM_FOREGROUND && (object != OBJID_WINDOW.0 || child != 0) {
            return;
        }
        let state = HOOK_STATE.with(|s| s.borrow().clone());
        if let Some(state) = state {
            state.pin(window, event == EVENT_SYSTEM_FOREGROUND);
        }
    });
}

struct Registrations(Vec<HWINEVENTHOOK>);
impl Drop for Registrations {
    fn drop(&mut self) {
        for hook in self.0.drain(..) {
            unsafe {
                let _ = UnhookWinEvent(hook);
            }
        }
        HOOK_STATE.with(|s| {
            s.replace(None);
        });
    }
}

struct HookThread {
    id: u32,
    thread: Option<JoinHandle<()>>,
    state: Arc<HookState>,
}
impl HookThread {
    fn start(state: Arc<HookState>) -> Result<Self, Win32Error> {
        let (tx, rx) = mpsc::sync_channel(1);
        let thread_state = Arc::clone(&state);
        let thread = thread::Builder::new()
            .name("win-ui-pilot-events".into())
            .spawn(move || unsafe {
                ensure_dpi();
                let mut message = MSG::default();
                // Create the queue before publishing the thread ID to PostThreadMessageW.
                let _ = PeekMessageW(&mut message, None, 0, 0, PM_NOREMOVE);
                HOOK_STATE.with(|s| {
                    s.replace(Some(thread_state.clone()));
                });
                let mut hooks = Registrations(Vec::new());
                for event in [
                    EVENT_OBJECT_CREATE,
                    EVENT_OBJECT_SHOW,
                    EVENT_OBJECT_LOCATIONCHANGE,
                    EVENT_SYSTEM_FOREGROUND,
                ] {
                    let hook = SetWinEventHook(
                        event,
                        event,
                        None,
                        Some(event_callback),
                        thread_state.pid,
                        0,
                        WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS,
                    );
                    if hook.0.is_null() {
                        let _ = tx.send(Err(windows::core::Error::from_win32().to_string()));
                        return;
                    }
                    hooks.0.push(hook);
                }
                if tx.send(Ok(GetCurrentThreadId())).is_err() {
                    return;
                }
                while GetMessageW(&mut message, None, 0, 0).0 > 0 {
                    let _ = TranslateMessage(&message);
                    DispatchMessageW(&message);
                }
            })
            .map_err(|e| api_error(format!("start WinEvent thread: {e}")))?;
        match rx.recv() {
            Ok(Ok(id)) => Ok(Self { id, thread: Some(thread), state }),
            result => {
                let _ = thread.join();
                Err(api_error(format!("install WinEvent hooks: {result:?}")))
            }
        }
    }
}
impl Drop for HookThread {
    fn drop(&mut self) {
        unsafe {
            let _ = PostThreadMessageW(self.id, WM_QUIT, WPARAM(0), LPARAM(0));
        }
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

pub struct OffScreenHost {
    pub(crate) hwnd: HWND,
    pub(crate) pid: u32,
    hook: Option<HookThread>,
    process: Option<SpawnedProcess>,
}

fn environment(overrides: &[(String, String)]) -> Result<Option<Vec<u16>>, Win32Error> {
    if overrides.is_empty() {
        return Ok(None);
    }
    let mut vars: BTreeMap<String, (OsString, OsString)> = std::env::vars_os()
        .map(|(k, v)| (k.to_string_lossy().to_uppercase(), (k, v)))
        .collect();
    for (key, value) in overrides {
        if key.is_empty() || key.contains(['=', '\0']) || value.contains('\0') {
            return Err(api_error("invalid environment override"));
        }
        vars.insert(key.to_uppercase(), (key.into(), value.into()));
    }
    let mut block = Vec::new();
    for (_, (key, value)) in vars {
        block.extend(key.encode_wide());
        block.push('=' as u16);
        block.extend(value.encode_wide());
        block.push(0);
    }
    block.push(0);
    Ok(Some(block))
}

struct WindowSearch {
    pid: u32,
    hidden_main: bool,
    best: HWND,
    area: i64,
}
unsafe extern "system" fn enum_window(window: HWND, parameter: LPARAM) -> BOOL {
    let search = &mut *(parameter.0 as *mut WindowSearch);
    if is_target_top_level(window, search.pid)
        && if search.hidden_main {
            // Only a regular, unowned application window can be revealed.
            // Never promote message sinks, tray helpers, or owned dialogs.
            !IsWindowVisible(window).as_bool()
                && GetWindow(window, GW_OWNER).is_err()
                && (GetWindowLongPtrW(window, GWL_STYLE) as u32 & WS_CAPTION.0) == WS_CAPTION.0
        } else {
            IsWindowVisible(window).as_bool()
        }
    {
        let mut rect = RECT::default();
        if GetWindowRect(window, &mut rect).is_ok() {
            let width = i64::from(rect.right) - i64::from(rect.left);
            let height = i64::from(rect.bottom) - i64::from(rect.top);
            let area = width.saturating_mul(height);
            if width > 32 && height > 32 && area > search.area {
                search.best = window;
                search.area = area;
            }
        }
    }
    BOOL(1)
}

fn largest_window(pid: u32, hidden_main: bool) -> Result<HWND, Win32Error> {
    let mut search = WindowSearch { pid, hidden_main, best: HWND::default(), area: 0 };
    unsafe {
        EnumWindows(Some(enum_window), LPARAM((&mut search as *mut WindowSearch) as isize))?;
    }
    if search.best.0.is_null() {
        Err(api_error(format!("no visible top-level window for PID {pid}")))
    } else {
        Ok(search.best)
    }
}

impl OffScreenHost {
    pub fn launch(cfg: &LaunchConfig) -> Result<Self, Win32Error> {
        ensure_dpi();
        let previous = unsafe { GetForegroundWindow() };
        let bounds = virtual_bounds();
        let off_x = bounds.right.saturating_add(1600);
        let off_y = bounds.top;
        if cfg.exe.is_empty() {
            return Err(api_error("executable is empty"));
        }
        let command = std::iter::once(&cfg.exe)
            .chain(cfg.args.iter())
            .map(|s| quote_arg(s))
            .collect::<Vec<_>>()
            .join(" ");
        let mut command = wide(&command)?;
        let cwd = cfg.cwd.as_deref().map(wide).transpose()?;
        let env = environment(&cfg.env)?;
        let mut startup = STARTUPINFOW { cb: size_of::<STARTUPINFOW>() as u32, ..Default::default() };
        let mut flags = CREATE_SUSPENDED | CREATE_UNICODE_ENVIRONMENT;
        if cfg.offscreen {
            flags |= CREATE_NO_WINDOW;
            startup.dwFlags = STARTF_USEPOSITION | STARTF_USESHOWWINDOW;
            startup.dwX = off_x as u32;
            startup.dwY = off_y as u32;
            // A centered first ShowWindow can beat an out-of-process event
            // hook. Suppress it, including any concurrent startup DPI layout.
            startup.wShowWindow = SW_HIDE.0 as u16;
        }
        let _foreground_lock = cfg.offscreen.then(ForegroundLock::acquire);
        let mut info = PROCESS_INFORMATION::default();
        unsafe {
            CreateProcessW(
                // A null application name enables Windows executable search for
                // bare names. The quoted first token removes path ambiguity.
                PCWSTR::null(),
                PWSTR(command.as_mut_ptr()),
                None,
                None,
                false,
                flags,
                env.as_ref().map(|e| e.as_ptr().cast()),
                PCWSTR(cwd.as_ref().map_or(std::ptr::null(), |s| s.as_ptr())),
                &startup,
                &mut info,
            )?;
        }
        let main_thread = ThreadHandle(info.hThread);
        let mut host =
            Self { hwnd: HWND::default(), pid: info.dwProcessId, hook: None, process: Some(SpawnedProcess(info.hProcess)) };
        if cfg.offscreen {
            host.hook = Some(HookThread::start(Arc::new(HookState {
                pid: host.pid,
                previous_foreground: previous.0 as isize,
                off_x,
                off_y,
                bounds,
                stolen: AtomicBool::new(false),
                windows: Mutex::new(HashMap::new()),
            }))?);
        }
        if unsafe { ResumeThread(main_thread.0) } == u32::MAX {
            return Err(windows::core::Error::from_win32().into());
        }
        drop(main_thread);
        let start = Instant::now();
        let mut candidate = None;
        loop {
            if unsafe { WaitForSingleObject(info.hProcess, 0) } == WAIT_OBJECT_0 {
                return Err(api_error("spawned process exited before its window appeared"));
            }
            if let Ok(window) = largest_window(host.pid, false) {
                host.hwnd = window;
                break;
            }
            if cfg.offscreen {
                let hidden = largest_window(host.pid, true).ok();
                if let Some(window) = hidden {
                    let (prior, since) = candidate.get_or_insert((window, Instant::now()));
                    if *prior != window {
                        candidate = Some((window, Instant::now()));
                    } else if since.elapsed() >= Duration::from_millis(40)
                        // Console-subsystem and multi-threaded GUI hosts may
                        // never signal process input-idle. Probe this HWND.
                        && unsafe {
                            SendMessageTimeoutW(window, WM_NULL, WPARAM(0), LPARAM(0),
                                SMTO_ABORTIFHUNG | SMTO_ERRORONEXIT, 20, None)
                        }.0 != 0
                    {
                        host.hwnd = window;
                        host.reveal_offscreen()?;
                        break;
                    }
                } else {
                    candidate = None;
                }
            }
            if start.elapsed() >= Duration::from_millis(cfg.timeout_ms) {
                return Err(api_error(format!("timed out waiting for PID {} window", host.pid)));
            }
            thread::sleep(Duration::from_millis(10));
        }
        if let Some((w, h)) = cfg.initial_size {
            host.resize_window(w, h, CoordUnit::Physical)?;
        }
        if let Some(hook) = &host.hook {
            hook.state.pin(host.hwnd, true);
        }
        // Keep checking for early exit during the initial render wait.
        if unsafe { WaitForSingleObject(info.hProcess, cfg.initial_wait_ms.min(u64::from(u32::MAX - 1)) as u32) } == WAIT_OBJECT_0
        {
            return Err(api_error("spawned process exited during initial wait"));
        }
        // Splash screens can disappear during the initial render wait.
        let final_window = largest_window(host.pid, false)?;
        if final_window != host.hwnd {
            host.hwnd = final_window;
            if let Some((w, h)) = cfg.initial_size {
                host.resize_window(w, h, CoordUnit::Physical)?;
            }
        }
        host.prepare_capture()?;
        Ok(host)
    }

    pub fn attach(pid: u32) -> Result<Self, Win32Error> {
        ensure_dpi();
        if pid == 0 {
            return Err(api_error("PID must be nonzero"));
        }
        Ok(Self { hwnd: largest_window(pid, false)?, pid, hook: None, process: None })
    }

    fn reveal_offscreen(&self) -> Result<(), Win32Error> {
        let hook = self.hook.as_ref().ok_or_else(|| api_error("missing off-screen guard"))?;
        self.prepare_capture()?;
        // SAFETY: prepare_capture verified the PID and completed the move.
        // Repeat the off-screen coordinates in the same request as the show.
        unsafe {
            let style = GetWindowLongPtrW(self.hwnd, GWL_EXSTYLE) as u32;
            if style & WS_EX_NOACTIVATE.0 == 0 || style & WS_EX_APPWINDOW.0 != 0 {
                return Err(api_error("target refused non-activating window style"));
            }
            SetWindowPos(
                self.hwnd,
                HWND_BOTTOM,
                hook.state.off_x,
                hook.state.off_y,
                0,
                0,
                SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOOWNERZORDER | SWP_SHOWWINDOW,
            )?;
        }
        self.prepare_capture()
    }

    pub(crate) fn validate(&self) -> Result<(), Win32Error> {
        ensure_dpi();
        if !unsafe { IsWindow(self.hwnd) }.as_bool() || window_pid(self.hwnd) != self.pid {
            return Err(api_error("target window no longer exists or belongs to a different process"));
        }
        Ok(())
    }

    pub(crate) fn prepare_capture(&self) -> Result<(), Win32Error> {
        self.validate()?;
        if let Some(hook) = &self.hook {
            hook.state.pin(self.hwnd, true);
            unsafe {
                SetWindowPos(
                    self.hwnd,
                    HWND_BOTTOM,
                    hook.state.off_x,
                    hook.state.off_y,
                    0,
                    0,
                    SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOOWNERZORDER,
                )?;
                let mut rect = RECT::default();
                GetWindowRect(self.hwnd, &mut rect)?;
                if intersects(&rect, &hook.state.bounds) {
                    return Err(api_error("target refused off-screen placement"));
                }
            }
            hook.state.restore_offscreen_cloaks()?;
        }
        Ok(())
    }

    pub(crate) fn client_metrics(&self) -> Result<(u32, u32, u32), Win32Error> {
        self.validate()?;
        let mut rect = RECT::default();
        unsafe {
            GetClientRect(self.hwnd, &mut rect)?;
            let dpi = GetDpiForWindow(self.hwnd);
            Ok((
                rect.right.saturating_sub(rect.left).max(0) as u32,
                rect.bottom.saturating_sub(rect.top).max(0) as u32,
                if dpi == 0 { 96 } else { dpi },
            ))
        }
    }

    pub fn window_info(&self) -> Result<WindowInfo, Win32Error> {
        let (client_width, client_height, dpi) = self.client_metrics()?;
        unsafe {
            let mut rect = RECT::default();
            GetWindowRect(self.hwnd, &mut rect)?;
            let mut title = vec![0; (GetWindowTextLengthW(self.hwnd).max(0) as usize + 1).min(65536)];
            let length = GetWindowTextW(self.hwnd, &mut title).max(0) as usize;
            Ok(WindowInfo {
                hwnd: self.hwnd.0 as isize,
                pid: self.pid,
                title: String::from_utf16_lossy(&title[..length]),
                class_name: class_name(self.hwnd),
                window_rect: Rect { left: rect.left, top: rect.top, right: rect.right, bottom: rect.bottom },
                client_width,
                client_height,
                dpi,
                scale_factor: f64::from(dpi) / 96.0,
                offscreen: !intersects(&rect, &virtual_bounds()),
            })
        }
    }

    pub fn focus_stolen(&self) -> bool {
        self.hook.as_ref().is_some_and(|h| h.state.stolen.load(Ordering::Relaxed))
    }

    pub(crate) fn client_origin(&self) -> Result<POINT, Win32Error> {
        self.validate()?;
        let mut point = POINT::default();
        unsafe {
            windows::Win32::Graphics::Gdi::ClientToScreen(self.hwnd, &mut point).ok()?;
        }
        Ok(point)
    }
}

impl Drop for OffScreenHost {
    fn drop(&mut self) {
        // Keep the guard alive through shutdown. A closing window can move
        // itself back to a saved position or open another window.
        if let Some(process) = &self.process {
            unsafe {
                if IsWindow(self.hwnd).as_bool() && window_pid(self.hwnd) == self.pid {
                    let _ = PostMessageW(self.hwnd, WM_CLOSE, WPARAM(0), LPARAM(0));
                    let _ = WaitForSingleObject(process.0, 250);
                }
            }
        }
        // SpawnedProcess handles timeout/error paths and terminates only this handle.
        drop(self.process.take());
        drop(self.hook.take());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Executed in a separate copy of this test executable by native_lifecycle_smoke.
    #[test]
    fn child_window_fixture() {
        if std::env::var_os("WIN_UI_PILOT_NATIVE_FIXTURE").is_none() {
            return;
        }
        match std::env::var("WIN_UI_PILOT_FIXTURE_MODE").as_deref() {
            Ok("exit") => return,
            Ok("no_window") => {
                thread::sleep(Duration::from_secs(10));
                return;
            }
            _ => {}
        }
        ensure_dpi();
        use windows::{
            core::w,
            Win32::{
                Foundation::{HINSTANCE, LRESULT},
                Graphics::Gdi::{FillRect, GetStockObject, HBRUSH, HDC, WHITE_BRUSH},
                System::LibraryLoader::GetModuleHandleW,
            },
        };
        thread_local! { static TEXT: RefCell<Vec<u16>> = const { RefCell::new(Vec::new()) }; }
        unsafe extern "system" fn procedure(window: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
            match message {
                WM_WINDOWPOSCHANGED => {
                    let mut rect = RECT::default();
                    if IsWindowVisible(window).as_bool() && GetWindowRect(window, &mut rect).is_ok() {
                        let key = windows::core::w!("FixtureVisiblePlacement");
                        if intersects(&rect, &virtual_bounds()) {
                            let _ = SetPropW(window, key, HANDLE(std::ptr::without_provenance_mut(2)));
                        } else if GetPropW(window, key).0.is_null() {
                            let _ = SetPropW(window, key, HANDLE(std::ptr::without_provenance_mut(1)));
                        }
                    }
                    DefWindowProcW(window, message, w, l)
                }
                WM_MOUSEMOVE => {
                    let _ = SetPropW(window, windows::core::w!("FixtureMouseMove"), HANDLE(l.0 as *mut _));
                    LRESULT(0)
                }
                WM_MOUSEWHEEL => {
                    let _ = SetPropW(window, windows::core::w!("FixtureWheelPoint"), HANDLE(l.0 as *mut _));
                    let _ = SetPropW(window, windows::core::w!("FixtureWheelDelta"), HANDLE(w.0 as *mut _));
                    LRESULT(0)
                }
                WM_LBUTTONDOWN | WM_RBUTTONDOWN | WM_MBUTTONDOWN | WM_LBUTTONDBLCLK | WM_RBUTTONDBLCLK | WM_MBUTTONDBLCLK => {
                    let count = GetPropW(window, windows::core::w!("FixtureClicks")).0 as usize;
                    let _ = SetPropW(window, windows::core::w!("FixtureClicks"), HANDLE((count + 1) as *mut _));
                    LRESULT(0)
                }
                WM_CHAR => {
                    TEXT.with(|text| {
                        let mut text = text.borrow_mut();
                        text.push(w.0 as u16);
                        let title: Vec<u16> = text.iter().copied().chain(Some(0)).collect();
                        let _ = SetWindowTextW(window, PCWSTR(title.as_ptr()));
                    });
                    LRESULT(0)
                }
                WM_PRINT | WM_PRINTCLIENT => {
                    let rect = RECT { left: 0, top: 0, right: 4096, bottom: 4096 };
                    FillRect(HDC(w.0 as *mut _), &rect, HBRUSH(GetStockObject(WHITE_BRUSH).0));
                    LRESULT(0)
                }
                WM_CLOSE => {
                    if std::env::var("WIN_UI_PILOT_FIXTURE_MODE").as_deref() == Ok("ignore_close") {
                        return LRESULT(0);
                    }
                    let _ = DestroyWindow(window);
                    LRESULT(0)
                }
                WM_DESTROY => {
                    PostQuitMessage(0);
                    LRESULT(0)
                }
                _ => DefWindowProcW(window, message, w, l),
            }
        }
        unsafe {
            let instance = HINSTANCE(GetModuleHandleW(None).unwrap().0);
            let class = WNDCLASSW {
                lpfnWndProc: Some(procedure),
                hInstance: instance,
                lpszClassName: w!("WinUiPilotNativeFixture"),
                ..Default::default()
            };
            assert_ne!(RegisterClassW(&class), 0);
            let window = CreateWindowExW(
                WINDOW_EX_STYLE(0),
                class.lpszClassName,
                w!("Win32 fixture"),
                WS_OVERLAPPEDWINDOW,
                100,
                100,
                320,
                240,
                None,
                None,
                instance,
                None,
            )
            .unwrap();
            // Simulate a GUI that sets its own centered coordinates after ShowWindow.
            let _ = ShowWindow(window, SW_SHOW);
            SetWindowPos(window, HWND::default(), 100, 100, 0, 0, SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOZORDER).unwrap();
            let mut message = MSG::default();
            while GetMessageW(&mut message, None, 0, 0).0 > 0 {
                // Deliberately no TranslateMessage: the library supplies WM_CHAR.
                DispatchMessageW(&message);
            }
        }
    }

    fn fixture_config() -> LaunchConfig {
        LaunchConfig {
            exe: std::env::current_exe().unwrap().to_string_lossy().into_owned(),
            args: vec![
                "--exact".into(),
                "host::tests::child_window_fixture".into(),
                "--nocapture".into(),
            ],
            cwd: None,
            env: vec![("WIN_UI_PILOT_NATIVE_FIXTURE".into(), "1".into())],
            offscreen: true,
            timeout_ms: 5000,
            initial_wait_ms: 50,
            initial_size: Some((400, 300)),
        }
    }

    #[test]
    fn native_lifecycle_smoke() {
        use crate::helpers::pack_point;
        use win_ui_pilot_protocol::MouseButton;
        use windows::core::w;
        let cfg = fixture_config();
        ensure_dpi();
        let previous = unsafe { GetForegroundWindow() };
        let mut pointer_before = POINT::default();
        unsafe {
            GetCursorPos(&mut pointer_before).unwrap();
        }
        let host = OffScreenHost::launch(&cfg).unwrap();
        let info = host.window_info().unwrap();
        assert!(info.offscreen);
        assert_eq!(
            unsafe { GetPropW(host.hwnd, w!("FixtureVisiblePlacement")) }.0 as usize,
            1,
            "a visible frame intersected the desktop or no placement was observed"
        );
        assert_eq!((info.window_rect.width(), info.window_rect.height()), (400, 300));
        assert_eq!(unsafe { GetForegroundWindow() }, previous);
        assert!(!host.focus_stolen());
        unsafe {
            let style = GetWindowLongPtrW(host.hwnd, GWL_EXSTYLE) as u32;
            assert_ne!(style & WS_EX_NOACTIVATE.0, 0);
            assert_ne!(style & WS_EX_TOOLWINDOW.0, 0);
            assert_eq!(style & WS_EX_LAYERED.0, 0);
        }
        let attached = OffScreenHost::attach(info.pid).unwrap();
        drop(attached);
        let frame = host.capture_frame().unwrap();
        assert_eq!((frame.width, frame.height), (400, 300));
        assert_eq!(frame.rgba.len(), 400 * 300 * 4);
        assert!(frame.rgba.iter().any(|&b| b != 0));
        // Non-client painting can provide genuine mixed alpha; preserve it.
        assert!(frame.rgba.as_chunks::<4>().0.iter().any(|p| p[3] != 0));
        host.send_text("A😀").unwrap();
        host.send_key("b", &[]).unwrap();
        host.send_key("c", &["Ctrl".into()]).unwrap();
        let until = Instant::now();
        while host.window_info().unwrap().title != "A😀b" {
            assert!(until.elapsed() < Duration::from_secs(2), "waiting for text");
            thread::sleep(Duration::from_millis(5));
        }
        let nodes = host.query_uia_tree(0).unwrap();
        assert_eq!(nodes.len(), 1);
        assert_eq!(nodes[0].depth, 0);
        let mut selector = win_ui_pilot_protocol::UiaSelector { name: Some("a😀B".into()), ..Default::default() };
        assert!(host.find_uia_element(&selector).unwrap().is_some());
        selector.index = 1;
        assert!(host.find_uia_element(&selector).unwrap().is_none());
        host.send_mouse_move(12.0, 13.0, CoordUnit::Physical).unwrap();
        let until = Instant::now();
        while unsafe { GetPropW(host.hwnd, w!("FixtureMouseMove")) }.0 as isize != pack_point(12, 13) {
            assert!(
                until.elapsed() < Duration::from_secs(2),
                "move property = {}",
                unsafe { GetPropW(host.hwnd, w!("FixtureMouseMove")) }.0 as isize
            );
            thread::sleep(Duration::from_millis(5));
        }
        host.send_click(0.5, 0.5, CoordUnit::Relative, MouseButton::Left, true)
            .unwrap();
        host.send_click(10.0, 15.0, CoordUnit::Logical, MouseButton::Right, false)
            .unwrap();
        host.send_click(10.0, 15.0, CoordUnit::Physical, MouseButton::Middle, false)
            .unwrap();
        host.send_wheel(12.0, 13.0, CoordUnit::Physical, -120).unwrap();
        let origin = host.client_origin().unwrap();
        let until = Instant::now();
        while unsafe { GetPropW(host.hwnd, w!("FixtureWheelPoint")) }.0 as isize != pack_point(origin.x + 12, origin.y + 13) {
            assert!(until.elapsed() < Duration::from_secs(2));
            thread::sleep(Duration::from_millis(5));
        }
        unsafe {
            assert_eq!(GetPropW(host.hwnd, w!("FixtureWheelDelta")).0 as usize, (-120i16 as u16 as usize) << 16);
            assert_eq!(GetPropW(host.hwnd, w!("FixtureClicks")).0 as usize, 4);
        }
        let strip = host.capture_filmstrip(35, 20).unwrap();
        assert_eq!(strip[0].0, 0);
        assert!(strip.last().unwrap().0 >= 35);
        assert!(host.capture_filmstrip(1, 0).is_err());
        assert!(host.resize_window(1, 1, CoordUnit::Relative).is_err());
        assert!(host.send_key("bad key", &[]).is_err());
        assert!(host.send_key("a", &["bad modifier".into()]).is_err());
        let mut pointer_after = POINT::default();
        unsafe {
            GetCursorPos(&mut pointer_after).unwrap();
        }
        assert_eq!((pointer_before.x, pointer_before.y), (pointer_after.x, pointer_after.y));
        assert_eq!(unsafe { GetForegroundWindow() }, previous);
        let window = host.hwnd;
        let process = unsafe { OpenProcess(PROCESS_SYNCHRONIZE, false, info.pid).unwrap() };
        drop(host);
        unsafe {
            assert_eq!(WaitForSingleObject(process, 1000), WAIT_OBJECT_0);
            let _ = CloseHandle(process);
            assert!(!IsWindow(window).as_bool());
        }
        assert!(OffScreenHost::attach(info.pid).is_err());
    }

    #[test]
    fn spawned_process_ignoring_close_is_terminated_by_owned_handle() {
        let mut cfg = fixture_config();
        cfg.env.push(("WIN_UI_PILOT_FIXTURE_MODE".into(), "ignore_close".into()));
        let host = OffScreenHost::launch(&cfg).unwrap();
        let process = unsafe { OpenProcess(PROCESS_SYNCHRONIZE, false, host.pid).unwrap() };
        drop(host);
        unsafe {
            assert_eq!(WaitForSingleObject(process, 1000), WAIT_OBJECT_0);
            let _ = CloseHandle(process);
        }
    }

    #[test]
    fn spawned_exit_and_window_timeout_return_errors() {
        let mut cfg = fixture_config();
        cfg.env.push(("WIN_UI_PILOT_FIXTURE_MODE".into(), "exit".into()));
        let result = OffScreenHost::launch(&cfg);
        assert!(matches!(result, Err(Win32Error::Api(message)) if message.contains("exited")));
        cfg.env.last_mut().unwrap().1 = "no_window".into();
        cfg.timeout_ms = 30;
        let start = Instant::now();
        let result = OffScreenHost::launch(&cfg);
        assert!(matches!(result, Err(Win32Error::Api(message)) if message.contains("timed out")));
        assert!(start.elapsed() < Duration::from_secs(3));
    }

    #[test]
    fn invalid_launch_and_attach_are_safe() {
        assert!(OffScreenHost::attach(0).is_err());
        assert!(OffScreenHost::attach(u32::MAX).is_err());
        let cfg = LaunchConfig {
            exe: "".into(),
            args: vec![],
            cwd: None,
            env: vec![],
            offscreen: true,
            timeout_ms: 1,
            initial_wait_ms: 0,
            initial_size: None,
        };
        assert!(OffScreenHost::launch(&cfg).is_err());
        assert!(wide("bad\0argument").is_err());
    }

    #[test]
    fn environment_merges_without_mutating_parent_and_rejects_invalid_names() {
        let block = environment(&[
            ("WIN_UI_PILOT_TEST_ENV".into(), "值".into()),
            ("win_ui_pilot_test_env".into(), "override".into()),
        ])
        .unwrap()
        .unwrap();
        assert_eq!(&block[block.len() - 2..], &[0, 0]);
        let text = String::from_utf16_lossy(&block);
        assert!(text.contains("win_ui_pilot_test_env=override\0"));
        assert!(!text.contains("WIN_UI_PILOT_TEST_ENV="));
        assert!(environment(&[("bad=name".into(), "x".into())]).is_err());
        assert!(environment(&[("x".into(), "bad\0value".into())]).is_err());
        assert!(environment(&[]).unwrap().is_none());
    }
}
