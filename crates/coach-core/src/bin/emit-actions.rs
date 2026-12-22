//! Writes the action registry to `contracts/actions.schema.json` (checked in). The web's
//! Effect Schemas and agents' tool lists are tested against that file; a coach-core test fails
//! while it is stale.

use std::{fs, path::Path};

fn main() -> std::io::Result<()> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../contracts/actions.schema.json");
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::write(&path, coach_core::actions::export_pretty())?;
    println!("wrote {}", path.display());
    Ok(())
}
