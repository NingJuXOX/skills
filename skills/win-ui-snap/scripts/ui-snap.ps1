#Requires -Version 5.1
<#
.SYNOPSIS
    以 DPI 感知方式无打扰截取 Windows 桌面程序顶层窗口 PNG。

.DESCRIPTION
    默认通过 STARTUPINFO 请求首次显示时隐藏窗口，安装目标进程的窗口事件钩子，
    确认主窗口已经移到屏外后再无激活显示。对普通窗口保持完全透明直到关闭。
    不自动切换到可见桌面截屏。-ProcessId 仅截取已存在的可见窗口。

.EXAMPLE
    powershell -NoProfile -File .\scripts\ui-snap.ps1 -Exe .\app.exe -Out .\snap.png
    pwsh -NoProfile -File .\scripts\ui-snap.ps1 -Exe .\app.exe -Arguments @('--demo') -WaitMs 1200
    pwsh -NoProfile -File .\scripts\ui-snap.ps1 -Exe .\app.exe -OnScreen
    pwsh -NoProfile -File .\scripts\ui-snap.ps1 -ProcessId 12345 -Out .\existing.png
#>
param(
    [string]$Exe,
    [int]$ProcessId = 0,
    [string]$Out = (Join-Path ([System.IO.Path]::GetTempPath()) 'ui-snap.png'),
    [string[]]$Arguments = @(),
    [int]$WaitMs = 900,
    [int]$TimeoutMs = 10000,
    [switch]$OnScreen,
    [switch]$KeepOpen
)

$ErrorActionPreference = 'Stop'

if ($ProcessId -le 0 -and [string]::IsNullOrWhiteSpace($Exe)) {
    Write-Error 'Must specify either -Exe <path> or -ProcessId <pid>.'
    exit 2
}
if (-not [string]::IsNullOrWhiteSpace($Exe) -and -not (Test-Path -LiteralPath $Exe -PathType Leaf)) {
    Write-Error "Executable not found: $Exe"
    exit 2
}

Add-Type -AssemblyName System.Drawing

if (-not ('WinUiSnapNative' -as [type])) {
    Add-Type -TypeDefinition @'
using System;
using System.Collections.Generic;
using System.Runtime.InteropServices;
using System.Text;
using System.Threading;

public static class WinUiSnapNative {
    public delegate bool EnumWindowsProc(IntPtr hWnd, IntPtr lParam);
    public delegate void WinEventDelegate(
        IntPtr hWinEventHook,
        uint eventType,
        IntPtr hwnd,
        int idObject,
        int idChild,
        uint dwEventThread,
        uint dwmsEventTime
    );

    [StructLayout(LayoutKind.Sequential)]
    public struct RECT {
        public int Left;
        public int Top;
        public int Right;
        public int Bottom;
    }

    [StructLayout(LayoutKind.Sequential)]
    public struct POINT {
        public int X;
        public int Y;
    }

    [StructLayout(LayoutKind.Sequential)]
    public struct MSG {
        public IntPtr hwnd;
        public uint message;
        public IntPtr wParam;
        public IntPtr lParam;
        public uint time;
        public POINT pt;
    }

    [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode)]
    public struct STARTUPINFO {
        public uint cb;
        public string lpReserved;
        public string lpDesktop;
        public string lpTitle;
        public int dwX;
        public int dwY;
        public int dwXSize;
        public int dwYSize;
        public uint dwXCountChars;
        public uint dwYCountChars;
        public uint dwFillAttribute;
        public uint dwFlags;
        public short wShowWindow;
        public short cbReserved2;
        public IntPtr lpReserved2;
        public IntPtr hStdInput;
        public IntPtr hStdOutput;
        public IntPtr hStdError;
    }

    [StructLayout(LayoutKind.Sequential)]
    public struct PROCESS_INFORMATION {
        public IntPtr hProcess;
        public IntPtr hThread;
        public uint dwProcessId;
        public uint dwThreadId;
    }

    public const uint CREATE_SUSPENDED     = 0x00000004;
    public const uint STARTF_USESHOWWINDOW = 0x00000001;
    public const uint STARTF_USEPOSITION   = 0x00000004;
    public const short SW_HIDE             = 0;
    public const uint SWP_SHOWWINDOW       = 0x0040;
    public const uint GW_OWNER            = 4;

    public static readonly IntPtr HWND_BOTTOM = new IntPtr(1);
    public const uint SWP_NOSIZE         = 0x0001;
    public const uint SWP_NOACTIVATE     = 0x0010;
    public const uint SWP_FRAMECHANGED   = 0x0020;
    public const uint SWP_NOOWNERZORDER  = 0x0200;
    public const uint SWP_ASYNCWINDOWPOS = 0x4000;

    public const int GWL_STYLE           = -16;
    public const int GWL_EXSTYLE         = -20;
    public const int WS_CHILD            = 0x40000000;
    public const int WS_EX_TOOLWINDOW    = 0x00000080;
    public const int WS_EX_LAYERED       = 0x00080000;
    public const int WS_EX_NOACTIVATE    = 0x08000000;
    public const uint LWA_ALPHA          = 0x00000002;

    public const uint LSFW_LOCK          = 1;
    public const uint LSFW_UNLOCK        = 2;

    public const int SM_XVIRTUALSCREEN  = 76;
    public const int SM_YVIRTUALSCREEN  = 77;
    public const int SM_CXVIRTUALSCREEN = 78;
    public const int SM_CYVIRTUALSCREEN = 79;

    public const uint DWMWA_TRANSITIONS_FORCEDISABLED = 3;

    public const uint EVENT_SYSTEM_FOREGROUND     = 0x0003;
    public const uint EVENT_OBJECT_CREATE         = 0x8000;
    public const uint EVENT_OBJECT_SHOW           = 0x8002;
    public const uint EVENT_OBJECT_LOCATIONCHANGE = 0x800B;
    public const uint WINEVENT_OUTOFCONTEXT       = 0x0000;
    public const uint WINEVENT_SKIPOWNPROCESS     = 0x0002;
    public const int OBJID_WINDOW                 = 0;
    public const int CHILDID_SELF                 = 0;
    public const uint WM_QUIT                     = 0x0012;
    public const uint PM_NOREMOVE                 = 0x0000;

    [DllImport("user32.dll")]
    public static extern bool SetProcessDpiAwarenessContext(IntPtr value);

    [DllImport("user32.dll")]
    public static extern int GetSystemMetrics(int nIndex);

    [DllImport("user32.dll")]
    public static extern IntPtr GetForegroundWindow();

    [DllImport("user32.dll")]
    public static extern bool SetForegroundWindow(IntPtr hWnd);

    [DllImport("user32.dll")]
    public static extern bool LockSetForegroundWindow(uint uLockCode);

    [DllImport("user32.dll", CharSet = CharSet.Unicode)]
    public static extern int GetWindowLongW(IntPtr hWnd, int nIndex);

    [DllImport("user32.dll", CharSet = CharSet.Unicode)]
    public static extern int SetWindowLongW(IntPtr hWnd, int nIndex, int dwNewLong);

    [DllImport("user32.dll")]
    public static extern bool SetLayeredWindowAttributes(IntPtr hWnd, uint crKey, byte bAlpha, uint dwFlags);

    [DllImport("user32.dll")]
    public static extern bool GetLayeredWindowAttributes(IntPtr hwnd, out uint color, out byte alpha, out uint flags);

    [DllImport("user32.dll", CharSet = CharSet.Unicode)]
    public static extern int GetClassNameW(IntPtr hWnd, StringBuilder lpClassName, int nMaxCount);

    [DllImport("user32.dll")]
    public static extern bool IsWindow(IntPtr hWnd);

    [DllImport("user32.dll")]
    public static extern IntPtr GetWindow(IntPtr hWnd, uint cmd);

    [DllImport("user32.dll")]
    public static extern bool EnumWindows(EnumWindowsProc lpEnumFunc, IntPtr lParam);

    [DllImport("user32.dll")]
    public static extern uint GetWindowThreadProcessId(IntPtr hWnd, out uint lpdwProcessId);

    [DllImport("user32.dll")]
    public static extern bool IsWindowVisible(IntPtr hWnd);

    [DllImport("user32.dll")]
    public static extern bool GetWindowRect(IntPtr hWnd, out RECT lpRect);

    [DllImport("user32.dll")]
    public static extern bool SetWindowPos(IntPtr hWnd, IntPtr hWndInsertAfter, int X, int Y, int cx, int cy, uint uFlags);

    [DllImport("user32.dll")]
    public static extern bool PrintWindow(IntPtr hWnd, IntPtr hdcBlt, uint nFlags);

    [DllImport("user32.dll")]
    public static extern IntPtr SetWinEventHook(
        uint eventMin,
        uint eventMax,
        IntPtr hmodWinEventProc,
        WinEventDelegate lpfnWinEventProc,
        uint idProcess,
        uint idThread,
        uint dwFlags
    );

    [DllImport("user32.dll")]
    public static extern bool UnhookWinEvent(IntPtr hWinEventHook);

    [DllImport("user32.dll")]
    public static extern int GetMessageW(out MSG lpMsg, IntPtr hWnd, uint wMsgFilterMin, uint wMsgFilterMax);

    [DllImport("user32.dll")]
    public static extern bool PeekMessageW(out MSG lpMsg, IntPtr hWnd, uint wMsgFilterMin, uint wMsgFilterMax, uint wRemoveMsg);

    [DllImport("user32.dll")]
    public static extern bool PostThreadMessageW(uint idThread, uint Msg, IntPtr wParam, IntPtr lParam);

    [DllImport("dwmapi.dll")]
    public static extern int DwmSetWindowAttribute(IntPtr hwnd, uint dwAttribute, ref int pvAttribute, int cbAttribute);

    [DllImport("kernel32.dll")]
    public static extern uint GetCurrentThreadId();

    [DllImport("kernel32.dll", CharSet = CharSet.Unicode, SetLastError = true)]
    public static extern bool CreateProcessW(
        string lpApplicationName,
        string lpCommandLine,
        IntPtr lpProcessAttributes,
        IntPtr lpThreadAttributes,
        bool bInheritHandles,
        uint dwCreationFlags,
        IntPtr lpEnvironment,
        string lpCurrentDirectory,
        ref STARTUPINFO lpStartupInfo,
        out PROCESS_INFORMATION lpProcessInformation
    );

    [DllImport("kernel32.dll", SetLastError = true)]
    public static extern bool TerminateProcess(IntPtr process, uint exitCode);

    [DllImport("kernel32.dll", SetLastError = true)]
    public static extern uint ResumeThread(IntPtr hThread);

    [DllImport("kernel32.dll", SetLastError = true)]
    public static extern bool CloseHandle(IntPtr hObject);

    public sealed class OffScreenGuard : IDisposable {
        private readonly uint _targetPid;
        private readonly int _offX;
        private readonly int _offY;
        private readonly int _vLeft;
        private readonly int _vTop;
        private readonly int _vRight;
        private readonly int _vBottom;
        private readonly IntPtr _prevFg;
        private readonly bool _closeAfterCapture;
        private readonly ManualResetEventSlim _ready = new ManualResetEventSlim(false);
        private readonly ManualResetEventSlim _windowShown = new ManualResetEventSlim(false);
        private readonly object _lock = new object();
        private readonly HashSet<IntPtr> _styledHwnds = new HashSet<IntPtr>();
        private readonly HashSet<IntPtr> _cloakedHwnds = new HashSet<IntPtr>();
        private readonly Dictionary<IntPtr, int> _lastPinTick = new Dictionary<IntPtr, int>();
        private readonly Dictionary<IntPtr, int> _pinBurst = new Dictionary<IntPtr, int>();
        private WinEventDelegate _callback;
        private Thread _thread;
        private uint _threadId;
        private bool _disposed;
        private bool _hooksInstalled;
        private readonly HashSet<IntPtr> _mainCandidates = new HashSet<IntPtr>();

        public OffScreenGuard(uint targetPid, int offX, int offY, int vLeft, int vTop, int vRight, int vBottom, IntPtr prevFg, bool closeAfterCapture) {
            _targetPid = targetPid;
            _offX = offX;
            _offY = offY;
            _vLeft = vLeft;
            _vTop = vTop;
            _vRight = vRight;
            _vBottom = vBottom;
            _prevFg = prevFg;
            _closeAfterCapture = closeAfterCapture;
        }

        public void Start() {
            _thread = new Thread(RunMessageLoop);
            _thread.IsBackground = true;
            _thread.Name = "WinUiSnapOffScreenGuard";
            _thread.Start();
            if (!_ready.Wait(1500) || !_hooksInstalled) {
                throw new InvalidOperationException("Off-screen hooks unavailable. Launch cancelled.");
            }
        }

        public bool WaitForVisibleSignal(int timeoutMs) {
            bool hit = _windowShown.Wait(timeoutMs);
            if (hit) {
                _windowShown.Reset();
            }
            return hit;
        }

        private void ApplyAlphaCloak(IntPtr hwnd) {
            int exStyle = GetWindowLongW(hwnd, GWL_EXSTYLE);
            lock (_lock) {
                if (_cloakedHwnds.Contains(hwnd)) {
                    return;
                }
                // Never override windows that already manage their own WS_EX_LAYERED / UpdateLayeredWindow state.
                if ((exStyle & WS_EX_LAYERED) != 0) {
                    return;
                }
                int newStyle = exStyle | WS_EX_LAYERED;
                SetWindowLongW(hwnd, GWL_EXSTYLE, newStyle);
                if (SetLayeredWindowAttributes(hwnd, 0, 0, LWA_ALPHA)) {
                    _cloakedHwnds.Add(hwnd);
                } else {
                    SetWindowLongW(hwnd, GWL_EXSTYLE, exStyle);
                }
            }
        }

        private void RemoveAlphaCloak(IntPtr hwnd) {
            bool wasCloaked = false;
            lock (_lock) {
                wasCloaked = _cloakedHwnds.Remove(hwnd);
            }
            uint pid;
            GetWindowThreadProcessId(hwnd, out pid);
            if (!wasCloaked || !IsWindow(hwnd) || pid != _targetPid) {
                return;
            }
            SetLayeredWindowAttributes(hwnd, 0, 255, LWA_ALPHA);
            int exStyle = GetWindowLongW(hwnd, GWL_EXSTYLE);
            if ((exStyle & WS_EX_LAYERED) != 0) {
                SetWindowLongW(hwnd, GWL_EXSTYLE, exStyle & ~WS_EX_LAYERED);
            }
        }

        private bool OutsideDesktop(RECT r) {
            return r.Right <= _vLeft || r.Left >= _vRight || r.Bottom <= _vTop || r.Top >= _vBottom;
        }

        // Only consider unowned application windows seen before we add WS_EX_TOOLWINDOW.
        // Avoid exposing hidden IME, notification, helper and child windows.
        public IntPtr FindHiddenMainWindow() {
            IntPtr best = IntPtr.Zero;
            long area = 0;
            List<IntPtr> candidates;
            lock (_lock) {
                candidates = new List<IntPtr>(_mainCandidates);
            }
            foreach (IntPtr hwnd in candidates) {
                uint pid;
                RECT r;
                GetWindowThreadProcessId(hwnd, out pid);
                if (pid != _targetPid || IsWindowVisible(hwnd) || GetWindow(hwnd, GW_OWNER) != IntPtr.Zero ||
                    (GetWindowLongW(hwnd, GWL_STYLE) & WS_CHILD) != 0 || !GetWindowRect(hwnd, out r)) continue;
                long size = (long)(r.Right - r.Left) * (r.Bottom - r.Top);
                if (size > area) {
                    area = size;
                    best = hwnd;
                }
            }
            return best;
        }

        public void ShowOffScreen(IntPtr hwnd) {
            PinWindow(hwnd, true, false);
            uint pid;
            RECT r;
            GetWindowThreadProcessId(hwnd, out pid);
            if (pid != _targetPid || IsWindowVisible(hwnd)) return;
            if (!GetWindowRect(hwnd, out r) || !OutsideDesktop(r)) {
                throw new InvalidOperationException("Window refused off-screen placement. It will not be shown.");
            }
            // Never force a hidden window on if our opacity protection was lost.
            bool managed;
            lock (_lock) { managed = _cloakedHwnds.Contains(hwnd); }
            uint color, flags;
            byte alpha;
            if (managed && (!GetLayeredWindowAttributes(hwnd, out color, out alpha, out flags) ||
                    (flags & LWA_ALPHA) == 0 || alpha != 0)) {
                throw new InvalidOperationException("Window lost its opacity guard. It will not be shown.");
            }
            if (!SetWindowPos(hwnd, HWND_BOTTOM, _offX, _offY, 0, 0,
                    SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOOWNERZORDER | SWP_SHOWWINDOW)) {
                throw new InvalidOperationException("Failed to show window off-screen.");
            }
        }

        public void PinWindow(IntPtr hwnd, bool force) {
            PinWindow(hwnd, force, false);
        }

        public void PinWindow(IntPtr hwnd, bool force, bool asyncMove) {
            if (hwnd == IntPtr.Zero || !IsWindow(hwnd)) {
                return;
            }
            uint pid;
            GetWindowThreadProcessId(hwnd, out pid);
            if (pid != _targetPid) {
                return;
            }
            int style = GetWindowLongW(hwnd, GWL_STYLE);
            if ((style & WS_CHILD) != 0) {
                return;
            }
            if (IsIgnoredSystemClass(hwnd)) {
                return;
            }

            RECT r;
            if (!GetWindowRect(hwnd, out r)) {
                return;
            }
            bool vis = IsWindowVisible(hwnd);
            int w = r.Right - r.Left;
            int h = r.Bottom - r.Top;
            if (!vis && (w <= 32 || h <= 32)) {
                return;
            }

            bool offScreen = OutsideDesktop(r);

            // Guard against CPU spin if an app clamps WM_WINDOWPOSCHANGING back on-screen.
            if (!force && offScreen) {
                // Already off-screen and not forced: only ensure one-time DWM/exStyle setup below if never styled.
                bool alreadyStyled;
                lock (_lock) {
                    alreadyStyled = _styledHwnds.Contains(hwnd);
                }
                if (alreadyStyled) {
                    return;
                }
            } else if (!force) {
                lock (_lock) {
                    int now = Environment.TickCount;
                    int lastTick;
                    int burst = 0;
                    if (_lastPinTick.TryGetValue(hwnd, out lastTick) && unchecked(now - lastTick) < 250) {
                        _pinBurst.TryGetValue(hwnd, out burst);
                        burst++;
                        if (burst > 12 && unchecked(now - lastTick) < 40) {
                            return;
                        }
                    } else {
                        burst = 1;
                    }
                    _lastPinTick[hwnd] = now;
                    _pinBurst[hwnd] = burst;
                }
            }

            // 1. Issue non-blocking off-screen move FIRST (0ms) before any synchronous SetWindowLongW call.
            uint moveFlags = SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOOWNERZORDER;
            if (asyncMove) {
                moveFlags |= SWP_ASYNCWINDOWPOS;
            }
            if (force || !offScreen) {
                SetWindowPos(hwnd, HWND_BOTTOM, _offX, _offY, 0, 0, moveFlags);
            }

            // 2. Apply one-time DWM transition disable (0-2ms) and combine exStyle bits into a single SetWindowLongW.
            bool firstStyle = false;
            lock (_lock) {
                firstStyle = _styledHwnds.Add(hwnd);
            }
            if (firstStyle) {
                int disableTransitions = 1;
                DwmSetWindowAttribute(hwnd, DWMWA_TRANSITIONS_FORCEDISABLED, ref disableTransitions, 4);
                int exStyle = GetWindowLongW(hwnd, GWL_EXSTYLE);
                int newStyle = exStyle;
                if (_closeAfterCapture) {
                    newStyle |= WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW;
                }
                // PrintWindow can read ordinary windows at Alpha=0. Keep the cloak across
                // layout, capture and shutdown, including later attempts to center the window.
                bool needCloak = (exStyle & WS_EX_LAYERED) == 0;
                if (needCloak) {
                    newStyle |= WS_EX_LAYERED;
                }
                if (newStyle != exStyle) {
                    SetWindowLongW(hwnd, GWL_EXSTYLE, newStyle);
                    if (needCloak) {
                        if (SetLayeredWindowAttributes(hwnd, 0, 0, LWA_ALPHA)) {
                            lock (_lock) {
                                _cloakedHwnds.Add(hwnd);
                            }
                        } else {
                            int fallback = _closeAfterCapture ? (exStyle | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW) : exStyle;
                            SetWindowLongW(hwnd, GWL_EXSTYLE, fallback);
                        }
                    }
                    SetWindowPos(hwnd, HWND_BOTTOM, _offX, _offY, 0, 0, moveFlags | SWP_FRAMECHANGED);
                }
                if (!vis && (exStyle & WS_EX_TOOLWINDOW) == 0 && GetWindow(hwnd, GW_OWNER) == IntPtr.Zero) {
                    lock (_lock) {
                        // A pre-layered window owns its alpha. Other windows must be cloaked first.
                        if (!needCloak || _cloakedHwnds.Contains(hwnd)) _mainCandidates.Add(hwnd);
                    }
                }
            } else if (!offScreen) {
                ApplyAlphaCloak(hwnd);
            }
        }

        private static bool IsIgnoredSystemClass(IntPtr hwnd) {
            StringBuilder sb = new StringBuilder(64);
            int len = GetClassNameW(hwnd, sb, sb.Capacity);
            if (len <= 0) {
                return false;
            }
            string cls = sb.ToString();
            return string.Equals(cls, "IME", StringComparison.OrdinalIgnoreCase)
                || string.Equals(cls, "MSCTFIME UI", StringComparison.OrdinalIgnoreCase)
                || string.Equals(cls, "OleMainThreadWndClass", StringComparison.OrdinalIgnoreCase)
                || string.Equals(cls, "CicMarshalWndClass", StringComparison.OrdinalIgnoreCase)
                || string.Equals(cls, "SystemUserAdapterWindowClass", StringComparison.OrdinalIgnoreCase);
        }

        private void OnWinEvent(
            IntPtr hWinEventHook,
            uint eventType,
            IntPtr hwnd,
            int idObject,
            int idChild,
            uint dwEventThread,
            uint dwmsEventTime
        ) {
            if (eventType == EVENT_SYSTEM_FOREGROUND) {
                if (_prevFg != IntPtr.Zero && hwnd != IntPtr.Zero && hwnd != _prevFg) {
                    uint fgPid;
                    GetWindowThreadProcessId(hwnd, out fgPid);
                    if (fgPid == _targetPid) {
                        PinWindow(hwnd, false, true);
                        SetForegroundWindow(_prevFg);
                    }
                }
                return;
            }

            if (idObject != OBJID_WINDOW || idChild != CHILDID_SELF || hwnd == IntPtr.Zero) {
                return;
            }

            if (eventType == EVENT_OBJECT_CREATE || eventType == EVENT_OBJECT_SHOW || eventType == EVENT_OBJECT_LOCATIONCHANGE) {
                PinWindow(hwnd, eventType == EVENT_OBJECT_CREATE, true);
                if (eventType == EVENT_OBJECT_SHOW || eventType == EVENT_OBJECT_LOCATIONCHANGE) {
                    if (IsWindowVisible(hwnd)) {
                        RECT r;
                        if (GetWindowRect(hwnd, out r) && (r.Right - r.Left) > 32 && (r.Bottom - r.Top) > 32) {
                            _windowShown.Set();
                        }
                    }
                }
            }
        }

        private void RunMessageLoop() {
            SetProcessDpiAwarenessContext(new IntPtr(-4));
            _threadId = GetCurrentThreadId();
            MSG initMsg;
            PeekMessageW(out initMsg, IntPtr.Zero, 0, 0, PM_NOREMOVE);

            _callback = new WinEventDelegate(OnWinEvent);
            uint flags = WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS;
            List<IntPtr> hooks = new List<IntPtr>();
            try {
                IntPtr h1 = SetWinEventHook(EVENT_OBJECT_CREATE, EVENT_OBJECT_CREATE, IntPtr.Zero, _callback, _targetPid, 0, flags);
                if (h1 != IntPtr.Zero) hooks.Add(h1);
                IntPtr h2 = SetWinEventHook(EVENT_OBJECT_SHOW, EVENT_OBJECT_SHOW, IntPtr.Zero, _callback, _targetPid, 0, flags);
                if (h2 != IntPtr.Zero) hooks.Add(h2);
                IntPtr h3 = SetWinEventHook(EVENT_OBJECT_LOCATIONCHANGE, EVENT_OBJECT_LOCATIONCHANGE, IntPtr.Zero, _callback, _targetPid, 0, flags);
                if (h3 != IntPtr.Zero) hooks.Add(h3);
                IntPtr h4 = SetWinEventHook(EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_FOREGROUND, IntPtr.Zero, _callback, _targetPid, 0, flags);
                if (h4 != IntPtr.Zero) hooks.Add(h4);

                _hooksInstalled = hooks.Count == 4;
                _ready.Set();
                if (!_hooksInstalled) return;

                MSG msg;
                while (GetMessageW(out msg, IntPtr.Zero, 0, 0) > 0) {
                    // WinEvent callbacks execute inside GetMessageW dispatch.
                }
            } finally {
                for (int i = 0; i < hooks.Count; i++) {
                    UnhookWinEvent(hooks[i]);
                }
                _ready.Set();
            }
        }

        public void Dispose() {
            if (_disposed) {
                return;
            }
            _disposed = true;
            if (_threadId != 0) {
                PostThreadMessageW(_threadId, WM_QUIT, IntPtr.Zero, IntPtr.Zero);
            }
            if (_thread != null && _thread.IsAlive) {
                if (!_thread.Join(2000)) return;
            }
            // Only -KeepOpen needs to restore the surviving window's opacity.
            if (!_closeAfterCapture) {
                foreach (IntPtr hwnd in new List<IntPtr>(_cloakedHwnds)) {
                    RemoveAlphaCloak(hwnd);
                }
            }
            _ready.Dispose();
            _windowShown.Dispose();
        }
    }

    public static PROCESS_INFORMATION StartProcess(string exePath, string commandLine, string workDir, bool offScreen, int offX, int offY, bool suspended) {
        STARTUPINFO si = new STARTUPINFO();
        si.cb = (uint)Marshal.SizeOf(typeof(STARTUPINFO));
        if (offScreen) {
            si.dwFlags = STARTF_USEPOSITION | STARTF_USESHOWWINDOW;
            si.dwX = offX;
            si.dwY = offY;
            // Request a hidden first ShowWindow even if the app supplies its own centered coordinates.
            si.wShowWindow = SW_HIDE;
        }
        uint creationFlags = suspended ? CREATE_SUSPENDED : 0;
        PROCESS_INFORMATION pi;
        bool ok = CreateProcessW(
            exePath,
            commandLine,
            IntPtr.Zero,
            IntPtr.Zero,
            false,
            creationFlags,
            IntPtr.Zero,
            workDir,
            ref si,
            out pi
        );
        if (!ok) {
            int err = Marshal.GetLastWin32Error();
            throw new System.ComponentModel.Win32Exception(err, "CreateProcessW failed (Win32 error " + err + ")");
        }
        return pi;
    }

    public static void CloseProcessHandles(PROCESS_INFORMATION pi) {
        CloseHandle(pi.hThread);
        CloseHandle(pi.hProcess);
    }

    public static IntPtr FindLargestVisibleWindow(uint targetPid, out int width, out int height) {
        IntPtr best = IntPtr.Zero;
        long bestArea = 0;
        int bestW = 0;
        int bestH = 0;

        EnumWindows((hwnd, _) => {
            uint pid;
            GetWindowThreadProcessId(hwnd, out pid);
            if (pid != targetPid || !IsWindowVisible(hwnd)) {
                return true;
            }
            RECT r;
            if (!GetWindowRect(hwnd, out r)) {
                return true;
            }
            int w = r.Right - r.Left;
            int h = r.Bottom - r.Top;
            if (w <= 32 || h <= 32) {
                return true;
            }
            long area = (long)w * h;
            if (area > bestArea) {
                bestArea = area;
                best = hwnd;
                bestW = w;
                bestH = h;
            }
            return true;
        }, IntPtr.Zero);

        width = bestW;
        height = bestH;
        return best;
    }
}
'@
}

# PER_MONITOR_AWARE_V2 (-4) so GetWindowRect and PrintWindow use native physical pixels.
[void][WinUiSnapNative]::SetProcessDpiAwarenessContext([IntPtr](-4))

function Quote-WinArg([string]$a) {
    if ($null -eq $a -or $a.Length -eq 0) { return '""' }
    if ($a -notmatch '[\s"]') { return $a }
    $escaped = $a -replace '(\\*)"', '$1$1\"'
    $escaped = $escaped -replace '(\\+)$', '$1$1'
    return '"' + $escaped + '"'
}

function Test-ImageLooksBlank([System.Drawing.Bitmap]$bmp) {
    $stepX = [Math]::Max(1, [int]($bmp.Width / 24))
    $stepY = [Math]::Max(1, [int]($bmp.Height / 24))
    $first = $bmp.GetPixel(0, 0).ToArgb()
    for ($y = 0; $y -lt $bmp.Height; $y += $stepY) {
        for ($x = 0; $x -lt $bmp.Width; $x += $stepX) {
            if ($bmp.GetPixel($x, $y).ToArgb() -ne $first) {
                return $false
            }
        }
    }
    return $true
}

$outFull = [System.IO.Path]::GetFullPath($Out)
$outDir = Split-Path -Parent $outFull
if ($outDir -and -not (Test-Path -LiteralPath $outDir)) {
    New-Item -ItemType Directory -Force -Path $outDir | Out-Null
}

$offScreenMode = (-not $OnScreen.IsPresent) -and ($ProcessId -le 0)
$vLeft   = [WinUiSnapNative]::GetSystemMetrics([WinUiSnapNative]::SM_XVIRTUALSCREEN)
$vWidth  = [WinUiSnapNative]::GetSystemMetrics([WinUiSnapNative]::SM_CXVIRTUALSCREEN)
$vTop    = [WinUiSnapNative]::GetSystemMetrics([WinUiSnapNative]::SM_YVIRTUALSCREEN)
$vHeight = [WinUiSnapNative]::GetSystemMetrics([WinUiSnapNative]::SM_CYVIRTUALSCREEN)
$vRight  = $vLeft + $vWidth
$vBottom = $vTop + $vHeight
$offX    = $vRight + 1600
$offY    = $vTop

$prevFg = [WinUiSnapNative]::GetForegroundWindow()
$fgLocked = $false
$spawned = $false
$proc = $null
$guard = $null
$targetPid = [uint32]$ProcessId

try {
    if ($offScreenMode) {
        # 锁定前台焦点切换（不影响用户主动点击/Alt+Tab，finally 块保证解锁）
        $fgLocked = [WinUiSnapNative]::LockSetForegroundWindow([WinUiSnapNative]::LSFW_LOCK)
    }

    if ($ProcessId -le 0) {
        $exeFull = (Resolve-Path -LiteralPath $Exe).Path
        $workDir = Split-Path -Parent $exeFull
        $cmdParts = @((Quote-WinArg $exeFull))
        foreach ($a in $Arguments) {
            $cmdParts += (Quote-WinArg $a)
        }
        $cmdLine = $cmdParts -join ' '
        $pi = [WinUiSnapNative]::StartProcess($exeFull, $cmdLine, $workDir, $offScreenMode, $offX, $offY, $offScreenMode)
        $targetPid = $pi.dwProcessId
        $spawned = $true
        try {
            $proc = [System.Diagnostics.Process]::GetProcessById([int]$targetPid)
            if ($offScreenMode) {
                # 挂起态安装目标 PID 专属 WinEvent 钩子后再恢复主线程，消除窗口创建/显示前的轮询竞态
                $guard = New-Object WinUiSnapNative+OffScreenGuard(
                    $targetPid, $offX, $offY, $vLeft, $vTop, $vRight, $vBottom, $prevFg, (-not $KeepOpen)
                )
                $guard.Start()
                if ([WinUiSnapNative]::ResumeThread($pi.hThread) -eq [uint32]::MaxValue) {
                    throw 'Could not resume the guarded process.'
                }
            }
        } catch {
            # Never resume a suspended app if the hooks could not be installed.
            if ($offScreenMode) { [void][WinUiSnapNative]::TerminateProcess($pi.hProcess, 1) }
            throw
        } finally {
            [WinUiSnapNative]::CloseProcessHandles($pi)
        }
    } else {
        $proc = [System.Diagnostics.Process]::GetProcessById($ProcessId)
    }

    $deadline = [DateTime]::UtcNow.AddMilliseconds($TimeoutMs)
    $hwnd = [IntPtr]::Zero
    $w = 0
    $h = 0

    $candidate = [IntPtr]::Zero
    while ([DateTime]::UtcNow -lt $deadline) {
        if ($proc.HasExited) {
            throw "Process exited before showing a visible window (exit code $($proc.ExitCode))."
        }
        $hwnd = [WinUiSnapNative]::FindLargestVisibleWindow($targetPid, [ref]$w, [ref]$h)
        if ($hwnd -ne [IntPtr]::Zero) {
            break
        }
        if ($null -ne $guard) {
            # Allow the first ShowWindow(SW_HIDE) and startup layout to settle before
            # explicitly showing a stable, unowned main window without activation.
            $hidden = $guard.FindHiddenMainWindow()
            if ($hidden -ne $candidate) {
                $candidate = $hidden
                $settle = [DateTime]::UtcNow.AddMilliseconds(100)
            } elseif ($candidate -ne [IntPtr]::Zero -and [DateTime]::UtcNow -ge $settle) {
                $guard.ShowOffScreen($candidate)
                $candidate = [IntPtr]::Zero
            }
            [void]$guard.WaitForVisibleSignal(25)
        } else {
            Start-Sleep -Milliseconds 20
        }
    }

    if ($hwnd -eq [IntPtr]::Zero) {
        throw "Timed out after ${TimeoutMs}ms waiting for a visible window from PID $targetPid."
    }

    if ($offScreenMode) {
        if ($null -ne $guard) {
            $guard.PinWindow($hwnd, $true)
        }
        if ($prevFg -ne [IntPtr]::Zero -and [WinUiSnapNative]::GetForegroundWindow() -eq $hwnd) {
            [void][WinUiSnapNative]::SetForegroundWindow($prevFg)
        }
    }

    if ($WaitMs -gt 0) {
        $waitEnd = [DateTime]::UtcNow.AddMilliseconds($WaitMs)
        while ([DateTime]::UtcNow -lt $waitEnd) {
            if ($offScreenMode) {
                if ($null -ne $guard) {
                    $guard.PinWindow($hwnd, $false)
                }
                if ($prevFg -ne [IntPtr]::Zero -and [WinUiSnapNative]::GetForegroundWindow() -eq $hwnd) {
                    [void][WinUiSnapNative]::SetForegroundWindow($prevFg)
                }
            }
            Start-Sleep -Milliseconds 50
        }
    }

    # Re-query bounds after settling in case initial DPI adjustment resized the window.
    $hwnd = [WinUiSnapNative]::FindLargestVisibleWindow($targetPid, [ref]$w, [ref]$h)
    if ($hwnd -eq [IntPtr]::Zero -or $w -le 0 -or $h -le 0) {
        throw 'Window disappeared before capture.'
    }

    if ($offScreenMode -and $null -ne $guard) {
        $guard.PinWindow($hwnd, $true)
    }

    $bmp = New-Object System.Drawing.Bitmap($w, $h, [System.Drawing.Imaging.PixelFormat]::Format32bppArgb)
    $looksBlank = $false
    try {
        $gfx = [System.Drawing.Graphics]::FromImage($bmp)
        try {
            $hdc = $gfx.GetHdc()
            try {
                # PW_RENDERFULLCONTENT (2) captures Direct2D / DWM-composited frames even off-screen.
                $ok = [WinUiSnapNative]::PrintWindow($hwnd, $hdc, 2)
                if (-not $ok) {
                    $ok = [WinUiSnapNative]::PrintWindow($hwnd, $hdc, 0)
                }
                if (-not $ok) {
                    throw "PrintWindow failed for HWND 0x$($hwnd.ToString('X'))."
                }
            } finally {
                $gfx.ReleaseHdc($hdc)
            }
        } finally {
            $gfx.Dispose()
        }
        $looksBlank = Test-ImageLooksBlank $bmp
        $bmp.Save($outFull, [System.Drawing.Imaging.ImageFormat]::Png)
    } finally {
        $bmp.Dispose()
    }

    $modeTag = if ($ProcessId -gt 0) { 'existing' } elseif ($offScreenMode) { 'offscreen' } else { 'onscreen' }
    if ($looksBlank -and $offScreenMode) {
        Write-Warning "Captured image appears uniform/blank in offscreen mode; some frameworks pause rendering off-screen. Check the image and startup arguments. -OnScreen can interrupt the desktop."
    }
    Write-Output "OK $outFull ${w}x${h} mode=$modeTag blank=$looksBlank"
} finally {
    try {
        # Keep the event hooks and opacity guard active through close animations.
        if ($spawned -and -not $KeepOpen -and $null -ne $proc -and -not $proc.HasExited) {
            try {
                [void]$proc.CloseMainWindow()
                [void]$proc.WaitForExit(1000)
            } catch {}
            if (-not $proc.HasExited) {
                $proc.Kill()
                [void]$proc.WaitForExit(1000)
            }
        }
    } finally {
        if ($null -ne $guard) { $guard.Dispose() }
        if ($fgLocked) {
            [void][WinUiSnapNative]::LockSetForegroundWindow([WinUiSnapNative]::LSFW_UNLOCK)
        }
        if ($null -ne $proc) { $proc.Dispose() }
    }
}
