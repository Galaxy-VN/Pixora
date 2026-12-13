//! Collects Explorer "Pixora ▸" invocations into one batch. Explorer starts one process per
//! selected file; the first becomes the leader and processes every file the others queue.
use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::os::windows::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::marks::StoreLock;

/// How long the leader waits for Explorer to start the other processes before each batch.
pub const QUIET: Duration = Duration::from_millis(400);

/// ERROR_SHARING_VIOLATION: another process holds the leader file open.
const SHARING_VIOLATION: i32 = 32;

pub struct Queue {
    list: PathBuf,
    lock: PathBuf,
    leader: PathBuf,
}

pub struct Leader<'a> {
    queue: &'a Queue,
    /// Held open without sharing while leading; dropping it hands leadership over.
    held: Option<File>,
}

impl Queue {
    /// Queue files for one command (e.g. "convert-png") inside `dir`.
    pub fn new(dir: &Path, command: &str) -> Self {
        Self {
            list: dir.join(format!("shell-{command}.list")),
            lock: dir.join(format!("shell-{command}.lock")),
            leader: dir.join(format!("shell-{command}.leader")),
        }
    }

    /// Queues `file`. Returns the leader when no other process is leading; then the caller must
    /// drain the queue with `Leader::take` until it comes back empty.
    pub fn enqueue(&self, file: &Path) -> io::Result<Option<Leader<'_>>> {
        let text = file.to_str().ok_or_else(|| {
            io::Error::new(io::ErrorKind::InvalidInput, "path is not valid Unicode")
        })?;
        let _lock = StoreLock::acquire(&self.lock)?;
        let held = match OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .share_mode(0)
            .open(&self.leader)
        {
            Ok(handle) => Some(handle),
            Err(error) if error.raw_os_error() == Some(SHARING_VIOLATION) => None,
            Err(error) => return Err(error),
        };
        // Appended last: if this fails nothing was queued, so the caller can process the file itself.
        writeln!(
            OpenOptions::new()
                .create(true)
                .append(true)
                .open(&self.list)?,
            "{text}"
        )?;
        Ok(held.map(|held| Leader {
            queue: self,
            held: Some(held),
        }))
    }
}

impl Leader<'_> {
    /// Takes every queued file. An empty result means the queue is drained, and leadership was
    /// released under the lock, so a file queued afterwards starts a new leader.
    pub fn take(&mut self) -> io::Result<Vec<PathBuf>> {
        let _lock = StoreLock::acquire(&self.queue.lock)?;
        let text = match fs::read_to_string(&self.queue.list) {
            Ok(text) => text,
            Err(error) if error.kind() == io::ErrorKind::NotFound => String::new(),
            Err(error) => return Err(error),
        };
        let files: Vec<PathBuf> = text
            .lines()
            .filter(|line| !line.is_empty())
            .map(PathBuf::from)
            .collect();
        if files.is_empty() {
            self.held = None;
        } else {
            fs::remove_file(&self.queue.list)?;
        }
        Ok(files)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    struct TempDir(PathBuf);

    impl TempDir {
        fn new() -> Self {
            static NEXT: AtomicU64 = AtomicU64::new(0);
            let path = std::env::temp_dir().join(format!(
                "pixora-shell-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            fs::create_dir_all(&path).expect("create test directory");
            Self(path)
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn first_caller_leads_and_collects_every_queued_file() -> io::Result<()> {
        let temp = TempDir::new();
        let queue = Queue::new(temp.0.as_path(), "convert-png");
        let mut leader = queue
            .enqueue(Path::new("a.jpg"))?
            .expect("first caller leads");
        assert!(queue.enqueue(Path::new("b.jpg"))?.is_none());
        assert_eq!(
            leader.take()?,
            [PathBuf::from("a.jpg"), PathBuf::from("b.jpg")]
        );
        assert!(leader.take()?.is_empty());
        assert!(queue.enqueue(Path::new("c.jpg"))?.is_some());
        Ok(())
    }
}
