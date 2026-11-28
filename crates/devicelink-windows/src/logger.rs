use std::fs::{File, OpenOptions};
use std::io::Write;
use std::path::Path;
use std::sync::OnceLock;

use crossbeam_channel::Sender;
use parking_lot::Mutex;

use crate::state::UiEvent;

struct FileLogger {
    file: Mutex<File>,
    tx: Sender<UiEvent>,
}

impl log::Log for FileLogger {
    fn enabled(&self, metadata: &log::Metadata) -> bool {
        metadata.level() <= log::Level::Info
    }

    fn log(&self, record: &log::Record) {
        if !self.enabled(record.metadata()) {
            return;
        }
        let line = format!(
            "{} [{}] {}: {}",
            now_hms(),
            record.level(),
            record.target(),
            record.args()
        );
        if let Some(mut file) = self.file.try_lock() {
            let _ = writeln!(file, "{}", line);
            let _ = file.flush();
        }
        let _ = self.tx.send(UiEvent::Log(line));
    }

    fn flush(&self) {
        if let Some(mut file) = self.file.try_lock() {
            let _ = file.flush();
        }
    }
}

fn now_hms() -> String {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    let secs = now % 86_400;
    format!("{:02}:{:02}:{:02}", secs / 3600, (secs % 3600) / 60, secs % 60)
}

static LOGGER: OnceLock<FileLogger> = OnceLock::new();

pub fn init(path: &Path, tx: Sender<UiEvent>) {
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let file = OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .unwrap_or_else(|_| File::create("agent.log").expect("log file"));
    let logger = FileLogger {
        file: Mutex::new(file),
        tx,
    };
    let _ = LOGGER.set(logger);
    if let Some(logger) = LOGGER.get() {
        let _ = log::set_logger(logger);
        log::set_max_level(log::LevelFilter::Info);
    }
}
