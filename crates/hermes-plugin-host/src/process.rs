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
    Input(Vec<u8>, Option<Instant>),
    Reply(Box<Frame>),
    Exit,
    Close,
}

pub struct Worker(SyncSender<Message>);
impl Drop for Worker {
    fn drop(&mut self) {
        let _ = self.0.try_send(Message::Close);
    }
}

impl Worker {
    pub fn launch(
        exe: &Path,
        source: String,
        config: Value,
        mut deliver: impl FnMut(Frame) -> bool + Send + 'static,
    ) -> io::Result<Self> {
        COUNT
            .try_update(Ordering::Relaxed, Ordering::Relaxed, |n| (n < 12).then_some(n + 1))
            .map_err(|_| io::ErrorKind::WouldBlock)?;
        let slot = Slot;
        let config = serde_json::to_vec(&config)?;
        if source.len() > MAX_SOURCE || config.len() > LIMIT {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        let mut command = Command::new(exe);
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            command.creation_flags(0x08000000);
        }
        let mut child = Running(
            command.arg(ARG).env_clear().stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn()?,
            slot,
        );
        let mut input = child.0.stdin.take().unwrap();
        let mut output = child.0.stdout.take().unwrap();
        let (send, rx) = mpsc::sync_channel(20);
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
        thread::Builder::new().spawn(move || {
            let _child = child;
            let mut pending = VecDeque::new();
            let mut deadline = Some(Instant::now() + Duration::from_secs(3));
            let mut timer = None;
            let mut closing = false;
            let mut click = None;
            loop {
                let wake = deadline.or(timer);
                let message = match wake {
                    Some(time) => rx.recv_timeout(time.saturating_duration_since(Instant::now())),
                    None => rx.recv().map_err(|_| RecvTimeoutError::Disconnected),
                };
                match message {
                    Ok(Message::Close) => {
                        if closing {
                            break;
                        }
                        closing = true;
                        pending.clear();
                        pending.push_back((serde_json::to_vec(&Event::Stop).unwrap(), None));
                        deadline = None;
                    }
                    Ok(Message::Input(data, at)) if !closing && pending.len() < 16 => pending.push_back((data, at)),
                    Ok(Message::Reply(mut frame)) if deadline.is_some() && !closing => {
                        deadline = None;
                        timer = frame.next.map(|ms| Instant::now() + Duration::from_millis(ms.max(16) as u64));
                        frame.click = click.take();
                        if !deliver(*frame) {
                            break;
                        }
                    }
                    Err(RecvTimeoutError::Timeout) if deadline.is_none() => {
                        pending.push_back((serde_json::to_vec(&Event::Tick).unwrap(), None))
                    }
                    _ => break,
                }
                if deadline.is_some_and(|until| Instant::now() >= until) {
                    break;
                }
                if deadline.is_none()
                    && let Some((data, at)) = pending.pop_front()
                {
                    click = at;
                    if requests.try_send(data).is_err() {
                        break;
                    }
                    deadline = Some(Instant::now() + Duration::from_secs(1));
                }
            }
        })?;
        Ok(Self(send))
    }

    pub fn send(&self, event: Event) -> io::Result<()> {
        let bytes = serde_json::to_vec(&event)?;
        if bytes.len() > LIMIT {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        let at = matches!(event, Event::Click { .. }).then(Instant::now);
        self.0.try_send(Message::Input(bytes, at)).map_err(|_| io::ErrorKind::WouldBlock.into())
    }
}
