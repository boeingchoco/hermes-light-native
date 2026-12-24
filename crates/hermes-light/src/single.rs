//! One running copy per Windows user and data folder: a second start brings the first window to the front.
use std::path::Path;
use tokio::sync::mpsc::{UnboundedReceiver, unbounded_channel};
use windows::Win32::Foundation::{CloseHandle, E_ACCESSDENIED, HANDLE, WAIT_ABANDONED, WAIT_OBJECT_0};
use windows::Win32::System::Threading::{
    CreateEventW, CreateMutexW, INFINITE, ResetEvent, SetEvent, WaitForMultipleObjects,
};
use windows::Win32::UI::WindowsAndMessaging::{ASFW_ANY, AllowSetForegroundWindow};
use windows::core::{HSTRING, Result};

/// How often a second start asks the running copy for its window, once a second.
const TRIES: u32 = 10;

pub enum Claim {
    /// No other copy runs.
    First(Requests),
    /// The running copy brought its window to the front.
    Shown,
    /// Another copy runs, but its window does not come: it hangs, or an administrator started it.
    Stuck,
}

/// What later starts ask of this copy.
pub struct Requests {
    asked: UnboundedReceiver<()>,
    shown: Option<Named>,
    /// Kept for as long as this copy runs.
    _running: Option<Named>,
}

impl Requests {
    /// Waits until another start wants to see the window. `false`: that will never happen.
    pub async fn next(&mut self) -> bool {
        self.asked.recv().await.is_some()
    }

    /// Tells that start that the window is there.
    pub fn done(&self) {
        if let Some(shown) = &self.shown {
            shown.set();
        }
    }
}

pub fn claim(dir: &Path) -> Claim {
    let (running, show, shown) = match open(&name(dir)) {
        Ok(handles) => handles,
        Err(error) if error.code() == E_ACCESSDENIED => return Claim::Stuck,
        // Better two copies than none.
        Err(_) => return Claim::First(Requests { asked: unbounded_channel().1, shown: None, _running: None }),
    };
    if wait([&running], 0).is_some() {
        return Claim::First(listen(running, show, shown));
    }
    for _ in 0..TRIES {
        shown.reset();
        // SAFETY: no pointers are involved.
        let _ = unsafe { AllowSetForegroundWindow(ASFW_ANY) };
        show.set();
        match wait([&running, &shown], 1000) {
            // It was about to end. Of several starts that wait, only one gets its place.
            Some(0) => return Claim::First(listen(running, show, shown)),
            Some(_) => return Claim::Shown,
            // It may be about to start.
            None => {}
        }
    }
    Claim::Stuck
}

/// The mutex that the running copy owns, the event that asks for its window, and the one that answers.
fn open(name: &str) -> Result<(Named, Named, Named)> {
    let name = |what: &str| HSTRING::from(format!("Local\\{name}.{what}"));
    // SAFETY: the names outlive the calls. The events fall back after they woke one waiter.
    unsafe {
        Ok((
            Named(CreateMutexW(None, false, &name("Running"))?),
            Named(CreateEventW(None, false, false, &name("Show"))?),
            Named(CreateEventW(None, false, false, &name("Shown"))?),
        ))
    }
}

fn listen(running: Named, show: Named, shown: Named) -> Requests {
    let (tx, asked) = unbounded_channel();
    let _ = std::thread::Builder::new()
        .name("show".into())
        .spawn(move || while wait([&show], INFINITE).is_some() && tx.send(()).is_ok() {});
    Requests { asked, shown: Some(shown), _running: Some(running) }
}

/// Copies with different data folders may run beside each other.
fn name(dir: &Path) -> String {
    use std::hash::{Hash as _, Hasher as _};
    let dir = std::path::absolute(dir).unwrap_or_else(|_| dir.to_owned());
    let mut hasher = std::hash::DefaultHasher::new();
    dir.to_string_lossy().to_lowercase().hash(&mut hasher);
    format!("HermesLightNative.{:016x}", hasher.finish())
}

/// The first of the handles that is free, if one is in time. A mutex is then owned by this thread, also when its last
/// owner ended without a word.
fn wait<const N: usize>(handles: [&Named; N], milliseconds: u32) -> Option<usize> {
    let handles = handles.map(|handle| handle.0);
    // SAFETY: the handles are open.
    let result = unsafe { WaitForMultipleObjects(&handles, false, milliseconds) };
    (0..N).find(|ix| [WAIT_OBJECT_0.0, WAIT_ABANDONED.0].contains(&(result.0.wrapping_sub(*ix as u32))))
}

/// An event or a mutex that all copies know by its name.
struct Named(HANDLE);

// SAFETY: the handle belongs to the process, not to a thread.
unsafe impl Send for Named {}

impl Named {
    fn set(&self) {
        // SAFETY: the handle is open.
        let _ = unsafe { SetEvent(self.0) };
    }

    fn reset(&self) {
        // SAFETY: as above.
        let _ = unsafe { ResetEvent(self.0) };
    }
}

impl Drop for Named {
    fn drop(&mut self) {
        // SAFETY: nothing uses the handle after this.
        let _ = unsafe { CloseHandle(self.0) };
    }
}
