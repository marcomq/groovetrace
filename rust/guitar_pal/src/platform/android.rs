//! Android: the same hooks as `desktop.rs`.

/// Android drops a native library's stderr; this sends its lines (`guitar_pal: ...`) to logcat, tag "guitar_pal".
pub(crate) fn init_log() {
    use std::ffi::c_char;
    use std::io::{BufRead, BufReader};
    use std::os::fd::FromRawFd;

    #[link(name = "log")]
    unsafe extern "C" {
        fn __android_log_write(priority: i32, tag: *const c_char, text: *const c_char) -> i32;
    }
    const INFO: i32 = 4;
    let mut fds = [0; 2];
    // SAFETY: `pipe` fills both fds; fd 2 becomes a copy of the write end, which is then closed.
    let read = unsafe {
        if libc::pipe(fds.as_mut_ptr()) != 0 || libc::dup2(fds[1], 2) < 0 {
            return;
        }
        libc::close(fds[1]);
        std::fs::File::from_raw_fd(fds[0])
    };
    std::thread::spawn(move || {
        for line in BufReader::new(read).lines().map_while(Result::ok) {
            if let Ok(text) = std::ffi::CString::new(line) {
                // SAFETY: both strings are NUL-terminated and outlive the call.
                unsafe { __android_log_write(INFO, c"guitar_pal".as_ptr(), text.as_ptr()) };
            }
        }
    });
}
