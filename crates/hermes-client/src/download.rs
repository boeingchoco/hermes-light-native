//! A download that appears under its name only when it is whole.

use crate::error::{Error, Result};
use std::path::{Path, PathBuf};
use tokio::fs::{self, File};
use tokio::io::AsyncWriteExt as _;
use uuid::Uuid;

/// Grows beside its target, so that the last step is only a new name. Dropped before that it leaves nothing behind.
pub(crate) struct Download {
    file: Option<File>,
    path: PathBuf,
    target: PathBuf,
}

impl Download {
    pub async fn start(target: PathBuf) -> Result<Download> {
        let path = target.with_file_name(format!(".{}.part", Uuid::new_v4()));
        let file = File::create_new(&path).await.map_err(failed)?;
        Ok(Download { file: Some(file), path, target })
    }

    pub async fn write(&mut self, bytes: &[u8]) -> Result<()> {
        match &mut self.file {
            Some(file) => file.write_all(bytes).await.map_err(failed),
            None => Ok(()),
        }
    }

    /// Takes the place of the file that has the name of the target, if there is one.
    pub async fn finish(mut self) -> Result<()> {
        if let Some(mut file) = self.file.take() {
            // The last write can still fail.
            file.flush().await.map_err(failed)?;
            file.sync_all().await.map_err(failed)?;
            // Windows does not rename an open file.
            drop(file.into_std().await);
        }
        fs::rename(&self.path, &self.target).await.map_err(failed)?;
        self.path = PathBuf::new();
        Ok(())
    }
}

impl Drop for Download {
    fn drop(&mut self) {
        self.file = None;
        if self.path != Path::new("") {
            let _ = std::fs::remove_file(&self.path);
        }
    }
}

fn failed(error: std::io::Error) -> Error {
    Error::Disk(error.to_string())
}
