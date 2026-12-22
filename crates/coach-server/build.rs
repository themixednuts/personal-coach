//! Adds a migration to `drizzle/` when `src/schema.rs` changes. An unchanged schema writes
//! nothing, so builds stay reproducible. Earlier migrations never change (`build_support/frozen.rs`).
//!
//! drizzle-rs won't guess whether a table or column was renamed or replaced: the build fails
//! and prints the hint to add here with `Config::renames`.

use drizzle_migrations::build::{Config, Output, run};

#[path = "build_support/frozen.rs"]
mod frozen;

fn main() {
    if let Err(error) = generate() {
        // Returned from `main`, an error would be printed without its hints.
        eprintln!("{error}");
        std::process::exit(1);
    }
}

fn generate() -> Result<(), Box<dyn std::error::Error>> {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=build_support/frozen.rs");
    let cfg = Config::from_toml("drizzle.config.toml")?;
    cfg.watch();

    frozen::check(cfg.out_dir())?;
    if let Output::Generated { tag, .. } = run(&cfg)? {
        println!("cargo:warning=generated migration {tag}");
    }
    frozen::record(cfg.out_dir())?;

    Ok(())
}
