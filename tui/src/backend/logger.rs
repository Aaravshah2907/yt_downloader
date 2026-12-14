use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::PathBuf;
use std::sync::Mutex;

use chrono::Local;

pub struct TuiLogger {
    pub out_path: PathBuf,
    pub err_path: PathBuf,
    lock: Mutex<()>,
}

impl TuiLogger {
    pub fn from_default_dir() -> Self {
        let dir = if let Some(custom) = std::env::var_os("RUYTDL_LOG_DIR")
            .or_else(|| std::env::var_os("PYYTDL_LOG_DIR"))
        {
            PathBuf::from(custom)
        } else {
            let home = std::env::var_os("HOME")
                .map(PathBuf::from)
                .unwrap_or_else(|| PathBuf::from("."));
            let target = home.join(".local/state/ruytdl");
            let legacy = home.join(".local/state/pyytdl");
            crate::config::migrate_db_file(&legacy.join("tui.out.log"), &target.join("tui.out.log"));
            crate::config::migrate_db_file(&legacy.join("tui.err.log"), &target.join("tui.err.log"));
            target
        };
        Self::in_dir(dir)
    }

    pub fn in_dir(dir: PathBuf) -> Self {
        let _ = fs::create_dir_all(&dir);
        Self {
            out_path: dir.join("tui.out.log"),
            err_path: dir.join("tui.err.log"),
            lock: Mutex::new(()),
        }
    }

    pub fn log_out(&self, source: &str, message: &str) {
        self.write_line(&self.out_path, source, message);
    }

    pub fn log_err(&self, source: &str, message: &str) {
        self.write_line(&self.err_path, source, message);
    }

    fn write_line(&self, path: &PathBuf, source: &str, message: &str) {
        let _guard = self.lock.lock().ok();
        if let Ok(mut f) = OpenOptions::new().create(true).append(true).open(path) {
            let ts = Local::now().format("%Y-%m-%d--%H-%M-%S");
            let _ = writeln!(f, "[{ts}] [{source}] {message}");
        }
    }
}
