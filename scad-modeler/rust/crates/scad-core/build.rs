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
    let mut registry = component_registry::RegistryData::default();
    let mut ids = HashSet::new();
    let mut nut_keys = HashSet::new();
    let mut screw_keys = HashSet::new();
    for path in files {
        println!("cargo:rerun-if-changed={}", path.display());
        let parsed = component_registry::parse_registry_file(&path)?;
        for bearing in parsed.bearings {
            if !ids.insert(bearing.id.clone()) {
                return Err(format!(
                    "component registry {}: duplicate bearing id `{}`",
                    path.display(),
                    bearing.id
                ));
            }
            registry.bearings.push(bearing);
        }
        for nut in parsed.nuts {
            if !nut_keys.insert((nut.standard.clone(), nut.size.clone())) {
                return Err(format!(
                    "component registry {}: duplicate nut standard+size `{} {}`",
                    path.display(),
                    nut.standard,
                    nut.size
                ));
            }
            registry.nuts.push(nut);
        }
        for screw in parsed.socket_head_cap_screws {
            if !screw_keys.insert((screw.standard.clone(), screw.size.clone())) {
                return Err(format!(
                    "component registry {}: duplicate socket_head_cap_screw standard+size `{} {}`",
                    path.display(),
                    screw.standard,
                    screw.size
                ));
            }
            registry.socket_head_cap_screws.push(screw);
        }
    }
    registry.bearings.sort_by(|a, b| a.id.cmp(&b.id));
    registry
        .nuts
        .sort_by(|a, b| (&a.standard, &a.size).cmp(&(&b.standard, &b.size)));
    registry
        .socket_head_cap_screws
        .sort_by(|a, b| (&a.standard, &a.size).cmp(&(&b.standard, &b.size)));
    let mut generated = String::from("pub static BEARINGS: &[Bearing] = &[\n");
    for bearing in registry.bearings {
        generated.push_str(&format!(
            "Bearing {{ id: {:?}, d: {}, D: {}, B: {}, source: {:?}, source_url: {:?}, source_status: {:?}, accessed: {:?} }},\n",
            bearing.id, rust_float(bearing.d), rust_float(bearing.outer_diameter), rust_float(bearing.width), bearing.source,
            bearing.source_url, bearing.source_status, bearing.accessed
        ));
    }
    generated.push_str("];\n");
    generated.push_str("pub static NUTS: &[Nut] = &[\n");
    for nut in registry.nuts {
        generated.push_str(&format!("Nut {{ standard: {:?}, size: {:?}, d: {}, s: {}, e_min: {}, m_max: {}, source: {:?}, source_url: {:?}, source_status: {:?}, accessed: {:?} }},\n", nut.standard, nut.size, rust_float(nut.d), rust_float(nut.s), rust_float(nut.e_min), rust_float(nut.m_max), nut.source, nut.source_url, nut.source_status, nut.accessed));
    }
    generated.push_str("];\n");
    generated.push_str("pub static SOCKET_HEAD_CAP_SCREWS: &[SocketHeadCapScrew] = &[\n");
    for screw in registry.socket_head_cap_screws {
        generated.push_str(&format!("SocketHeadCapScrew {{ standard: {:?}, size: {:?}, d: {}, dk: {}, k_max: {}, s: {}, t_min: {}, source: {:?}, source_url: {:?}, source_status: {:?}, accessed: {:?} }},\n", screw.standard, screw.size, rust_float(screw.d), rust_float(screw.dk), rust_float(screw.k_max), rust_float(screw.s), rust_float(screw.t_min), screw.source, screw.source_url, screw.source_status, screw.accessed));
    }
    generated.push_str("];\n");
    fs::write(Path::new(&out_dir).join("components.rs"), generated).map_err(|e| e.to_string())
}
