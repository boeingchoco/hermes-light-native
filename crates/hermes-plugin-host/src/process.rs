use super::*;
use std::{
    collections::VecDeque,
    path::Path,
    process::{Child, Command, Stdio},
    sync::{
        Condvar,
        mpsc::{self, RecvTimeoutError, SyncSender},
    },
    thread,
};

/// Room for so many children. An ending child keeps its place until it is gone.
struct Places {
    free: Mutex<usize>,
    freed: Condvar,
}
static RUNNING: Places = Places::new(12);
/// Reading a declaration must work while all plugins run.
static READING: Places = Places::new(1);
/// Longer than the last turn of a child that ends.
const WAIT: Duration = Duration::from_secs(5);

impl Places {
    const fn new(count: usize) -> Self {
        Self { free: Mutex::new(count), freed: Condvar::new() }
    }
    fn take(&'static self, wait: Duration) -> io::Result<Slot> {
        let (mut free, _) = self.freed.wait_timeout_while(self.free.lock().unwrap(), wait, |free| *free == 0).unwrap();
        *free = free.checked_sub(1).ok_or(io::ErrorKind::WouldBlock)?;
        Ok(Slot(self))
    }
}
struct Slot(&'static Places);
impl Drop for Slot {
    fn drop(&mut self) {
        *self.0.free.lock().unwrap() += 1;
        self.0.freed.notify_one();
    }
}

struct Running {
    child: Child,
    _slot: Slot,
}
impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

enum Message {
    Wake,
    Reply(Box<Frame>),
    Exit,
}

pub(super) const START: Duration = Duration::from_secs(10);
/// Reading a declaration parses the whole file, which takes seconds for a megabyte. Nothing waits for it but a dialog.
pub(super) const READ: Duration = Duration::from_secs(30);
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

/// What a newer event of the same kind replaces while it still waits.
#[derive(PartialEq, Clone, Copy)]
enum Latest {
    Field(u32),
    Size(u32),
    Hover(u32),
    View,
    State,
}

struct Pending {
    latest: Option<Latest>,
    reply: bool,
    bytes: Vec<u8>,
    click: Option<Instant>,
    cause: Cause,
}
#[derive(Default)]
struct Queue {
    pending: VecDeque<Pending>,
    closing: bool,
}

/// So many events may wait, and as many replies: a plugin has no more requests open at once. The replies have places
/// of their own, because a promise whose reply is lost never settles.
const PLACES: usize = 32;

fn encode(event: &impl serde::Serialize) -> io::Result<Vec<u8>> {
    let bytes = serde_json::to_vec(event)?;
    if bytes.len() > LIMIT { Err(io::ErrorKind::InvalidInput.into()) } else { Ok(bytes) }
}

/// Adds newer fields to the changes that still wait.
fn merge(waiting: &[u8], newer: &Value) -> io::Result<Vec<u8>> {
    let mut event: Value = serde_json::from_slice(waiting)?;
    if let (Some(fields), Some(newer)) = (event["value"].as_object_mut(), newer.as_object()) {
        fields.extend(newer.clone());
    }
    encode(&event)
}

impl Queue {
    fn push(&mut self, event: Event) -> io::Result<()> {
        let bytes = encode(&event)?;
        let latest = match event {
            Event::Change { id, .. } => Some(Latest::Field(id)),
            Event::Size { id, .. } => Some(Latest::Size(id)),
            Event::Hover { id, .. } => Some(Latest::Hover(id)),
            Event::View { .. } => Some(Latest::View),
            Event::State { .. } => Some(Latest::State),
            _ => None,
        };
        // Never across a click or a key: it saw the older value.
        if latest.is_some()
            && let Some(last) =
                self.pending.iter_mut().rev().take_while(|p| p.latest.is_some()).find(|p| p.latest == latest)
        {
            last.bytes = match &event {
                Event::View { value } | Event::State { value } => merge(&last.bytes, value)?,
                _ => bytes,
            };
            return Ok(());
        }
        let reply = matches!(event, Event::Reply { .. });
        if self.pending.iter().filter(|p| p.reply == reply).count() >= PLACES {
            return Err(io::ErrorKind::WouldBlock.into());
        }
        self.pending.push_back(Pending {
            latest,
            reply,
            bytes,
            click: matches!(event, Event::Click { .. }).then(Instant::now),
            cause: event.cause(),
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
    /// Waits a few seconds for a slot, so never call it on the window's thread.
    /// The next turn begins when `deliver` has returned.
    pub fn launch_from(
        exe: &Path,
        source: impl FnOnce() -> io::Result<String>,
        config: Value,
        deliver: impl FnMut(Frame) -> bool + Send + 'static,
    ) -> io::Result<Self> {
        Self::begin(&RUNNING, START, exe, source, config, deliver)
    }

    fn begin(
        places: &'static Places,
        start: Duration,
        exe: &Path,
        source: impl FnOnce() -> io::Result<String>,
        config: Value,
        mut deliver: impl FnMut(Frame) -> bool + Send + 'static,
    ) -> io::Result<Self> {
        let slot = places.take(WAIT)?;
        let source = source()?;
        let config = serde_json::to_vec(&config)?;
        if source.len() > MAX_SOURCE || config.len() > LIMIT {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        let mut command = command(exe);
        command.arg(ARG).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null());
        let mut running = Running { child: command.spawn()?, _slot: slot };
        let mut input = running.child.stdin.take().unwrap();
        let mut output = running.child.stdout.take().unwrap();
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
            let _running = running;
            let mut deadline = Some(Instant::now() + start);
            let mut timer = None;
            let mut ticked = false;
            let (mut click, mut cause) = (None, Cause::Nothing);
            let mut stopping = false;
            loop {
                let message = match deadline.or(timer) {
                    Some(time) => rx.recv_timeout(time.saturating_duration_since(Instant::now())),
                    None => rx.recv().map_err(|_| RecvTimeoutError::Disconnected),
                };
                match message {
                    Ok(Message::Reply(mut frame)) if deadline.is_some() && !stopping => {
                        deadline = None;
                        // Space repeated ticks apart without postponing an overdue timer on every input.
                        let minimum = if ticked { 16 } else { 0 };
                        timer = frame.next.map(|ms| Instant::now() + Duration::from_millis(ms.max(minimum) as u64));
                        (frame.click, frame.cause) = (click.take(), std::mem::take(&mut cause));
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
                // Alternate when both sides stay busy. A timer never inherits the previous gesture.
                ticked =
                    !stopping && (!ticked || queue.pending.is_empty()) && timer.is_some_and(|t| Instant::now() >= t);
                let input = if ticked {
                    Some(Pending {
                        latest: None,
                        reply: false,
                        bytes: serde_json::to_vec(&Event::Tick).unwrap(),
                        click: None,
                        cause: Cause::Nothing,
                    })
                } else {
                    queue.pending.pop_front()
                };
                if let Some(input) = input {
                    (click, cause) = (input.click, input.cause);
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

/// What a module declares, read in a child that never runs it. Waits for the answer.
pub fn inspect(exe: &Path, source: String) -> Option<Declaration> {
    let (tx, rx) = mpsc::sync_channel(1);
    let config = serde_json::json!({"inspect":true});
    let _worker = Worker::begin(
        &READING,
        READ,
        exe,
        || Ok(source),
        config,
        move |frame| {
            let _ = tx.try_send(frame.declaration);
            false
        },
    )
    .ok()?;
    rx.recv_timeout(READ + Duration::from_secs(1)).ok()?
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn waiting_deltas_merge_by_field_until_a_click() {
        let mut q = Queue::default();
        q.push(Event::State { value: json!({"gateway":"open","busy":false,"focusedUsage":{"input":3}}) }).unwrap();
        q.push(Event::View { value: json!({"width":420,"dark":true}) }).unwrap();
        q.push(Event::State { value: json!({"busy":true,"focusedUsage":null}) }).unwrap();
        q.push(Event::View { value: json!({"width":640}) }).unwrap();
        q.push(Event::Click { id: 1, count: 1 }).unwrap();
        q.push(Event::State { value: json!({"busy":false}) }).unwrap();
        assert_eq!(q.pending.len(), 4);
        let value = |i: usize| serde_json::from_slice::<Value>(&q.pending[i].bytes).unwrap()["value"].clone();
        assert_eq!(value(0), json!({"gateway":"open","busy":true,"focusedUsage":null}));
        assert_eq!(value(1), json!({"width":640,"dark":true}));
        assert_eq!(value(3), json!({"busy":false}));
    }

    #[test]
    fn measurements_cannot_crowd_out_a_batch_of_replies() {
        let mut q = Queue::default();
        for id in 0..32 {
            q.push(Event::Size { id, value: Size { x: 0., y: 0., width: 1., height: 1. } }).unwrap();
        }
        for id in 0..32 {
            q.push(Event::Reply { id, ok: true, value: id.into() }).unwrap();
        }
        let mut seen = Vec::new();
        while let Some(input) = q.pending.pop_front() {
            let event: Value = serde_json::from_slice(&input.bytes).unwrap();
            if event["kind"] == "reply" {
                seen.push(event["id"].as_u64().unwrap());
            }
        }
        assert_eq!(seen, (0..32).collect::<Vec<_>>());
    }

    #[test]
    fn a_start_waits_for_a_place_but_not_for_ever() {
        static ONE: Places = Places::new(1);
        let slot = ONE.take(Duration::ZERO).unwrap();
        assert_eq!(ONE.take(Duration::from_millis(20)).err().unwrap().kind(), io::ErrorKind::WouldBlock);
        let ending = thread::spawn(move || {
            thread::sleep(Duration::from_millis(50));
            drop(slot);
        });
        assert!(ONE.take(WAIT).is_ok());
        ending.join().unwrap();
        assert!(WAIT > TURN);
    }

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
            q.push(Event::Change { id: 1, value: n.into(), seq: n }).unwrap();
            q.push(Event::View { value: n.into() }).unwrap();
        }
        assert_eq!(q.pending.len(), 2);
        q.push(Event::Click { id: 2, count: 1 }).unwrap();
        q.push(Event::Change { id: 1, value: 4.into(), seq: 6 }).unwrap();
        assert_eq!(q.pending.len(), 4);
        assert_eq!(START.as_secs(), 10);
        assert_eq!(TURN.as_secs(), 2);
    }
}
