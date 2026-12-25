//! The end of the Windows session: a shutdown, a restart or a sign-out (I-111, ADR 0094).
//!
//! Windows tells programs one after another and ends each in turn. A program without a window
//! is told nothing: a console handler hears no shutdown once `user32.dll` is loaded, which
//! Kiln's calls need. So [`on_end`] makes a window that is never shown. Once the session is
//! ending, Windows also refuses to start programs in it: they fail with 0xc0000142, each with
//! an error box on the screen, so nothing may be started any more ([`ending`]).

use std::io;

/// What a program does when the session ends. Windows waits for it to return.
pub type Ended = Box<dyn Fn() + Send + Sync>;

/// The class of the hidden window, for tests that send it Windows' messages.
pub const WINDOW_CLASS: &str = "KilnSessionEnd";

/// When a program is told, higher first. Programs that say nothing are at 0x280, among them
/// everything Kiln runs. `kilnd` goes first, so it repairs nothing the supervisors then stop.
pub const DAEMON_ORDER: u32 = 0x3FF;
pub const SUPERVISOR_ORDER: u32 = 0x3FE;

/// Whether the session is ending: no program can be started in it, and one that ends was ended
/// by Windows.
#[must_use]
pub fn ending() -> bool {
    imp::ending()
}

/// Runs `ended` when the session ends, once Windows has settled on it. `reason` shows on
/// Windows' own screen if this takes more than a few seconds. One per process.
pub fn on_end(order: u32, reason: &str, ended: Ended) -> io::Result<()> {
    imp::on_end(order, reason, ended)
}

/// No error box from this program, or from those it starts, when one of them can't start: they
/// run unseen, so nobody expects a box, and the failure is in Kiln's logs.
pub fn no_error_boxes() {
    imp::no_error_boxes();
}

/// Sets the named event `name`, if a program has made it: how `MySQL` is told to shut down.
pub fn set_event(name: &str) -> io::Result<()> {
    imp::set_event(name)
}

#[cfg(windows)]
#[allow(unsafe_code)]
mod imp {
    use std::io;
    use std::os::windows::ffi::OsStrExt;
    use std::sync::{Mutex, OnceLock, PoisonError, mpsc};
    use std::time::{Duration, Instant};

    use windows_sys::Win32::Foundation::{CloseHandle, HWND, LPARAM, LRESULT, WPARAM};
    use windows_sys::Win32::System::Diagnostics::Debug::{SEM_FAILCRITICALERRORS, SetErrorMode};
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows_sys::Win32::System::Shutdown::{
        ShutdownBlockReasonCreate, ShutdownBlockReasonDestroy,
    };
    use windows_sys::Win32::System::Threading::{
        EVENT_MODIFY_STATE, OpenEventW, SetEvent, SetProcessShutdownParameters,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DefWindowProcW, DispatchMessageW, GetMessageW, GetSystemMetrics, MSG,
        RegisterClassW, SM_SHUTTINGDOWN, WM_ENDSESSION, WM_QUERYENDSESSION, WNDCLASSW,
    };

    use super::Ended;

    /// How long after hearing of the end it counts as under way: another program can still
    /// call a shutdown off.
    const UNDER_WAY: Duration = Duration::from_secs(60);

    static HEARD: Mutex<Option<Instant>> = Mutex::new(None);
    static HANDLER: OnceLock<(Vec<u16>, Ended)> = OnceLock::new();

    fn wide(text: &str) -> Vec<u16> {
        std::ffi::OsStr::new(text)
            .encode_wide()
            .chain([0])
            .collect()
    }

    pub fn ending() -> bool {
        let heard = *HEARD.lock().unwrap_or_else(PoisonError::into_inner);
        if heard.is_some_and(|at| at.elapsed() < UNDER_WAY) {
            return true;
        }
        // SAFETY: plain call, no pointers.
        unsafe { GetSystemMetrics(SM_SHUTTINGDOWN) != 0 }
    }

    /// The hidden window's messages.
    unsafe extern "system" fn window(
        hwnd: HWND,
        message: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        match message {
            // May the session end? Yes, with a word for the screen if the end takes a while.
            WM_QUERYENDSESSION => {
                if let Some((reason, _)) = HANDLER.get() {
                    // SAFETY: this thread's own window and a NUL-terminated string.
                    unsafe { ShutdownBlockReasonCreate(hwnd, reason.as_ptr()) };
                }
                1
            }
            WM_ENDSESSION => {
                // Zero: some program called it off.
                if wparam != 0 {
                    *HEARD.lock().unwrap_or_else(PoisonError::into_inner) = Some(Instant::now());
                    if let Some((_, ended)) = HANDLER.get() {
                        ended();
                    }
                }
                // SAFETY: this thread's own window.
                unsafe { ShutdownBlockReasonDestroy(hwnd) };
                0
            }
            // SAFETY: the arguments Windows gave.
            _ => unsafe { DefWindowProcW(hwnd, message, wparam, lparam) },
        }
    }

    fn make_window() -> io::Result<()> {
        let class = wide(super::WINDOW_CLASS);
        // SAFETY: null asks for this program's own module.
        let module = unsafe { GetModuleHandleW(std::ptr::null()) };
        // SAFETY: all-zero is a valid WNDCLASSW; the fields it needs are set next.
        let mut wanted: WNDCLASSW = unsafe { std::mem::zeroed() };
        wanted.lpfnWndProc = Some(window);
        wanted.hInstance = module;
        wanted.lpszClassName = class.as_ptr();
        // SAFETY: `wanted` and the strings in it outlive the call.
        if unsafe { RegisterClassW(&raw const wanted) } == 0 {
            return Err(io::Error::last_os_error());
        }
        // A top-level window (message-only ones aren't told), never shown.
        // SAFETY: a registered class of this module, NUL-terminated strings, no parent, menu
        // or data.
        let hwnd = unsafe {
            CreateWindowExW(
                0,
                class.as_ptr(),
                class.as_ptr(),
                0,
                0,
                0,
                0,
                0,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                module,
                std::ptr::null(),
            )
        };
        if hwnd.is_null() {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }

    pub fn on_end(order: u32, reason: &str, ended: Ended) -> io::Result<()> {
        if HANDLER.set((wide(reason), ended)).is_err() {
            return Err(io::Error::other(
                "the end of the session is already watched",
            ));
        }
        // SAFETY: plain call, no pointers.
        if unsafe { SetProcessShutdownParameters(order, 0) } == 0 {
            return Err(io::Error::last_os_error());
        }
        let (made, ready) = mpsc::channel();
        std::thread::Builder::new()
            .name("session end".into())
            .spawn(move || {
                let result = make_window();
                let going = result.is_ok();
                let _ = made.send(result);
                if !going {
                    return;
                }
                // SAFETY: all-zero is a valid MSG, which GetMessageW fills.
                let mut message: MSG = unsafe { std::mem::zeroed() };
                // SAFETY: a valid out pointer; null asks for every window of this thread.
                while unsafe { GetMessageW(&raw mut message, std::ptr::null_mut(), 0, 0) } > 0 {
                    // SAFETY: the message GetMessageW just gave.
                    unsafe { DispatchMessageW(&raw const message) };
                }
            })?;
        ready
            .recv()
            .unwrap_or_else(|_| Err(io::Error::other("the session window's thread ended")))
    }

    pub fn no_error_boxes() {
        // SAFETY: plain call; the mode is this process's, and its children inherit it.
        unsafe { SetErrorMode(SEM_FAILCRITICALERRORS) };
    }

    pub fn set_event(name: &str) -> io::Result<()> {
        let name = wide(name);
        // SAFETY: a NUL-terminated name.
        let event = unsafe { OpenEventW(EVENT_MODIFY_STATE, 0, name.as_ptr()) };
        if event.is_null() {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: the handle just opened.
        let set = unsafe { SetEvent(event) };
        let result = if set == 0 {
            Err(io::Error::last_os_error())
        } else {
            Ok(())
        };
        // SAFETY: the handle just opened, closed once.
        unsafe { CloseHandle(event) };
        result
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use std::sync::atomic::{AtomicU32, Ordering};
        use windows_sys::Win32::Foundation::HWND;
        use windows_sys::Win32::System::Threading::{CreateEventW, WaitForSingleObject};
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            FindWindowExW, GetWindowThreadProcessId, SendMessageW,
        };

        /// The hidden window of this very process. Every Kiln program has one of that class: told
        /// here that Windows is ending, the Kiln in use on the PC would stop its services.
        fn own_window() -> Option<HWND> {
            let class = wide(super::super::WINDOW_CLASS);
            let mut hwnd = std::ptr::null_mut();
            loop {
                // SAFETY: NUL-terminated class, any title, after the window found before.
                hwnd = unsafe {
                    FindWindowExW(std::ptr::null_mut(), hwnd, class.as_ptr(), std::ptr::null())
                };
                if hwnd.is_null() {
                    return None;
                }
                let mut pid = 0;
                // SAFETY: the window just found; `pid` outlives the call.
                unsafe { GetWindowThreadProcessId(hwnd, &raw mut pid) };
                if pid == std::process::id() {
                    return Some(hwnd);
                }
            }
        }

        #[test]
        fn the_hidden_window_hears_the_end_and_not_a_shutdown_called_off() {
            static TIMES: AtomicU32 = AtomicU32::new(0);
            on_end(
                0x3FE,
                "Kiln's test",
                Box::new(|| {
                    TIMES.fetch_add(1, Ordering::SeqCst);
                }),
            )
            .unwrap();
            assert!(on_end(0x3FE, "again", Box::new(|| {})).is_err());
            assert!(!ending());
            let hwnd = own_window().expect("this process's window");
            // SAFETY: the window just found; these messages carry no pointers.
            let send = |message, wparam| unsafe { SendMessageW(hwnd, message, wparam, 0) };
            assert_eq!(send(WM_QUERYENDSESSION, 0), 1, "it never stands in the way");
            send(WM_ENDSESSION, 0);
            assert_eq!(TIMES.load(Ordering::SeqCst), 0, "called off");
            assert!(!ending());
            send(WM_QUERYENDSESSION, 0);
            send(WM_ENDSESSION, 1);
            assert_eq!(TIMES.load(Ordering::SeqCst), 1);
            assert!(ending());
        }

        #[test]
        fn a_named_event_is_set_only_if_a_program_made_it() {
            let name = format!("kiln-test-{}", std::process::id());
            assert!(set_event(&name).is_err());
            let wide = wide(&name);
            // SAFETY: default security, auto-reset, not set, a NUL-terminated name.
            let event = unsafe { CreateEventW(std::ptr::null(), 0, 0, wide.as_ptr()) };
            assert!(!event.is_null());
            set_event(&name).unwrap();
            // SAFETY: the event made above.
            let waited = unsafe { WaitForSingleObject(event, 0) };
            assert_eq!(waited, 0, "it was set");
            // SAFETY: the event made above, closed once.
            unsafe { CloseHandle(event) };
        }
    }
}

#[cfg(not(windows))]
mod imp {
    use std::io;

    pub fn ending() -> bool {
        false
    }

    #[allow(clippy::unnecessary_wraps)] // as on Windows
    pub fn on_end(_order: u32, _reason: &str, _ended: super::Ended) -> io::Result<()> {
        Ok(())
    }

    pub fn no_error_boxes() {}

    pub fn set_event(_name: &str) -> io::Result<()> {
        Err(io::ErrorKind::Unsupported.into())
    }
}
