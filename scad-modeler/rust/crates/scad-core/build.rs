//! Generates one `pub const` per `scad-modeler/formulas/<ID>.toml`, so adding a formula is only a new file.
use std::collections::HashSet;
use std::{env, fs, path::Path};

#[path = "src/component_registry.rs"]
mod component_registry;

fn rust_float(value: f64) -> String {
    let value = value.to_string();
    if value.contains('.') || value.contains('e') || value.contains('E') {
        value
    } else {
        format!("{value}.0")
    }
}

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
    fs::write(Path::new(&out_dir).join("formula_ids.rs"), out).map_err(|e| e.to_string())?;

    let components_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../components");
    println!("cargo:rerun-if-changed={}", components_dir.display());
    let entries = fs::read_dir(&components_dir)
        .map_err(|e| format!("component registry {}: {e}", components_dir.display()))?;
    let mut files = entries
        .filter_map(|entry| entry.ok().map(|entry| entry.path()))
        .filter(|path| path.extension().is_some_and(|ext| ext == "toml"))
        .collect::<Vec<_>>();
    files.sort();
    let mut bearings = Vec::new();
    let mut ids = HashSet::new();
    for path in files {
        println!("cargo:rerun-if-changed={}", path.display());
        for bearing in component_registry::parse_registry_file(&path)? {
            if !ids.insert(bearing.id.clone()) {
                return Err(format!(
                    "component registry {}: duplicate bearing id `{}`",
                    path.display(),
                    bearing.id
                ));
            }
            bearings.push(bearing);
        }
    }
    bearings.sort_by(|a, b| a.id.cmp(&b.id));
    let mut generated = String::from("pub static BEARINGS: &[Bearing] = &[\n");
    for bearing in bearings {
        generated.push_str(&format!(
            "Bearing {{ id: {:?}, d: {}, D: {}, B: {}, source: {:?}, source_url: {:?}, source_status: {:?}, accessed: {:?} }},\n",
            bearing.id, rust_float(bearing.d), rust_float(bearing.outer_diameter), rust_float(bearing.width), bearing.source,
            bearing.source_url, bearing.source_status, bearing.accessed
        ));
    }
    generated.push_str("];\n");
    fs::write(Path::new(&out_dir).join("components.rs"), generated).map_err(|e| e.to_string())
}
