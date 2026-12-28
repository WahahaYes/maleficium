//! Interactive papers: the package a project loads, the widgets a compile
//! records, what there is to say about them, and the paper as a page, its
//! reader and assets (`embed-runtime/`) included. It works on an open
//! [`mfw_project::Project`] and knows nothing of sessions, jobs or Tauri.

pub mod bundle;
pub mod diagnostics;
pub mod package;
mod raster;
mod reader_style;
pub mod reflow;
mod theme;
pub mod widgets;
