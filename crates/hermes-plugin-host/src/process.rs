use super::*;
use std::{
    collections::VecDeque,
    path::Path,
    process::{Child, Command, Stdio},
    sync::{
        atomic::{AtomicUsize, Ordering},
        mpsc::{self, RecvTimeoutError, SyncSender},
    },
    thread,
};

static COUNT: AtomicUsize = AtomicUsize::new(0);
struct Slot;
impl Drop for Slot {
    fn drop(&mut self) {
        COUNT.fetch_sub(1, Ordering::Relaxed);
    }
}

struct Running(Child, Slot);
impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

enum Message {
    Wake,
    Reply(Box<Frame>),
    Exit,
}

pub(super) const START: Duration = Duration::from_secs(10);
const TURN: Duration = Duration::from_secs(2);

fn command(exe: &Path) -> Command {
    let mut command = Command::new(exe);
    command.env_clear();
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x08000000);
        for key in ["SystemRoot", "windir"] {
            if let Some(dir) = std::env::var_os(key) {
                command.env(key, dir);
            }
        }
    }
    command
}

struct Pending {
    field: Option<u32>,
    bytes: Vec<u8>,
    click: Option<Instant>,
}
#[derive(Default)]
struct Queue {
    pending: VecDeque<Pending>,
    closing: bool,
}

impl Queue {
    fn push(&mut self, event: Event) -> io::Result<()> {
        let bytes = serde_json::to_vec(&event)?;
        if bytes.len() > LIMIT {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        let field = if let Event::Change { id, .. } = event { Some(id) } else { None };
        if let Some(id) = field
            && let Some(last) =
                self.pending.iter_mut().rev().take_while(|p| p.field.is_some()).find(|p| p.field == Some(id))
        {
            last.bytes = bytes;
            return Ok(());
        }
        if self.pending.len() >= 32 {
            return Err(io::ErrorKind::WouldBlock.into());
        }
        self.pending.push_back(Pending {
            field,
            bytes,
            click: matches!(event, Event::Click { .. }).then(Instant::now),
        });
        Ok(())
    }
}
pub struct Worker {
    wake: SyncSender<Message>,
    queue: Arc<Mutex<Queue>>,
}
impl Drop for Worker {
    fn drop(&mut self) {
        self.queue.lock().unwrap().closing = true;
        // A full channel already guarantees the supervisor will check the flag.
        let _ = self.wake.try_send(Message::Wake);
    }
}

impl Worker {
    pub fn launch(
        exe: &Path,
        source: String,
        config: Value,
        deliver: impl FnMut(Frame) -> bool + Send + 'static,
    ) -> io::Result<Self> {
        Self::launch_from(exe, || Ok(source), config, deliver)
    }

    /// Reserve the slot before reading a potentially large module. A large
    /// set of enabled plugins must not allocate all their sources at startup.
    pub fn launch_from(
        exe: &Path,
        source: impl FnOnce() -> io::Result<String>,
        config: Value,
        mut deliver: impl FnMut(Frame) -> bool + Send + 'static,
    ) -> io::Result<Self> {
        COUNT
            .try_update(Ordering::Relaxed, Ordering::Relaxed, |n| (n < 12).then_some(n + 1))
            .map_err(|_| io::ErrorKind::WouldBlock)?;
        let slot = Slot;
        let source = source()?;
        let config = serde_json::to_vec(&config)?;
        if source.len() > MAX_SOURCE || config.len() > LIMIT {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        let mut child = Running(
            command(exe).arg(ARG).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn()?,
            slot,
        );
        let mut input = child.0.stdin.take().unwrap();
        let mut output = child.0.stdout.take().unwrap();
        let (send, rx) = mpsc::sync_channel(2);
        let reports = send.clone();
        let (requests, queue) = mpsc::sync_channel::<Vec<u8>>(1);
        // A full pipe must never hold up the watchdog or the window.
        thread::Builder::new().spawn(move || {
            let _ = write(&mut input, source.as_bytes(), MAX_SOURCE).and_then(|_| write(&mut input, &config, LIMIT));
            drop(source);
            for data in queue {
                if write(&mut input, &data, LIMIT).is_err() {
                    break;
                }
            }
        })?;
        thread::Builder::new().spawn(move || {
            while let Ok(frame) = read(&mut output, LIMIT).and_then(|data| Frame::parse(&data)) {
                if reports.send(Message::Reply(Box::new(frame))).is_err() {
                    return;
                }
            }
            let _ = reports.send(Message::Exit);
        })?;
        let queue = Arc::new(Mutex::new(Queue::default()));
        let shared = queue.clone();
        thread::Builder::new().spawn(move || {
            let _child = child;
            let mut deadline = Some(Instant::now() + START);
            let mut timer = None;
            let mut click = None;
            let mut stopping = false;
            loop {
                let message = match deadline.or(timer) {
                    Some(time) => rx.recv_timeout(time.saturating_duration_since(Instant::now())),
                    None => rx.recv().map_err(|_| RecvTimeoutError::Disconnected),
                };
                match message {
                    Ok(Message::Reply(mut frame)) if deadline.is_some() && !stopping => {
                        deadline = None;
                        timer = frame.next.map(|ms| Instant::now() + Duration::from_millis(ms.max(16) as u64));
                        frame.click = click.take();
                        if !deliver(*frame) {
                            break;
                        }
                    }
                    Ok(Message::Wake) => {}
                    Err(RecvTimeoutError::Timeout) if deadline.is_none() => {}
                    _ => break,
                }
                let mut queue = shared.lock().unwrap();
                if stopping || deadline.is_some_and(|t| Instant::now() >= t) {
                    break;
                }
                if queue.closing {
                    // Kill immediately if busy. An idle worker gets a bounded cleanup turn.
                    if deadline.is_some() {
                        break;
                    }
                    queue.pending.clear();
                    let _ = queue.push(Event::Stop);
                    stopping = true;
                }
                if deadline.is_some() {
                    continue;
                }
                if queue.pending.is_empty() && timer.is_some_and(|t| Instant::now() >= t) {
                    let _ = queue.push(Event::Tick);
                }
                if let Some(input) = queue.pending.pop_front() {
                    click = input.click;
                    if requests.try_send(input.bytes).is_err() {
                        break;
                    }
                    deadline = Some(Instant::now() + TURN);
                }
            }
        })?;
        Ok(Self { wake: send, queue })
    }

    pub fn send(&self, event: Event) -> io::Result<()> {
        let mut queue = self.queue.lock().unwrap();
        let wake = queue.pending.is_empty();
        queue.push(event)?;
        if wake && let Err(mpsc::TrySendError::Disconnected(_)) = self.wake.try_send(Message::Wake) {
            return Err(io::ErrorKind::BrokenPipe.into());
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn child_has_only_windows_system_paths() {
        let cmd = command(Path::new("unused"));
        let keys: Vec<_> = cmd.get_envs().map(|(k, _)| k.to_string_lossy().to_ascii_lowercase()).collect();
        if cfg!(windows) {
            assert!(keys.contains(&"systemroot".into()));
            assert!(keys.contains(&"windir".into()));
        }
        assert!(keys.iter().all(|k| k == "systemroot" || k == "windir"));
        #[cfg(unix)]
        assert!(command(Path::new("/usr/bin/env")).output().unwrap().stdout.is_empty());
    }

    #[test]
    fn edits_do_not_cross_clicks() {
        let mut q = Queue::default();
        for n in 0..5 {
            q.push(Event::Change { id: 1, value: n.into() }).unwrap()
        }
        q.push(Event::Click { id: 2 }).unwrap();
        q.push(Event::Change { id: 1, value: 4.into() }).unwrap();
        assert_eq!(q.pending.len(), 3);
        assert_eq!(START.as_secs(), 10);
        assert_eq!(TURN.as_secs(), 2);
    }
}
