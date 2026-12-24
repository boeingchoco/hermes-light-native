//! The last words of an app that has no window to say them in.

/// Tells the user why the app cannot go on, and ends the process. A process that stayed without a window would keep
/// the next start and the installer waiting.
pub fn quit(text: &str) -> ! {
    log::error!("{text}");
    #[cfg(windows)]
    message_box(text);
    #[cfg(not(windows))]
    eprintln!("{text}");
    std::process::exit(1)
}

/// A box that Windows draws itself, without the graphics card.
#[cfg(windows)]
fn message_box(text: &str) {
    use windows::Win32::UI::WindowsAndMessaging::{MB_ICONERROR, MB_OK, MB_SETFOREGROUND, MessageBoxW};
    use windows::core::{HSTRING, w};

    let text = HSTRING::from(text);
    let (closed, wait) = std::sync::mpsc::channel();
    let _ = std::thread::Builder::new().name("message".into()).spawn(move || {
        // SAFETY: both texts outlive the call.
        unsafe { MessageBoxW(None, &text, w!("Hermes Light Native"), MB_OK | MB_ICONERROR | MB_SETFOREGROUND) };
        let _ = closed.send(());
    });
    // Not for ever: on a desktop that nobody sees, nobody closes the box.
    let _ = wait.recv_timeout(std::time::Duration::from_secs(300));
}
