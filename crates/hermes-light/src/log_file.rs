//! A small log in the data folder. It never holds messages, addresses with secrets, or tokens.

use log::{LevelFilter, Log, Metadata, Record};
use parking_lot::Mutex;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};

/// Of one file. The one before it is kept.
const LIMIT: u64 = 2 * 1024 * 1024;

struct Out {
    path: PathBuf,
    file: Option<File>,
    size: u64,
}

impl Out {
    fn open(path: PathBuf) -> io::Result<Out> {
        let file = append(&path)?;
        let size = file.metadata()?.len();
        Ok(Out { path, file: Some(file), size })
    }

    fn write(&mut self, line: &str) {
        self.size += line.len() as u64;
        if self.size > LIMIT {
            // Closed first, then moved and opened again.
            self.file = None;
            let _ = fs::rename(&self.path, self.path.with_file_name("app.old.log"));
            // Also when another program held the file: the next try comes after as much text again.
            self.size = line.len() as u64;
        }
        if self.file.is_none() {
            self.file = append(&self.path).ok();
        }
        if let Some(file) = &mut self.file {
            let _ = file.write_all(line.as_bytes());
        }
    }
}

fn append(path: &Path) -> io::Result<File> {
    OpenOptions::new().create(true).append(true).open(path)
}

struct FileLog(Mutex<Out>);

impl Log for FileLog {
    fn enabled(&self, metadata: &Metadata<'_>) -> bool {
        let ours = metadata.target().starts_with("hermes");
        metadata.level() <= if ours { LevelFilter::Info } else { LevelFilter::Warn }
    }

    fn log(&self, record: &Record<'_>) {
        if self.enabled(record.metadata()) {
            let at = chrono::Local::now().format("%Y-%m-%d %H:%M:%S%.3f");
            let line = format!("{at} {} {}: {}\n", record.level(), record.target(), record.args());
            self.0.lock().write(&line);
            if cfg!(debug_assertions) {
                eprint!("{line}");
            }
        }
    }

    fn flush(&self) {}
}

/// The folder of the logs, which exists afterwards if that is possible.
pub fn folder(dir: &Path) -> PathBuf {
    let folder = dir.join("logs");
    let _ = fs::create_dir_all(&folder);
    folder
}

/// Starts logging to `logs/app.log`.
pub fn start(dir: &Path) {
    if let Ok(out) = Out::open(folder(dir).join("app.log"))
        && log::set_boxed_logger(Box::new(FileLog(Mutex::new(out)))).is_ok()
    {
        log::set_max_level(LevelFilter::Info);
        std::panic::set_hook(Box::new(|info| {
            log::error!("panic: {info}\n{}", std::backtrace::Backtrace::force_capture())
        }));
        log::info!("Hermes Light Native {} starts", env!("CARGO_PKG_VERSION"));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_log_does_not_grow_for_ever() {
        let dir = std::env::temp_dir().join(format!("hermes-light-{}", uuid::Uuid::new_v4()));
        let folder = folder(&dir);
        let mut out = Out::open(folder.join("app.log")).unwrap();
        let line = |letter: &str| letter.repeat(LIMIT as usize / 2);
        for letter in ["a", "b", "c"] {
            out.write(&line(letter));
        }
        // Also over a restart.
        let mut out = Out::open(folder.join("app.log")).unwrap();
        out.write(&line("d"));
        out.write("e");
        assert!(fs::read_to_string(folder.join("app.old.log")).unwrap() == line("c") + &line("d"));
        assert_eq!(fs::read_to_string(folder.join("app.log")).unwrap(), "e");
        // Opening it again can fail for a moment. The next line tries once more.
        out.file = None;
        out.write("f");
        assert_eq!(fs::read_to_string(folder.join("app.log")).unwrap(), "ef");
        fs::remove_dir_all(dir).unwrap();
    }
}
