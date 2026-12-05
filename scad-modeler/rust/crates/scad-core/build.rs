//! Generates one `pub const` per `scad-modeler/formulas/<ID>.toml`, so adding a formula is only a new file.
use std::{env, fs, path::Path};

fn main() -> Result<(), String> {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../formulas");
    println!("cargo:rerun-if-changed={}", dir.display());
    let entries =
        fs::read_dir(&dir).map_err(|e| format!("formula registry {}: {e}", dir.display()))?;
    let mut ids: Vec<String> = entries
        .filter_map(|e| e.ok()?.file_name().into_string().ok())
        .filter_map(|n| n.strip_suffix(".toml").map(str::to_owned))
        .collect();
    ids.sort();
    let mut out = String::new();
    for id in &ids {
        let ok = !id.is_empty()
            && id
                .chars()
                .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '-');
        if !ok {
            return Err(format!(
                "formula file name {id:?} is not an ID like NUM-001"
            ));
        }
        out += &format!("pub const {}: &str = \"{id}\";\n", id.replace('-', "_"));
    }
    let names: Vec<String> = ids.iter().map(|i| i.replace('-', "_")).collect();
    out += &format!(
        "/// Every registered formula ID, sorted.\npub const ALL: &[&str] = &[{}];\n",
        names.join(", ")
    );
    let out_dir = env::var("OUT_DIR").map_err(|e| e.to_string())?;
    fs::write(Path::new(&out_dir).join("formula_ids.rs"), out).map_err(|e| e.to_string())
}
