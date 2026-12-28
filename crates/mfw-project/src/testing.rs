//! Helpers for tests in this crate and its dependents.

use crate::engine::EngineCfg;
use std::path::PathBuf;

/// An engine config that runs [`fake_engine`] on [`tex_files`].
pub fn fake_engine_cfg() -> EngineCfg {
    EngineCfg {
        exe: Some(fake_engine()),
        tex: tex_files(),
        ..Default::default()
    }
}

/// A folder of TeX files that holds one, `article.cls`.
pub fn tex_files() -> PathBuf {
    let dir = crate::test_scratch::dir("tex-files");
    std::fs::create_dir_all(&dir).expect("the TeX folder");
    std::fs::write(dir.join("article.cls"), "").expect("a TeX file");
    dir
}

/// The `fake-engine` binary: `FAKE_ENGINE`, else the one cargo built into
/// the profile dir above this test binary (`target/<profile>/fake-engine`).
/// Panics with the command that builds it when neither exists.
pub fn fake_engine() -> PathBuf {
    let name = format!("fake-engine{}", std::env::consts::EXE_SUFFIX);
    let found = std::env::var_os("FAKE_ENGINE")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .filter(|p| p.is_file())
        .or_else(|| {
            let exe = std::env::current_exe().ok()?;
            exe.ancestors()
                .skip(1)
                .map(|d| d.join(&name))
                .find(|p| p.is_file())
        });
    found.unwrap_or_else(|| {
        panic!("no fake engine: run `cargo build -p mfw-project --bin fake-engine` first")
    })
}
