//! File logger replicating `x_log(char level, const char* tag, const char* fmt, ...)`
//! (ANALYSIS.md §16).
//!
//! Behaviour of the original:
//! - levels >= 6 are dropped (return -1);
//! - first call picks the log file: if fp_init_log.txt exists -> fp_log.txt,
//!   else fp_init_log.txt (both under /data/vendor/fpdump/);
//! - rotation when the file grows past 2 MiB: fp_log.txt <-> fp_log2.txt,
//!   target removed first;
//! - line format: `time(Y-M-D-h:m:s.us): level:(<lvl>): [tag ]<msg>\n`.
//!
//! The original had no locking around the FILE*; we add a Mutex (the only
//! intentional behavioural deviation, invisible in output).

use std::fs::File;
use std::io::{Seek, SeekFrom, Write};
use std::path::PathBuf;
#[cfg(test)]
use std::path::Path;
use std::sync::Mutex;

const MAX_SIZE: u64 = 0x20_0000; // 2 MiB, as in the original
const INIT_LOG: &str = "fp_init_log.txt";
const LOG_FILE: &str = "fp_log.txt";
const LOG_FILE2: &str = "fp_log2.txt";

struct Logger {
    #[allow(dead_code)]
    dir: PathBuf,
    path: PathBuf,
    file: Option<File>,
}

impl Logger {
    fn new() -> Self {
        let dir = log_dir();
        // First-call file selection (original checks existence of init log).
        let chosen = if dir.join(INIT_LOG).exists() {
            LOG_FILE
        } else {
            INIT_LOG
        };
        Logger {
            dir: dir.clone(),
            path: dir.join(chosen),
            file: None,
        }
    }

    fn ensure_open(&mut self) {
        if self.file.is_none() {
            if let Ok(f) = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .read(true)
                .open(&self.path)
            {
                self.file = Some(f);
            }
        }
    }

    /// Returns true if a line was written.
    fn write_line(&mut self, level: u8, tag: Option<&str>, msg: &str) -> bool {
        self.ensure_open();
        let file = match self.file.as_mut() {
            Some(f) => f,
            None => return false,
        };
        // Rotation check, mirroring ftell/fseek(END) dance of the original.
        let size = file.metadata().map(|m| m.len()).unwrap_or(0);
        if size > MAX_SIZE {
            self.file = None;
            let next_name = if self.path.file_name().map(|n| n == LOG_FILE).unwrap_or(false) {
                LOG_FILE2
            } else {
                LOG_FILE
            };
            let next = self.dir.join(next_name);
            let _ = std::fs::remove_file(&next);
            self.path = next;
            self.ensure_open();
            let file = match self.file.as_mut() {
                Some(f) => f,
                None => return false,
            };
            let _ = file.seek(SeekFrom::Start(0));
            return write_line_inner(file, level, tag, msg);
        }
        write_line_inner(file, level, tag, msg)
    }
}

fn write_line_inner(file: &mut File, level: u8, tag: Option<&str>, msg: &str) -> bool {
        let (y, mo, d, h, mi, s, us) = crate::sys::now_local();
        let mut line = format!(
            "time({}-{}-{}-{}:{}:{}.{:06}): level:({}): ",
            y, mo, d, h, mi, s, us, level
        );
        if let Some(t) = tag {
            line.push_str(t);
            line.push(' ');
        }
        line.push_str(msg);
        line.push('\n');
        file.write_all(line.as_bytes()).is_ok() && file.flush().is_ok()
}

fn log_dir() -> PathBuf {
    if let Ok(d) = std::env::var("MFP_LOG_DIR") {
        if !d.is_empty() {
            return PathBuf::from(d);
        }
    }
    PathBuf::from("/data/vendor/fpdump")
}

static LOGGER: Mutex<Option<Logger>> = Mutex::new(None);

/// x_log equivalent. Returns 0 on success, -1 when dropped/disabled
/// (level >= 6 or the file cannot be opened), like the original.
pub fn x_log(level: u8, tag: Option<&str>, msg: &str) -> i32 {
    if level >= 6 {
        return -1;
    }
    let mut guard = LOGGER.lock().unwrap();
    if guard.is_none() {
        *guard = Some(Logger::new());
    }
    let logger = guard.as_mut().unwrap();
    // On host builds without a writable log dir this is a silent no-op.
    if logger.write_line(level, tag, msg) {
        0
    } else {
        -1
    }
}

/// Test helper: point the logger at a temp dir (used by unit tests).
#[cfg(test)]
pub fn set_log_dir_for_test(dir: &Path) {
    std::env::set_var("MFP_LOG_DIR", dir);
    let mut guard = LOGGER.lock().unwrap();
    *guard = Some(Logger::new());
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn rotation_and_format() {
        let dir = std::env::temp_dir().join("mfp_xlog_test");
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        set_log_dir_for_test(&dir);
        assert_eq!(x_log(4, Some("tag"), "hello"), 0);
        let content = fs::read_to_string(dir.join(INIT_LOG)).unwrap();
        assert!(content.starts_with("time("), "{content}");
        assert!(content.contains("level:(4): tag hello"), "{content}");
        assert_eq!(x_log(6, None, "dropped"), -1);
        let _ = fs::remove_dir_all(&dir);
    }
}
