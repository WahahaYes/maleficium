//! What the crate's tests share.

use std::path::PathBuf;

use serde_json::{Value, json};

use crate::Attached;
use crate::api::Response;

/// Has `by` run the operation `op`.
pub fn try_call(by: &Attached, op: &str, params: Value) -> Result<Response, String> {
    by.call(serde_json::from_value(json!({"op": op, "params": params})).unwrap())
}

/// Has `by` run the operation `op`, which works.
pub fn call(by: &Attached, op: &str, params: Value) -> Response {
    try_call(by, op, params).unwrap_or_else(|e| panic!("{op}: {e}"))
}

/// An empty scratch folder.
pub fn folder(name: &str) -> PathBuf {
    let dir = mfw_project::test_scratch::dir(name);
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}
