//! Writes `src/lib/generated/`: the TypeScript types of what the window sends
//! and receives.

use std::path::Path;

fn main() -> std::io::Result<()> {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../src/lib/generated");
    let [structure, index] = mfw_structure::typescript();
    for (name, text) in [structure, index, ("api.ts", mfw_service::api::typescript())] {
        std::fs::write(dir.join(name), text)?;
    }
    Ok(())
}
