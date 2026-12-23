//! A project on disk and what runs on it: the app's dirs, the project's
//! files, and the child processes that compile it. It knows nothing of
//! interactive papers, sessions or Tauri.

pub mod dirs;
pub mod guard;
pub mod proc;
#[cfg(any(test, feature = "test-support"))]
pub mod test_scratch;
#[cfg(any(test, feature = "test-support"))]
pub mod testing;

pub use dirs::Dirs;
