//! Compiles the vendored SyncTeX parser (see synctex/README.md) and links it
//! with a static zlib. The parser reads `<pdf>.synctex.gz`. On Windows, embeds
//! the application manifest.

use std::env;

fn main() -> std::io::Result<()> {
    let mut build = cc::Build::new();
    build
        .file("synctex/synctex_parser.c")
        .file("synctex/synctex_parser_utils.c")
        .include("synctex")
        // Tectonic's XeTeX writes SyncTeX with its own `synctex_sheet`; rename the
        // parser's so the two link into one binary.
        .define("synctex_sheet", "maleficium_synctex_sheet")
        .warnings(false);
    // libz-sys publishes its header directory to the crates that depend on it.
    if let Some(inc) = env::var_os("DEP_Z_INCLUDE") {
        build.include(inc);
    }
    build.compile("synctex");
    match env::var("CARGO_CFG_TARGET_OS").as_deref() {
        Ok("windows") => {
            // The parser's Windows path helpers live in shlwapi.
            println!("cargo:rustc-link-lib=shlwapi");
            // UTF-8 as the code page of the C libraries, so they open a file
            // whose name has an accent.
            let manifest = std::path::absolute("windows-manifest.xml")?;
            println!("cargo:rustc-link-arg-bins=/MANIFEST:EMBED");
            println!(
                "cargo:rustc-link-arg-bins=/MANIFESTINPUT:{}",
                manifest.display()
            );
        }
        _ => println!("cargo:rustc-link-lib=m"),
    }
    println!("cargo:rerun-if-changed=synctex");
    println!("cargo:rerun-if-changed=windows-manifest.xml");
    Ok(())
}
