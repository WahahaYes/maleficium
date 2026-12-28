//! A project on disk and what runs on it: the app's dirs, the templates a
//! project is made from, its files and their structure, search and replace,
//! the child processes that compile it, and its pdf and zip exports. It knows
//! nothing of interactive papers, sessions or Tauri.

pub mod convert;
pub mod dirs;
#[cfg(feature = "endpoint")]
pub mod endpoint;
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
mod roots;
pub mod search;
pub mod structure;
pub mod synctex;
pub mod templates;
#[cfg(any(test, feature = "test-support"))]
pub mod test_scratch;
#[cfg(any(test, feature = "test-support"))]
pub mod testing;
pub mod tex;
pub mod unsaved;
pub mod watch;

pub use dirs::Dirs;
pub use fs::Project;
pub use roots::RootId;
pub use unsaved::Unsaved;

use std::sync::{Mutex, MutexGuard, PoisonError};

/// Epoch milliseconds now.
pub fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        // Saturates: u64 milliseconds last 584 million years.
        .map(|d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
        .unwrap_or(0)
}

/// Locks `mutex`. After a panic under the lock it holds what was left there.
pub fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}
