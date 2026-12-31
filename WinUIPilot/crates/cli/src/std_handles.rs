//! Windows can copy the parent's standard handles to a console child even
//! when general handle inheritance is disabled. Redirect just while launching.
use std::{
    fs::File,
    io,
    os::windows::io::{AsRawHandle, RawHandle},
};

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetStdHandle(id: u32) -> RawHandle;
    fn SetStdHandle(id: u32, handle: RawHandle) -> i32;
}

pub struct Redirect {
    sink: File,
    saved: Vec<(u32, RawHandle)>,
}

pub fn redirect() -> io::Result<Redirect> {
    let mut guard = Redirect { sink: File::options().read(true).write(true).open(r"\\.\NUL")?, saved: Vec::with_capacity(3) };
    // STD_INPUT_HANDLE, STD_OUTPUT_HANDLE, STD_ERROR_HANDLE.
    for id in [-10_i32 as u32, -11_i32 as u32, -12_i32 as u32] {
        // SAFETY: The CLI owns these process slots during startup. The guard
        // keeps the replacement open and never closes a borrowed handle.
        unsafe {
            let old = GetStdHandle(id);
            if old as isize == -1 || SetStdHandle(id, guard.sink.as_raw_handle()) == 0 {
                return Err(io::Error::last_os_error());
            }
            guard.saved.push((id, old));
        }
    }
    Ok(guard)
}

impl Drop for Redirect {
    fn drop(&mut self) {
        for &(id, handle) in &self.saved {
            // SAFETY: Saved handles are still owned by the CLI. Restore all
            // changed slots before the sink closes, including on launch errors.
            unsafe {
                SetStdHandle(id, handle);
            }
        }
    }
}
