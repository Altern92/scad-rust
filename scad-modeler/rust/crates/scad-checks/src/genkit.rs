//! Native GenKit standalone part emitter.

use scad_core::{ExitMap, Outcome, Verdict};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
};

pub const EXIT_MAP: ExitMap = ExitMap {
    pass: 0,
    fail: 3,
    degraded: Some(2),
    usage: 4,
    extra: &[],
};

const SCHEMA: &str = include_str!("../../../../gen/schema.json");
const KIT: &[(&str, &str)] = &[
    ("lib.scad", include_str!("../../../../kit/lib.scad")),
    ("boss.scad", include_str!("../../../../kit/boss.scad")),
    ("box.scad", include_str!("../../../../kit/box.scad")),
    (
        "bracket_l.scad",
        include_str!("../../../../kit/bracket_l.scad"),
    ),
    (
        "hole_pattern.scad",
        include_str!("../../../../kit/hole_pattern.scad"),
    ),
    ("lid.scad", include_str!("../../../../kit/lid.scad")),
    ("plate.scad", include_str!("../../../../kit/plate.scad")),
    (
        "plate_with_holes.scad",
        include_str!("../../../../kit/plate_with_holes.scad"),
    ),
    (
        "snap_hook.scad",
        include_str!("../../../../kit/snap_hook.scad"),
    ),
];
const BBOX_TOL: f64 = 0.01;

#[derive(Clone, Copy)]
struct Spec {
    order: &'static [&'static str],
    defaults: &'static [(&'static str, ValueDefault)],
}
#[derive(Clone, Copy)]
enum ValueDefault {
    Number(f64),
    Text(&'static str),
}
fn spec(kind: &str) -> Option<Spec> {
    let (order, defaults) = match kind {
        "plate" => (
            &["w", "d", "t", "corner_r", "chamfer"][..],
            &[
                ("corner_r", ValueDefault::Number(0.0)),
                ("chamfer", ValueDefault::Number(0.0)),
            ][..],
        ),
        "plate_with_holes" => (
            &["w", "d", "t", "hole", "inset", "corner_r", "pattern"][..],
            &[
                ("corner_r", ValueDefault::Number(0.0)),
                ("pattern", ValueDefault::Text("corners")),
            ][..],
        ),
        "bracket_l" => (&["w", "d", "h", "t", "hole"][..], &[][..]),
        "box" => (
            &["w", "d", "h", "wall", "floor", "corner_r", "hole", "inset"][..],
            &[
                ("wall", ValueDefault::Number(2.4)),
                ("floor", ValueDefault::Number(2.4)),
                ("corner_r", ValueDefault::Number(0.0)),
                ("hole", ValueDefault::Text("")),
                ("inset", ValueDefault::Number(0.0)),
            ][..],
        ),
        "box_with_lid" => (
            &[
                "w",
                "d",
                "h",
                "wall",
                "floor",
                "corner_r",
                "lid_t",
                "lip",
                "clearance",
                "hole",
                "inset",
            ][..],
            &[
                ("wall", ValueDefault::Number(2.4)),
                ("floor", ValueDefault::Number(2.4)),
                ("corner_r", ValueDefault::Number(0.0)),
                ("lid_t", ValueDefault::Number(3.0)),
                ("lip", ValueDefault::Number(1.8)),
                ("clearance", ValueDefault::Number(0.2)),
                ("hole", ValueDefault::Text("")),
                ("inset", ValueDefault::Number(0.0)),
            ][..],
        ),
        "lid" => (
            &[
                "w",
                "d",
                "t",
                "lip",
                "clearance",
                "wall",
                "corner_r",
                "hole",
                "inset",
            ][..],
            &[
                ("t", ValueDefault::Number(3.0)),
                ("lip", ValueDefault::Number(1.8)),
                ("clearance", ValueDefault::Number(0.2)),
                ("wall", ValueDefault::Number(2.4)),
                ("corner_r", ValueDefault::Number(0.0)),
                ("hole", ValueDefault::Text("")),
                ("inset", ValueDefault::Number(0.0)),
            ][..],
        ),
        "boss" => (&["d_out", "d_bore", "h"][..], &[][..]),
        "hole_pattern" => (&["nx", "ny", "dx", "dy", "hole", "t"][..], &[][..]),
        "snap_hook" => (
            &["beam_l", "beam_w", "beam_t", "hook_h", "undercut"][..],
            &[][..],
        ),
        _ => return None,
    };
    Some(Spec { order, defaults })
}

fn err(message: impl Into<String>) -> Outcome {
    let message = message.into();
    Outcome::new(Verdict::Usage(message.clone()), vec![]).with_stderr(vec![message])
}
fn ok(message: String) -> Outcome {
    Outcome::new(Verdict::Pass, vec![message])
}
fn num(p: &Value, k: &str) -> f64 {
    p.get(k)
        .and_then(|v| scad_core::num::finite(v, k).ok())
        .unwrap_or(0.0)
}
// Compare to truncation to choose the integer formatting branch after rounding.
#[allow(clippy::float_cmp)]
fn fmt(n: f64) -> String {
    let rounded = (n * 10_000.0).round() / 10_000.0;
    if rounded == rounded.trunc() {
        format!("{rounded:.0}")
    } else {
        format!("{rounded:.4}")
            .trim_end_matches('0')
            .trim_end_matches('.')
            .to_owned()
    }
}
fn param(v: &Value) -> String {
    if let Some(s) = v.as_str() {
        format!("\"{s}\"")
    } else if let Some(n) = scad_core::num::produced(v) {
        fmt(n)
    } else {
        v.to_string()
    }
}
fn defaults(kind: &str, input: &Value) -> Result<Value, String> {
    let spec = spec(kind).ok_or_else(|| format!("unsupported standalone kind '{kind}'"))?;
    let src = input
        .get("params")
        .and_then(Value::as_object)
        .ok_or("params must be an object")?;
    let mut out = serde_json::Map::new();
    for key in spec.order {
        if let Some(v) = src.get(*key) {
            out.insert((*key).into(), v.clone());
            continue;
        }
        if let Some((_, d)) = spec.defaults.iter().find(|(k, _)| k == key) {
            let v = match d {
                ValueDefault::Number(n) => json!(n),
                ValueDefault::Text(s) => json!(s),
            };
            out.insert((*key).into(), v);
        }
    }
    Ok(Value::Object(out))
}

fn hole_table(kit: Option<&Path>) -> Result<BTreeMap<String, f64>, String> {
    let embedded;
    let text = if let Some(kit) = kit {
        embedded = fs::read_to_string(kit.join("lib.scad"))
            .map_err(|e| format!("cannot read kit/lib.scad: {e}"))?;
        embedded.as_str()
    } else {
        KIT.iter()
            .find(|(name, _)| *name == "lib.scad")
            .map(|(_, text)| *text)
            .unwrap_or("")
    };
    let re =
        regex::Regex::new(r#"hole\s*==\s*"(M\d)"\s*\?\s*([0-9.]+)"#).map_err(|e| e.to_string())?;
    Ok(re
        .captures_iter(text)
        .filter_map(|c| {
            Some((
                c.get(1)?.as_str().to_owned(),
                c.get(2)?.as_str().parse().ok()?,
            ))
        })
        .collect())
}
fn hole_d(v: &Value, holes: &BTreeMap<String, f64>) -> Result<f64, String> {
    if v.is_number() {
        return scad_core::num::finite(v, "hole");
    }
    let s = v.as_str().ok_or("invalid hole designation")?;
    holes
        .get(s)
        .copied()
        .ok_or_else(|| format!("hole designation {s:?} not found in kit/lib.scad"))
}
// Numeric values are bounded by the validated geometry and sampling limits in this routine.
#[allow(clippy::cast_possible_truncation)]
fn generate(doc: &Value, label: &str, kit: Option<&Path>, include: &str) -> Result<String, String> {
    let kind = doc["kind"].as_str().ok_or("kind must be a string")?;
    let s =
        spec(kind).ok_or_else(|| format!("standalone emitter does not support kind '{kind}'"))?;
    let p = defaults(kind, doc)?;
    let holes = hole_table(kit)?;
    let w = num(&p, "w");
    let d = num(&p, "d");
    let t = num(&p, "t");
    let h = num(&p, "h");
    let bbox = match kind {
        "plate" | "plate_with_holes" => [w, d, t],
        "bracket_l" | "box" => [w, d, h],
        "lid" => [w, d, t + num(&p, "lip")],
        "boss" => [num(&p, "d_out"), num(&p, "d_out"), h],
        "hole_pattern" => [
            num(&p, "nx") * num(&p, "dx"),
            num(&p, "ny") * num(&p, "dy"),
            t,
        ],
        "snap_hook" => [num(&p, "beam_w"), num(&p, "beam_t"), num(&p, "beam_l")],
        _ => unreachable!(),
    };
    let through = match kind {
        "plate_with_holes" => {
            if p["pattern"] == "corners6" {
                6
            } else {
                4
            }
        }
        "bracket_l" => 2,
        "box" | "lid" => {
            if p["hole"] != "" {
                4
            } else {
                0
            }
        }
        "boss" => 1,
        "hole_pattern" => (num(&p, "nx") * num(&p, "ny")) as usize,
        _ => 0,
    };
    let mut decls = vec![
        format!(
            "// EXPECTED_BBOX: [{}, {}, {}]",
            fmt(bbox[0]),
            fmt(bbox[1]),
            fmt(bbox[2])
        ),
        format!("// EXPECTED_BBOX_TOL: {}", fmt(BBOX_TOL)),
        format!("// EXPECTED_THROUGH_HOLES: {through}"),
    ];
    let mut add_hole = |x: f64, y: f64, z: f64, axis: &str, diam: f64| {
        decls.push(format!(
            "// EXPECTED_HOLE: [{}, {}, {}, \"{}\", {}]",
            fmt(x),
            fmt(y),
            fmt(z),
            axis,
            fmt(diam)
        ))
    };
    if kind == "boss" {
        add_hole(0.0, 0.0, 0.0, "Z", num(&p, "d_bore"));
    }
    if kind == "bracket_l" {
        let hd = hole_d(&p["hole"], &holes)?;
        let inset = hd / 2.0 + 2.0;
        add_hole(0.0, -d / 2.0 + inset, t / 2.0, "Z", hd);
        add_hole(0.0, d / 2.0 - t / 2.0, h - inset, "Y", hd);
    }
    if kind == "plate_with_holes" || (kind == "box" || kind == "lid") && p["hole"] != "" {
        let hd = hole_d(&p["hole"], &holes)?;
        let inset = num(&p, "inset");
        let z = if kind == "plate_with_holes" {
            t / 2.0
        } else if kind == "box" {
            h / 2.0
        } else {
            num(&p, "lip") + t / 2.0
        };
        let mut pts = vec![
            (w / 2.0 - inset, d / 2.0 - inset),
            (-w / 2.0 + inset, d / 2.0 - inset),
            (-w / 2.0 + inset, -d / 2.0 + inset),
            (w / 2.0 - inset, -d / 2.0 + inset),
        ];
        if kind == "plate_with_holes" && p["pattern"] == "corners6" {
            if w >= d {
                pts.extend([(0.0, d / 2.0 - inset), (0.0, -d / 2.0 + inset)])
            } else {
                pts.extend([(w / 2.0 - inset, 0.0), (-w / 2.0 + inset, 0.0)])
            }
        }
        for (x, y) in pts {
            add_hole(x, y, z, "Z", hd)
        }
    }
    if kind == "hole_pattern" {
        let hd = hole_d(&p["hole"], &holes)?;
        let nx = num(&p, "nx") as usize;
        let ny = num(&p, "ny") as usize;
        let dx = num(&p, "dx");
        let dy = num(&p, "dy");
        let ww = nx as f64 * dx;
        let dd = ny as f64 * dy;
        for i in 0..nx {
            for j in 0..ny {
                add_hole(
                    -ww / 2.0 + dx / 2.0 + i as f64 * dx,
                    -dd / 2.0 + dy / 2.0 + j as f64 * dy,
                    t / 2.0,
                    "Z",
                    hd,
                )
            }
        }
    }
    let call = s
        .order
        .iter()
        .filter_map(|k| p.get(*k).map(|v| (*k, v)))
        .filter(|(k, _)| {
            !(kind == "box"
                && matches!(*k, "hole" | "inset")
                && p["hole"] == ""
                && num(&p, "inset") == 0.0)
        })
        .map(|(k, v)| format!("{k} = {}", param(v)))
        .collect::<Vec<_>>()
        .join(", ");
    Ok(format!(
        "// GENERATED: gen/emit_part.py from {label}\n// kind: {kind}\ninclude <{include}/lib.scad>\ninclude <{include}/{kind}.scad>\n\n{}\n\n$fn = 64;\nkit_{kind}({call});\n",
        decls.join("\n"),
        label = clean_label(label),
    ))
}

/// The label goes into a `//` comment line of generated files: a control character (a newline in a
/// requirements file name) must not start a new line there.
fn clean_label(label: &str) -> String {
    label
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect()
}

/// The first symlink (dangling or not) on `project/relative`, checked part by part with
/// `symlink_metadata`. Only the parts below `project` are looked at: the project directory may
/// itself sit below a symlink (`/var` on macOS).
fn symlink_on_path(project: &Path, relative: &Path) -> Option<PathBuf> {
    let mut path = project.to_path_buf();
    for part in relative.components() {
        path.push(part);
        match fs::symlink_metadata(&path) {
            Ok(meta) if meta.file_type().is_symlink() => return Some(path),
            Ok(_) => {}
            Err(_) => return None,
        }
    }
    None
}

fn symlink_in_tree(dir: &Path) -> Option<PathBuf> {
    for entry in fs::read_dir(dir).ok()?.flatten() {
        let path = entry.path();
        let meta = fs::symlink_metadata(&path).ok()?;
        if meta.file_type().is_symlink() {
            return Some(path);
        }
        if meta.is_dir()
            && let Some(found) = symlink_in_tree(&path)
        {
            return Some(found);
        }
    }
    None
}

/// The first symlink among the destinations of `emit-part`: `_genkit` and everything below it,
/// the files in `files` (relative to `project`) and the output file `output`.
pub fn symlink_among_destinations(
    project: &Path,
    files: &[&str],
    output: Option<&Path>,
) -> Option<PathBuf> {
    if let Some(found) = symlink_on_path(project, Path::new("_genkit")) {
        return Some(found);
    }
    if let Some(found) = symlink_in_tree(&project.join("_genkit")) {
        return Some(found);
    }
    for file in files {
        if let Some(found) = symlink_on_path(project, Path::new(file)) {
            return Some(found);
        }
    }
    let output = output?;
    match output.strip_prefix(project) {
        Ok(relative) => symlink_on_path(project, relative),
        Err(_) => fs::symlink_metadata(output)
            .is_ok_and(|m| m.file_type().is_symlink())
            .then(|| output.to_path_buf()),
    }
}

/// The files a `box_with_lid` emit writes below the project directory.
pub const COMPOSITE_FILES: [&str; 5] = [
    "parts/box.scad",
    "parts/lid.scad",
    "assembly.scad",
    "joints.json",
    "behavior.json",
];

fn bundle(kit: Option<&Path>, out_dir: &Path) -> Result<String, String> {
    let mut contents: Vec<(PathBuf, Vec<u8>)> = if let Some(kit) = kit {
        fn collect(
            root: &Path,
            dir: &Path,
            files: &mut Vec<(PathBuf, Vec<u8>)>,
        ) -> Result<(), String> {
            for entry in
                fs::read_dir(dir).map_err(|e| format!("cannot read kit {}: {e}", dir.display()))?
            {
                let path = entry.map_err(|e| e.to_string())?.path();
                let metadata = fs::symlink_metadata(&path).map_err(|e| e.to_string())?;
                if metadata.file_type().is_symlink() {
                    return Err(format!(
                        "kit contains a symlink, refusing to bundle: {}",
                        path.display()
                    ));
                }
                if metadata.is_dir() {
                    collect(root, &path, files)?;
                } else if metadata.is_file() && path.extension().is_some_and(|x| x == "scad") {
                    let relative = path
                        .strip_prefix(root)
                        .map_err(|e| e.to_string())?
                        .to_path_buf();
                    files.push((relative, fs::read(path).map_err(|e| e.to_string())?));
                }
            }
            Ok(())
        }
        let mut files = Vec::new();
        collect(kit, kit, &mut files)?;
        files.sort_by(|a, b| a.0.cmp(&b.0));
        files
    } else {
        KIT.iter()
            .map(|(name, text)| (PathBuf::from(name), text.as_bytes().to_vec()))
            .collect()
    };
    contents.sort_by(|a, b| a.0.cmp(&b.0));
    if contents.is_empty() {
        return Err("no SCAD source files in kit".into());
    }
    let mut hasher = Sha256::new();
    for (name, data) in &contents {
        hasher.update(name.to_string_lossy().replace('\\', "/").as_bytes());
        hasher.update([0]);
        hasher.update(Sha256::digest(data));
    }
    let digest = format!("{:x}", hasher.finalize());
    let target = out_dir.join("_genkit").join(&digest[..16]);
    for (name, data) in &contents {
        let dest = target.join(name);
        if dest.exists()
            && fs::read(&dest).map_err(|e| e.to_string())?.as_slice() != data.as_slice()
        {
            return Err(format!(
                "generated kit snapshot was changed: {}",
                dest.display()
            ));
        }
    }
    for (name, data) in contents {
        let dest = target.join(name);
        if !dest.exists() {
            let parent = dest.parent().ok_or("invalid kit snapshot path")?;
            fs::create_dir_all(parent).map_err(|e| e.to_string())?;
            fs::write(dest, data).map_err(|e| e.to_string())?;
        }
    }
    let rel = PathBuf::from("_genkit").join(&digest[..16]);
    Ok(rel.to_string_lossy().replace('\\', "/"))
}

fn composite_files(
    doc: &Value,
    label: &str,
    kit: Option<&Path>,
    include: &str,
) -> Result<Vec<(PathBuf, Vec<u8>)>, String> {
    let p = defaults("box_with_lid", doc)?;
    let number = |name| {
        p.get(name)
            .and_then(|v| scad_core::num::finite(v, name).ok())
            .unwrap_or(0.0)
    };
    let text = |name| p.get(name).and_then(Value::as_str).unwrap_or("");
    let box_p = json!({
        "w": p["w"], "d": p["d"], "h": p["h"], "wall": p["wall"], "floor": p["floor"],
        "corner_r": p["corner_r"], "hole": p["hole"], "inset": p["inset"]
    });
    let lid_p = json!({
        "w": p["w"], "d": p["d"], "t": p["lid_t"], "lip": p["lip"],
        "clearance": p["clearance"], "wall": p["wall"], "corner_r": p["corner_r"],
        "hole": p["hole"], "inset": p["inset"]
    });
    let part_doc = |kind, params| json!({"kind":kind,"params":params});
    let mut box_scad = generate(
        &part_doc("box", box_p.clone()),
        label,
        kit,
        &format!("../{include}"),
    )?;
    let mut lid_scad = generate(
        &part_doc("lid", lid_p.clone()),
        label,
        kit,
        &format!("../{include}"),
    )?;
    box_scad
        .push_str("\n// NO_RETENTION: base part, stands on the table; the lid closes onto it\n");
    if text("hole").is_empty() {
        lid_scad.push_str(
            "\n// NO_RETENTION: rests on the box rim, lip keeps it from sliding (no screws)\n",
        );
    } else {
        lid_scad.push_str(&format!(
            "\n// NO_RETENTION: held by 4 {} screws into the box corner posts\n",
            text("hole")
        ));
    }
    let box_call = spec("box")
        .ok_or_else(|| "missing box generator spec".to_owned())?
        .order
        .iter()
        .filter_map(|k| box_p.get(*k).map(|v| (*k, v)))
        .filter(|(k, _)| {
            !(matches!(*k, "hole" | "inset") && text("hole").is_empty() && number("inset") == 0.0)
        })
        .map(|(k, v)| format!("{k} = {}", param(v)))
        .collect::<Vec<_>>()
        .join(", ");
    let lid_call = spec("lid")
        .ok_or_else(|| "missing lid generator spec".to_owned())?
        .order
        .iter()
        .filter_map(|k| lid_p.get(*k).map(|v| (*k, v)))
        .map(|(k, v)| format!("{k} = {}", param(v)))
        .collect::<Vec<_>>()
        .join(", ");
    let label = clean_label(label);
    let assembly = format!(
        "// GENERATED: gen/emit_part.py from {label}\n// kind: box_with_lid (2-part assembly)\ninclude <{include}/lib.scad>\ninclude <{include}/box.scad>\ninclude <{include}/lid.scad>\n\n$fn = 64;\nBOX_H = {};\nLIP = {};\n\nmodule part_box() {{\n    kit_box({box_call});\n}}\nmodule part_lid() {{\n    translate([0, 0, BOX_H - LIP])\n        kit_lid({lid_call});\n}}\nmodule full_assembly() {{ part_box(); part_lid(); }}\n\nMODE = is_undef(MODE) ? \"assembly\" : MODE;\nPART = is_undef(PART) ? \"\" : PART;\n\nif (MODE == \"assembly\") full_assembly();\nelse if (MODE == \"part\") {{\n    if (PART == \"box\") part_box();\n    else if (PART == \"lid\") part_lid();\n    else assert(false, str(\"ERROR: unknown part '\", PART, \"'\"));\n}} else assert(false, str(\"ERROR: unknown MODE '\", MODE, \"'\"));\n",
        fmt(number("h")),
        fmt(number("lip"))
    );
    let joints = json!({"contacts":[{"pair":["box","lid"],"joint_type":"touching","expected_interference_mm":[0.0,0.0],"derivation":format!("lid plate rests on the box rim (and the corner posts) at z = {} mm; the lip enters the cavity with {} mm clearance", fmt(number("h")), fmt(number("clearance")))}]});
    let behavior = json!({"bodies":{"box":{"render":[{"MODE":"part","PART":"box"}]},"lid":{"render":[{"MODE":"part","PART":"lid"}]}},"joints":[{"a":"box","b":"lid","max_gap":0.05,"why":"lid plate rests on the box rim (joints.json contact, interference [0, 0])"}],"ground":{"z":0,"bodies":["box"],"tol":0.05}});
    Ok(vec![
        (PathBuf::from("parts/box.scad"), box_scad.into_bytes()),
        (PathBuf::from("parts/lid.scad"), lid_scad.into_bytes()),
        (PathBuf::from("assembly.scad"), assembly.into_bytes()),
        (
            PathBuf::from("joints.json"),
            [
                serde_json::to_vec_pretty(&joints).map_err(|e| e.to_string())?,
                vec![b'\n'],
            ]
            .concat(),
        ),
        (
            PathBuf::from("behavior.json"),
            [
                serde_json::to_vec_pretty(&behavior).map_err(|e| e.to_string())?,
                vec![b'\n'],
            ]
            .concat(),
        ),
    ])
}

pub fn run(requirements: &Path, output: Option<&Path>, kit_root: Option<&Path>) -> Outcome {
    let raw = match fs::read_to_string(requirements) {
        Ok(v) => v,
        Err(e) => return err(format!("cannot read {}: {e}", requirements.display())),
    };
    let doc: Value = match serde_json::from_str(raw.strip_prefix('\u{feff}').unwrap_or(&raw)) {
        Ok(v) => v,
        Err(e)
            if e.to_string().contains("number out of range")
                || raw.contains("NaN")
                || raw.contains("Infinity") =>
        {
            return err(format!(
                "expected a finite number in requirements JSON: {e}"
            ));
        }
        Err(e) => return err(format!("invalid JSON: {e}")),
    };
    if !doc.is_object() {
        return err("expected a JSON object");
    }
    if !doc.get("kind").is_some_and(Value::is_string) {
        return err("kind must be a string");
    }
    fn check_finite(value: &Value, path: &str) -> Result<(), String> {
        match value {
            Value::Number(_) => scad_core::num::finite(value, path).map(drop).map_err(|_| {
                format!(
                    "expected a finite number at {}",
                    if path.is_empty() { "<root>" } else { path }
                )
            }),
            Value::Array(values) => values
                .iter()
                .enumerate()
                .try_for_each(|(i, v)| check_finite(v, &format!("{path}/{i}"))),
            Value::Object(values) => values
                .iter()
                .try_for_each(|(k, v)| check_finite(v, &format!("{path}/{k}"))),
            _ => Ok(()),
        }
    }
    if let Err(message) = check_finite(&doc, "") {
        return err(message);
    }
    let schema: Value = match serde_json::from_str(SCHEMA) {
        Ok(v) => v,
        Err(e) => return err(format!("embedded GenKit schema invalid: {e}")),
    };
    let validator = match jsonschema::validator_for(&schema) {
        Ok(v) => v,
        Err(e) => return err(format!("cannot compile GenKit schema: {e}")),
    };
    let mut issues = validator
        .iter_errors(&doc)
        .map(|e| {
            let path = e.instance_path().to_string();
            format!(
                "{}: {}",
                if path.is_empty() {
                    "<root>".into()
                } else {
                    path
                },
                e
            )
        })
        .collect::<Vec<_>>();
    if let Some(kind) = doc.get("kind").and_then(Value::as_str)
        && !matches!(
            kind,
            "plate"
                | "plate_with_holes"
                | "bracket_l"
                | "box"
                | "box_with_lid"
                | "lid"
                | "boss"
                | "hole_pattern"
                | "snap_hook"
        )
    {
        issues.push(format!("unsupported standalone kind '{kind}'"));
    }
    if !issues.is_empty() {
        return err(format!(
            "invalid GenKit requirements:\n  {}",
            issues.join("\n  ")
        ));
    }
    let is_composite = doc["kind"] == "box_with_lid";
    if is_composite {
        let p = match defaults("box_with_lid", &doc) {
            Ok(p) => p,
            Err(e) => return err(e),
        };
        let cavity_depth = num(&p, "h") - num(&p, "floor");
        if num(&p, "lip") > cavity_depth {
            return err(format!(
                "lid lip {} mm exceeds usable cavity depth {} mm (box height minus floor thickness)",
                fmt(num(&p, "lip")),
                fmt(cavity_depth)
            ));
        }
        if output.is_none() {
            return match composite_files(
                &doc,
                &requirements.display().to_string(),
                kit_root,
                "_genkit/placeholder",
            ) {
                Ok(_) => ok(format!("OK {} (check passed)", requirements.display())),
                Err(e) => err(e),
            };
        }
        let out = output.unwrap_or(requirements);
        let abs_out = if out.is_absolute() {
            out.to_path_buf()
        } else {
            std::env::current_dir().unwrap_or_default().join(out)
        };
        let output_is_scad = abs_out.extension().is_some_and(|ext| ext == "scad");
        let project = if output_is_scad {
            abs_out.parent().unwrap_or(Path::new(".")).to_path_buf()
        } else {
            abs_out.clone()
        };
        let input_abs = if requirements.is_absolute() {
            requirements.to_path_buf()
        } else {
            std::env::current_dir()
                .unwrap_or_default()
                .join(requirements)
        };
        let assembly_target = project.join("assembly.scad");
        for relative in [
            Path::new("parts/box.scad"),
            Path::new("parts/lid.scad"),
            Path::new("assembly.scad"),
            Path::new("joints.json"),
            Path::new("behavior.json"),
        ] {
            let dest = project.join(relative);
            if dest == input_abs {
                return err(format!(
                    "generated filename would overwrite requirements input: {}",
                    dest.display()
                ));
            }
        }
        if output_is_scad
            && abs_out != assembly_target
            && (abs_out == input_abs
                || abs_out == project.join("parts/box.scad")
                || abs_out == project.join("parts/lid.scad"))
        {
            return err(format!(
                "output filename conflicts with a generated input/part file: {}",
                abs_out.display()
            ));
        }
        // Before anything is read or written through a link: any symlink, dangling or not, is
        // refused and nothing is written.
        if let Some(link) = symlink_among_destinations(
            &project,
            &COMPOSITE_FILES,
            output_is_scad.then_some(abs_out.as_path()),
        ) {
            return err(format!(
                "refusing to write through a symlink: {}",
                link.display()
            ));
        }
        let include = match bundle(kit_root, &project) {
            Ok(v) => v,
            Err(e) => return err(e),
        };
        let files = match composite_files(
            &doc,
            &requirements.display().to_string(),
            kit_root,
            &include,
        ) {
            Ok(files) => files,
            Err(e) => return err(e),
        };
        for (relative, bytes) in &files {
            let dest = project.join(relative);
            if dest.exists()
                && fs::symlink_metadata(&dest).is_ok_and(|m| m.file_type().is_symlink())
            {
                return err(format!(
                    "refusing to overwrite generated-file symlink: {}",
                    dest.display()
                ));
            }
            if let Some(parent) = dest.parent()
                && let Err(e) = fs::create_dir_all(parent)
            {
                return err(format!("cannot create {}: {e}", parent.display()));
            }
            if let Err(e) = fs::write(&dest, bytes) {
                return err(format!("cannot write {}: {e}", dest.display()));
            }
        }
        if output_is_scad && abs_out != assembly_target {
            let assembly = match files
                .iter()
                .find(|(path, _)| path == Path::new("assembly.scad"))
            {
                Some((_, bytes)) => bytes,
                None => return err("internal error: generated assembly.scad missing"),
            };
            if let Err(e) = fs::write(&abs_out, assembly) {
                return err(format!("cannot write {}: {e}", abs_out.display()));
            }
        }
        return ok(format!(
            "OK {} (kind=box_with_lid, parts=box+lid)",
            out.display()
        ));
    }
    let kit = kit_root;
    if output.is_none() {
        return match generate(&doc, &requirements.display().to_string(), kit, "kit") {
            Ok(_) => ok(format!("OK {} (check passed)", requirements.display())),
            Err(e) => err(e),
        };
    }
    let out = output.unwrap_or(requirements);
    let abs_out = if out.is_absolute() {
        out.to_path_buf()
    } else {
        std::env::current_dir().unwrap_or_default().join(out)
    };
    let parent = abs_out.parent().unwrap_or(Path::new("."));
    if let Some(link) = symlink_among_destinations(parent, &[], Some(&abs_out)) {
        return err(format!(
            "refusing to write through a symlink: {}",
            link.display()
        ));
    }
    let include = match bundle(kit, parent) {
        Ok(v) => v,
        Err(e) => return err(e),
    };
    match generate(&doc, &requirements.display().to_string(), kit, &include).and_then(|text| {
        fs::write(&abs_out, text).map_err(|e| format!("cannot write {}: {e}", abs_out.display()))
    }) {
        Ok(()) => ok(format!(
            "OK {} (kind={})",
            out.display(),
            doc["kind"].as_str().unwrap_or("?")
        )),
        Err(e) => err(e),
    }
}

#[cfg(test)]
mod tests {
    use super::{COMPOSITE_FILES, clean_label, symlink_among_destinations};
    use std::fs;
    use std::path::PathBuf;

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "scad-genkit-{name}-{}-{}",
            std::process::id(),
            scad_core::unique_suffix()
        ));
        assert!(fs::create_dir_all(&dir).is_ok());
        dir
    }

    #[test]
    fn labels_lose_control_characters_and_keep_the_rest() {
        assert_eq!(clean_label("a\nb\r\tc"), "a b  c");
        assert_eq!(clean_label("req/plate 1.json"), "req/plate 1.json");
    }

    #[test]
    fn a_project_without_symlinks_has_none_among_its_destinations() {
        let project = temp("plain");
        assert!(fs::create_dir_all(project.join("parts")).is_ok());
        assert!(fs::create_dir_all(project.join("_genkit/abc")).is_ok());
        assert!(fs::write(project.join("parts/box.scad"), "").is_ok());
        let output = project.join("assembly.scad");
        assert_eq!(
            symlink_among_destinations(&project, &COMPOSITE_FILES, Some(&output)),
            None
        );
        let _ = fs::remove_dir_all(&project);
    }

    #[cfg(unix)]
    #[test]
    fn symlinks_among_destinations_are_found_dangling_or_not() {
        use std::os::unix::fs::symlink;
        let base = temp("links");
        let project = base.join("project");
        let outside = base.join("outside");
        assert!(fs::create_dir_all(&project).is_ok());
        assert!(fs::create_dir_all(&outside).is_ok());
        let output = project.join("assembly.scad");
        // A dangling link as a file, a link as a parent, a link nested below _genkit.
        assert!(symlink(outside.join("nothing"), project.join("joints.json")).is_ok());
        assert_eq!(
            symlink_among_destinations(&project, &COMPOSITE_FILES, None),
            Some(project.join("joints.json"))
        );
        assert!(fs::remove_file(project.join("joints.json")).is_ok());
        assert!(symlink(&outside, project.join("parts")).is_ok());
        assert_eq!(
            symlink_among_destinations(&project, &COMPOSITE_FILES, None),
            Some(project.join("parts"))
        );
        assert!(fs::remove_file(project.join("parts")).is_ok());
        assert!(fs::create_dir_all(project.join("_genkit/abc")).is_ok());
        assert!(symlink(&outside, project.join("_genkit/abc/helpers")).is_ok());
        assert_eq!(
            symlink_among_destinations(&project, &COMPOSITE_FILES, None),
            Some(project.join("_genkit/abc/helpers"))
        );
        assert!(fs::remove_file(project.join("_genkit/abc/helpers")).is_ok());
        assert!(symlink(outside.join("nothing"), &output).is_ok());
        assert_eq!(
            symlink_among_destinations(&project, &[], Some(&output)),
            Some(output)
        );
        let _ = fs::remove_dir_all(&base);
    }
}
