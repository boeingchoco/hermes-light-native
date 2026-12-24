//! One running copy per Windows user and data folder: a second start brings the first window to the front.
use std::path::Path;
use tokio::sync::mpsc::{UnboundedReceiver, unbounded_channel};
use windows::Win32::Foundation::{
    CloseHandle, E_ACCESSDENIED, ERROR_ALREADY_EXISTS, GetLastError, HANDLE, WAIT_OBJECT_0,
};
use windows::Win32::System::Threading::{CreateEventW, INFINITE, ResetEvent, SetEvent, WaitForSingleObject};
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
    shown: Option<Event>,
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
    let name = name(dir);
    for _ in 0..TRIES {
        let (show, shown, first) = match open(&name) {
            Ok(events) => events,
            Err(error) if error.code() == E_ACCESSDENIED => return Claim::Stuck,
            // Better two copies than none.
            Err(_) => return Claim::First(Requests { asked: unbounded_channel().1, shown: None }),
        };
        if first {
            return Claim::First(listen(show, shown));
        }
        shown.reset();
        // SAFETY: no pointers are involved.
        let _ = unsafe { AllowSetForegroundWindow(ASFW_ANY) };
        show.set();
        if shown.wait(1000) {
            return Claim::Shown;
        }
        // It may be about to start or to end. The names disappear with the last handle, so ours must not stay open.
    }
    Claim::Stuck
}

/// The event that asks for the window, the one that answers, and whether no other copy had them.
fn open(name: &str) -> Result<(Event, Event, bool)> {
    let (show, first) = Event::open(&format!("Local\\{name}.Show"))?;
    let (shown, _) = Event::open(&format!("Local\\{name}.Shown"))?;
    Ok((show, shown, first))
}

fn listen(show: Event, shown: Event) -> Requests {
    let (tx, asked) = unbounded_channel();
    let _ = std::thread::Builder::new()
        .name("show".into())
        .spawn(move || while show.wait(INFINITE) && tx.send(()).is_ok() {});
    Requests { asked, shown: Some(shown) }
}

/// Copies with their own data folder may run beside each other.
fn name(dir: &Path) -> String {
    use std::hash::{Hash as _, Hasher as _};
    if std::env::var_os("HERMES_LIGHT_DATA").is_none_or(|dir| dir.is_empty()) {
        return "HermesLightNative".into();
    }
    let dir = std::path::absolute(dir).unwrap_or_else(|_| dir.to_owned());
    let mut hasher = std::hash::DefaultHasher::new();
    dir.to_string_lossy().to_lowercase().hash(&mut hasher);
    format!("HermesLightNative.{:016x}", hasher.finish())
}

/// A named event that falls back after it woke one waiter.
struct Event(HANDLE);

// SAFETY: the handle belongs to the process, not to a thread.
unsafe impl Send for Event {}

impl Event {
    /// Also tells whether the event is new.
    fn open(name: &str) -> Result<(Event, bool)> {
        // SAFETY: the name outlives the call, and nothing comes between it and the question for its result.
        unsafe {
            let event = Event(CreateEventW(None, false, false, &HSTRING::from(name))?);
            let new = GetLastError() != ERROR_ALREADY_EXISTS;
            Ok((event, new))
        }
    }

    fn set(&self) {
        // SAFETY: the handle is open.
        let _ = unsafe { SetEvent(self.0) };
    }

    fn reset(&self) {
        // SAFETY: as above.
        let _ = unsafe { ResetEvent(self.0) };
    }

    fn wait(&self, milliseconds: u32) -> bool {
        // SAFETY: as above.
        unsafe { WaitForSingleObject(self.0, milliseconds) == WAIT_OBJECT_0 }
    }
}

impl Drop for Event {
    fn drop(&mut self) {
        // SAFETY: nothing uses the handle after this.
        let _ = unsafe { CloseHandle(self.0) };
    }
}
