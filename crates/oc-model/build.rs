//! Turns `brand.toml` into constants.

use std::{env, error::Error, fmt::Write, fs, path::Path};

const KEYS: [&str; 8] = [
    "name",
    "bundle_id",
    "launcher_id_prefix",
    "support_folder",
    "files_folder",
    "launchers_folder",
    "version",
    "minimum_macos",
];

fn main() -> Result<(), Box<dyn Error>> {
    let file = Path::new(&env::var("CARGO_MANIFEST_DIR")?).join("../../brand.toml");
    println!("cargo::rerun-if-changed={}", file.display());
    let brand: toml::Table = fs::read_to_string(&file)?.parse()?;
    let mut code = String::new();
    for key in KEYS {
        let value = brand
            .get(key)
            .and_then(toml::Value::as_str)
            .ok_or_else(|| format!("brand.toml: no `{key}`"))?;
        writeln!(code, "pub const {}: &str = {value:?};", key.to_uppercase())?;
    }
    fs::write(Path::new(&env::var("OUT_DIR")?).join("brand.rs"), code)?;
    Ok(())
}
