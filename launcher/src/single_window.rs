//! At most one launcher window per data folder. The command line and MCP server are not limited.

use std::fs::{File, TryLockError};
use std::path::Path;
use std::time::{Duration, Instant};

/// Another window holds the lock.
#[derive(Debug)]
pub struct AlreadyOpen;

/// Locks `dir` for this window, waiting up to `wait` for one that is closing (a restart after an
/// update or a move). Keep the file for as long as the window lives: the system releases the lock
/// when it closes, so a crash leaves nothing stale. `Ok(None)`: the folder can't be locked (a
/// read-only or unsupported disk), which must not keep the launcher from opening.
pub fn acquire(dir: &Path, wait: Duration) -> Result<Option<File>, AlreadyOpen> {
    let open = || {
        std::fs::create_dir_all(dir)?;
        File::options()
            .create(true)
            .truncate(false)
            .write(true)
            .open(dir.join("window.lock"))
    };
    let Ok(file) = open() else {
        return Ok(None);
    };
    let deadline = Instant::now() + wait;
    loop {
        match file.try_lock() {
            Ok(()) => return Ok(Some(file)),
            Err(TryLockError::WouldBlock) if Instant::now() < deadline => {
                std::thread::sleep(Duration::from_millis(100));
            }
            Err(TryLockError::WouldBlock) => return Err(AlreadyOpen),
            Err(TryLockError::Error(_)) => return Ok(None),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_second_window_is_refused_until_the_first_closes() {
        let dir = tempfile::tempdir().unwrap();
        let first = acquire(dir.path(), Duration::ZERO).unwrap();
        assert!(first.is_some());
        assert!(acquire(dir.path(), Duration::ZERO).is_err());
        drop(first);
        assert!(acquire(dir.path(), Duration::ZERO).unwrap().is_some());
    }
}
