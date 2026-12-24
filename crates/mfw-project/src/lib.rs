//! A project on disk and what runs on it: the app's dirs, the project's
//! files, and the child processes that compile it. It knows nothing of
//! interactive papers, sessions or Tauri.

pub mod convert;
pub mod dirs;
pub mod engine;
pub mod export;
pub mod fs;
pub mod guard;
pub mod history;
pub mod live;
pub mod mainfile;
pub mod outputs;
pub mod proc;
pub mod replace;
pub mod search;
pub mod structure;
pub mod synctex;
#[cfg(any(test, feature = "test-support"))]
pub mod test_scratch;
#[cfg(any(test, feature = "test-support"))]
pub mod testing;
pub mod watch;

pub use dirs::Dirs;
pub use fs::{Project, Roots};

/// Epoch milliseconds now.
pub fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        // Saturates: u64 milliseconds last 584 million years.
        .map(|d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
        .unwrap_or(0)
}
