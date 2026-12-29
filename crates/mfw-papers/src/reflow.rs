//! The reflowed reader's Rust side: the main file converted to HTML and taken
//! through the reader pipeline, one module per step. [`article`] lists the
//! steps in order.

pub(crate) mod article;
pub(crate) mod convert;
pub(crate) mod figures;
pub(crate) mod join;
