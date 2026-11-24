use std::{
    fs::{self, File, OpenOptions, TryLockError},
    io::{Read, Seek, SeekFrom, Write},
    path::Path,
};

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InstanceInfo {
    pub pid: u32,
    pub port: u16,
    pub url: String,
}

pub enum AcquireOutcome {
    Acquired(InstanceLock),
    AlreadyRunning(Option<InstanceInfo>),
}

pub struct InstanceLock {
    file: File,
}

impl InstanceLock {
    pub fn try_acquire(lock_path: &Path) -> Result<AcquireOutcome> {
        if let Some(parent) = lock_path.parent() {
            fs::create_dir_all(parent)
                .with_context(|| format!("create lock directory {}", parent.display()))?;
        }
        let mut file = OpenOptions::new()
            .create(true)
            .read(true)
            .write(true)
            .truncate(false)
            .open(lock_path)
            .with_context(|| format!("open lock file {}", lock_path.display()))?;

        match file.try_lock() {
            Ok(()) => Ok(AcquireOutcome::Acquired(Self { file })),
            Err(TryLockError::WouldBlock) => {
                let info = read_instance_info(&mut file);
                Ok(AcquireOutcome::AlreadyRunning(info))
            }
            Err(TryLockError::Error(err)) => {
                Err(err).with_context(|| format!("lock {}", lock_path.display()))
            }
        }
    }

    pub fn write_info(&mut self, info: &InstanceInfo) -> Result<()> {
        let payload = serde_json::to_vec(info)?;
        self.file.set_len(0)?;
        self.file.seek(SeekFrom::Start(0))?;
        self.file.write_all(&payload)?;
        self.file.flush()?;
        Ok(())
    }
}

fn read_instance_info(file: &mut File) -> Option<InstanceInfo> {
    let mut raw = String::new();
    file.seek(SeekFrom::Start(0)).ok()?;
    file.read_to_string(&mut raw).ok()?;
    serde_json::from_str::<InstanceInfo>(raw.trim()).ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    #[test]
    fn second_acquire_reports_already_running_with_metadata() {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!(
            "miiru-instance-lock-{}-{nanos}",
            std::process::id()
        ));
        let lock_path = dir.join("instance.lock");

        let mut first = match InstanceLock::try_acquire(&lock_path).unwrap() {
            AcquireOutcome::Acquired(lock) => lock,
            AcquireOutcome::AlreadyRunning(_) => panic!("expected first acquire to succeed"),
        };
        let expected = InstanceInfo {
            pid: std::process::id(),
            port: 3456,
            url: "http://127.0.0.1:3456".into(),
        };
        first.write_info(&expected).unwrap();

        match InstanceLock::try_acquire(&lock_path).unwrap() {
            AcquireOutcome::Acquired(_) => panic!("expected second acquire to see running instance"),
            AcquireOutcome::AlreadyRunning(info) => assert_eq!(info, Some(expected)),
        }

        drop(first);

        match InstanceLock::try_acquire(&lock_path).unwrap() {
            AcquireOutcome::Acquired(_) => {}
            AcquireOutcome::AlreadyRunning(_) => panic!("expected acquire after drop to succeed"),
        }

        let _ = fs::remove_dir_all(dir);
    }
}
