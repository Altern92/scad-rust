//! Drawing and bill-of-material checks.
//!
//! The pinned Python checker is the behavioral oracle.  This first native
//! implementation intentionally keeps the artifact contract small and
//! deterministic: it emits orthographic outline views and audited overall
//! dimensions, and implements the BOM rules without a Python runtime.

use crate::fit_limits;
use geo::{Area, BooleanOps, Coord, LineString, MultiPolygon, Polygon};
use regex::Regex;
use scad_core::{ExitMap, Outcome, Verdict};
use serde_json::Value;
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
};

pub const EXIT_MAP: ExitMap = ExitMap {
    pass: 0,
    fail: 3,
    degraded: None,
    usage: 4,
    extra: &[],
};

fn usage(message: impl Into<String>) -> Outcome {
    let message = message.into();
    Outcome::new(
        Verdict::Usage(message.clone()),
        vec![format!("ERROR: {message}")],
    )
    .with_stderr(vec![format!("ERROR: {message}")])
}

fn load_json(path: &Path) -> Result<Value, String> {
    let bytes = fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    serde_json::from_slice(&bytes).map_err(|e| format!("{} is not valid JSON: {e}", path.display()))
}

fn same_existing_path(a: &Path, b: &Path) -> bool {
    match (fs::canonicalize(a), fs::canonicalize(b)) {
        (Ok(a), Ok(b)) => a == b,
        _ => a == b,
    }
}

fn csv_cell(s: &str) -> String {
    if s.contains([',', '"', '\n', '\r']) {
        format!("\"{}\"", s.replace('"', "\"\""))
    } else {
        s.to_owned()
    }
}

fn density_from_scad(path: &Path) -> Option<f64> {
    let text = fs::read_to_string(path).ok()?;
    let re =
        Regex::new(r"(?m)^\s*//\s*EXPECTED_MASS\s*:\s*[0-9]+(?:\.[0-9]+)?\s*g?\s*@\s*([0-9.]+)")
            .ok()?;
    re.captures_iter(&text)
        .filter_map(|c| c.get(1)?.as_str().parse().ok())
        .next()
}

fn bom(project: &Path, config: &Value, build: &Path) -> Outcome {
    let layout = project.join("layout.scad");
    let source = match fs::read_to_string(&layout) {
        Ok(s) => s,
        Err(e) => return usage(format!("--bom needs layout.scad: {e}")),
    };
    let names_re = match Regex::new(r#"(?m)^\s*\[\s*"([A-Za-z0-9_]+)""#) {
        Ok(r) => r,
        Err(e) => return usage(e.to_string()),
    };
    let instances = config.get("instances").and_then(Value::as_object);
    let mut qty = BTreeMap::<String, usize>::new();
    for cap in names_re.captures_iter(&source) {
        let Some(m) = cap.get(1) else { continue };
        let instance = m.as_str();
        let direct = project
            .join("parts")
            .join(format!("{instance}.scad"))
            .is_file();
        let part = if direct {
            Some(instance.to_owned())
        } else {
            instances
                .and_then(|m| m.get(instance))
                .and_then(Value::as_str)
                .map(str::to_owned)
        };
        let Some(part) = part else {
            return usage(format!(
                "LAYOUT instance '{instance}' has no parts/{instance}.scad: map it in drawing.json \"instances\": {{\"{instance}\": \"<part file name>\"}}"
            ));
        };
        if part.is_empty() || part.contains(['/', '\\', ':']) || matches!(part.as_str(), "." | "..")
        {
            return usage(format!("invalid part mapping for instance {instance:?}"));
        }
        *qty.entry(part).or_default() += 1;
    }
    if qty.is_empty() {
        return usage("layout.scad has no recognized LAYOUT entries");
    }
    let mut rows: Vec<[String; 6]> = Vec::new();
    for (part, count) in &qty {
        let stl = build.join(format!("{part}.stl"));
        let mesh = match scad_mesh::load(&stl) {
            Ok(m) => m,
            Err(e) => return usage(format!("no usable {}: {e}", stl.display())),
        };
        if mesh.faces.is_empty() {
            return usage(format!("{} is empty", stl.display()));
        }
        let volume = mesh.metrics().volume.abs();
        let spec = config.get("parts").and_then(|v| v.get(part));
        let density = spec
            .and_then(|v| v.get("density_g_cm3"))
            .and_then(Value::as_f64)
            .or_else(|| density_from_scad(&project.join("parts").join(format!("{part}.scad"))));
        if density.is_some_and(|d| !d.is_finite() || d < 0.0) {
            return usage(format!(
                "part {part}: density_g_cm3 must be a non-negative number"
            ));
        }
        let material = spec
            .and_then(|v| v.get("material"))
            .and_then(Value::as_str)
            .unwrap_or("");
        rows.push([
            part.clone(),
            count.to_string(),
            material.to_owned(),
            format!("{volume:.1}"),
            density.map_or(String::new(), |d| format!("{:.2}", volume * d / 1000.0)),
            "part".into(),
        ]);
    }
    let fasteners_path = project.join("fasteners.json");
    let fj = if fasteners_path.is_file() {
        match load_json(&fasteners_path) {
            Ok(v) => v,
            Err(e) => return usage(e),
        }
    } else {
        Value::Null
    };
    let mut groups = BTreeMap::<(String, String, String), Vec<String>>::new();
    if let Some(items) = fj.get("fasteners").and_then(Value::as_array) {
        for item in items {
            let Some(d) = item.get("d").and_then(Value::as_f64) else {
                return usage("fastener d must be numeric");
            };
            let Some(length) = item.get("length").and_then(Value::as_f64) else {
                return usage("fastener length must be numeric");
            };
            if !d.is_finite() || d <= 0.0 || !length.is_finite() || length <= 0.0 {
                return usage("fastener d and length must be positive finite numbers");
            }
            let spec = item
                .get("spec")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_owned();
            let name = item
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or("?")
                .to_owned();
            groups
                .entry((spec, format!("{d}"), format!("{length}")))
                .or_default()
                .push(name);
        }
    }
    for ((spec, d, length), names) in &groups {
        let notes = if spec.is_empty() {
            format!("fastener ({})", names.join(", "))
        } else {
            format!("fastener {spec} ({})", names.join(", "))
        };
        rows.push([
            format!("M{d}x{length}"),
            names.len().to_string(),
            String::new(),
            String::new(),
            String::new(),
            notes,
        ]);
    }
    let mut purchased: BTreeMap<String, Value> = BTreeMap::new();
    if let Some(items) = fj.get("purchased").and_then(Value::as_object) {
        purchased.extend(items.iter().map(|(k, v)| (k.clone(), v.clone())));
    }
    if let Some(items) = config.get("purchased").and_then(Value::as_object) {
        purchased.extend(items.iter().map(|(k, v)| (k.clone(), v.clone())));
    }
    for (name, spec) in &purchased {
        if !spec.is_object() {
            return usage(format!("purchased {name:?}: expected an object"));
        }
        let q = spec.get("qty").and_then(Value::as_u64).unwrap_or(1);
        let designation = match spec.get("designation") {
            None => name,
            Some(v) => match v.as_str() {
                Some(s) => s,
                None => return usage(format!("purchased {name:?}: designation must be a string")),
            },
        };
        let mass = spec.get("mass_g").and_then(Value::as_f64);
        if q < 1
            || spec.get("qty").is_some_and(|v| v.as_u64().is_none())
            || designation.is_empty()
            || spec.get("mass_g").is_some_and(|_| mass.is_none())
            || mass.is_some_and(|m| !m.is_finite() || m < 0.0)
        {
            return usage(format!(
                "purchased {name:?}: give {{\"designation\": str, \"qty\": int >= 1, \"mass_g\": number >= 0 (optional)}}"
            ));
        }
        rows.push([
            designation.to_owned(),
            q.to_string(),
            String::new(),
            String::new(),
            mass.map_or(String::new(), |m| format!("{m:.2}")),
            format!("purchased ({name})"),
        ]);
    }
    let outdir = build.join("drawings");
    if let Err(e) = fs::create_dir_all(&outdir) {
        return usage(format!("{}: {e}", outdir.display()));
    }
    let mut csv = String::from("item,qty,material,volume_mm3,mass_g_each,notes\n");
    for row in &rows {
        csv.push_str(
            &row.iter()
                .map(|s| csv_cell(s))
                .collect::<Vec<_>>()
                .join(","),
        );
        csv.push('\n');
    }
    let out = outdir.join("bom.csv");
    if let Err(e) = fs::write(&out, csv) {
        return usage(format!("{}: {e}", out.display()));
    }
    Outcome::new(
        Verdict::Pass,
        vec![format!(
            "PASS: {}: {} part file(s), {} placed, {} fastener(s), {} purchased item(s)",
            out.display(),
            qty.len(),
            qty.values().sum::<usize>(),
            groups.values().map(Vec::len).sum::<usize>(),
            purchased.len()
        )],
    )
}

/// Run a native drawing check or BOM. With no `part`, validate all parts
/// declared in drawing.json (the `--all` mode in the pinned checker).
pub fn run(
    project: &Path,
    declaration: &Path,
    build: &Path,
    part: Option<&str>,
    is_bom: bool,
) -> Outcome {
    run_with_options(
        project,
        declaration,
        build,
        part,
        is_bom,
        false,
        false,
        0.05,
    )
}

pub fn run_with_options(
    project: &Path,
    declaration: &Path,
    build: &Path,
    part: Option<&str>,
    is_bom: bool,
    third_angle: bool,
    check_only: bool,
    tolerance: f64,
) -> Outcome {
    run_internal(
        project,
        declaration,
        build,
        part,
        is_bom,
        third_angle,
        check_only,
        tolerance,
        None,
    )
}

/// Validate all declared drawings after a current `validate --all` render.
/// Only STL paths included in `stls` may be used to create/refresh drawing
/// artifacts; other parts are check-only and must already have both files.
pub(crate) fn run_with_artifacts(
    project: &Path,
    declaration: &Path,
    build: &Path,
    stls: &[PathBuf],
) -> Outcome {
    run_internal(
        project,
        declaration,
        build,
        None,
        false,
        false,
        false,
        0.05,
        Some(stls),
    )
}

fn run_internal(
    project: &Path,
    declaration: &Path,
    build: &Path,
    part: Option<&str>,
    is_bom: bool,
    third_angle: bool,
    check_only: bool,
    tolerance: f64,
    current_stls: Option<&[PathBuf]>,
) -> Outcome {
    if !tolerance.is_finite() || tolerance < 0.0 {
        return usage("drawing tolerance must be a non-negative finite number");
    }
    let cfg = if declaration.is_file() {
        match load_json(declaration) {
            Ok(v) => v,
            Err(e) => return usage(e),
        }
    } else {
        Value::Object(Default::default())
    };
    if is_bom {
        return bom(project, &cfg, build);
    }
    let standard = cfg.get("standard").and_then(Value::as_str).unwrap_or("ISO");
    if !matches!(standard, "ISO" | "ASME") {
        return usage(format!("unknown drawing standard {standard:?}"));
    }
    let general_tolerance = cfg
        .get("general_tolerance")
        .and_then(Value::as_str)
        .unwrap_or(if standard == "ASME" {
            "not declared"
        } else {
            "ISO 2768-m"
        });
    let targets: Vec<String> = match part {
        Some(name) => vec![name.to_owned()],
        None => match cfg.get("parts").and_then(Value::as_object) {
            Some(parts) if !parts.is_empty() => parts.keys().cloned().collect(),
            _ => {
                return usage(
                    "drawing --all needs drawing.json with at least one entry under parts",
                );
            }
        },
    };
    let all_parts = part.is_none();
    let mut all_lines = Vec::new();
    let mut unsupported = false;
    let mut missing_current_stl = false;
    let mut feature_failures = Vec::new();
    let mut stackup_failures = Vec::new();
    for part in &targets {
        let stl = build.join(format!("{part}.stl"));
        if current_stls.is_some_and(|paths| !paths.iter().any(|p| same_existing_path(p, &stl))) {
            missing_current_stl = true;
            all_lines.push(format!("INCONCLUSIVE: {part}: no current-render STL was supplied; drawing freshness cannot be checked"));
            continue;
        }
        let mesh = match scad_mesh::load(&stl) {
            Ok(m) => m,
            Err(e) => return usage(format!("no usable {}: {e}", stl.display())),
        };
        let Some([lo, hi]) = mesh.metrics().bounds else {
            return usage(format!("{} is empty", stl.display()));
        };
        let mut measured = vec![
            ("X".to_owned(), hi[0] - lo[0]),
            ("Y".to_owned(), hi[1] - lo[1]),
            ("Z".to_owned(), hi[2] - lo[2]),
        ];
        let spec = cfg.get("parts").and_then(|v| v.get(part));
        if spec
            .and_then(|s| s.get("hole_dims"))
            .is_some_and(|v| v.as_str() != Some("ordinate"))
        {
            return usage(format!("{part}: hole_dims must be \"ordinate\""));
        }
        let holes_path = project.join("parts").join(format!("{part}.scad"));
        let hole_decls = match read_hole_declarations(&holes_path) {
            Ok(h) => h,
            Err(e) => return usage(e),
        };
        let datums = match datum_declarations(spec, hole_decls.len()) {
            Ok(v) => v,
            Err(e) => return usage(e),
        };
        let gdt = match gdt_declarations(spec, &datums, hole_decls.len()) {
            Ok(v) => v,
            Err(e) => return usage(e),
        };
        let (hole_dims, holes_unsupported) = measure_hole_dimensions(&mesh, &hole_decls, lo);
        measured.extend(hole_dims);
        let features = match feature_declarations(spec) {
            Ok(v) => v,
            Err(e) => return usage(e),
        };
        let (feature_dims, features_unsupported) = measure_features(&mesh, &features);
        for (name, actual) in &feature_dims {
            if let Some(decl) = features.iter().find(|f| f.name == *name) {
                let nominal = (decl.to[decl.axis] - decl.from[decl.axis]).abs();
                if (actual - nominal).abs() > tolerance {
                    feature_failures.push(format!("FAIL: {part}: feature {name} measures {actual:.2} mm, declared span is {nominal:.2} mm (tol {tolerance} mm)"));
                }
            }
        }
        measured.extend(feature_dims);
        unsupported |= holes_unsupported || features_unsupported;
        let sections = match section_defs(spec, [lo, hi]) {
            Ok(s) => s,
            Err(e) => return usage(e),
        };
        let section_dimensions = match measure_sections(&mesh, &sections) {
            Ok(s) => s,
            Err(e) => return usage(e),
        };
        measured.extend(section_dimensions);
        let mut drawing_dims = measured.clone();
        for (i, hole) in hole_decls.iter().enumerate() {
            set_dimension(&mut drawing_dims, &format!("H{}_D", i + 1), hole.diameter);
            for axis in 0..3 {
                if axis != hole.axis {
                    set_dimension(
                        &mut drawing_dims,
                        &format!("H{}_{}", i + 1, ["X", "Y", "Z"][axis]),
                        hole.center[axis] - lo[axis],
                    );
                }
            }
        }
        let details = match detail_declarations(spec, &sections, &features, &drawing_dims, [lo, hi])
        {
            Ok(v) => v,
            Err(e) => return usage(e),
        };
        for d in &details {
            measured.push((format!("SCALE_{}", d.letter), d.scale));
            drawing_dims.push((format!("SCALE_{}", d.letter), d.scale));
            for key in &d.keys {
                let actual = measured.iter().find(|(k, _)| k == key).map(|(_, v)| *v);
                let stated = drawing_dims.iter().find(|(k, _)| k == key).map(|(_, v)| *v);
                if let Some(v) = actual {
                    measured.push((format!("{}_{}", d.letter, key), v));
                }
                if let Some(v) = stated {
                    drawing_dims.push((format!("{}_{}", d.letter, key), v));
                }
            }
        }
        let mut labels = match dimension_labels(spec, &drawing_dims) {
            Ok(v) => v,
            Err(e) => return usage(e),
        };
        for d in &details {
            let scale = if d.scale.fract() == 0.0 {
                format!("{:.0}", d.scale)
            } else {
                d.scale.to_string()
            };
            labels.insert(
                format!("SCALE_{}", d.letter),
                format!("DETAIL {} ({scale}:1)", d.letter),
            );
            for key in &d.keys {
                if let Some(label) = labels.get(key).cloned() {
                    labels.insert(format!("{}_{}", d.letter, key), label);
                }
            }
        }
        let rendered_dims = rendered_dimensions(spec, &drawing_dims, &hole_decls);
        let mut rendered_labels = labels.clone();
        for (key, _) in &rendered_dims {
            if !rendered_labels.contains_key(key) {
                if let Some(alias) = key.split('+').next().and_then(|k| labels.get(k)) {
                    rendered_labels.insert(key.clone(), alias.clone());
                }
            }
        }
        let outdir = build.join("drawings");
        let svg_path = outdir.join(format!("{part}.svg"));
        let dxf_path = outdir.join(format!("{part}.dxf"));
        let projection = cfg.get("projection").and_then(Value::as_str);
        if projection.is_some_and(|p| !matches!(p, "first" | "third")) {
            return usage("projection must be first or third");
        }
        let third = third_angle
            || projection == Some("third")
            || (standard == "ASME" && projection != Some("first"));
        // `validate --all` may inspect a previously generated drawing, but must
        // never replace it when both artifacts exist. Missing artifacts are still
        // generated from this render's STL, matching the pinned --all contract.
        let artifact_check_only =
            (all_parts || current_stls.is_some()) && svg_path.is_file() && dxf_path.is_file();
        let part_check_only = check_only || artifact_check_only;
        if part_check_only {
            if !svg_path.is_file() || !dxf_path.is_file() {
                return usage(format!(
                    "--check-only: no {} / {}",
                    dxf_path.display(),
                    svg_path.display()
                ));
            }
        } else {
            let ordinate = spec
                .and_then(|s| s.get("hole_dims"))
                .and_then(Value::as_str)
                == Some("ordinate");
            let material = spec
                .and_then(|s| s.get("material"))
                .and_then(Value::as_str)
                .unwrap_or("not declared");
            let (svg, dxf) = make_orthographic(
                part,
                &mesh,
                &rendered_dims,
                &rendered_labels,
                third,
                ordinate,
                &details,
                &datums,
                &gdt,
                &hole_decls,
                standard,
                material,
                general_tolerance,
                &sections,
            );
            if let Err(e) = fs::create_dir_all(&outdir) {
                return usage(format!("{}: {e}", outdir.display()));
            }
            for (path, content) in [(&svg_path, svg), (&dxf_path, dxf)] {
                if let Err(e) = fs::write(path, content) {
                    return usage(format!("{}: {e}", path.display()));
                }
            }
        }
        let (mut dim_lines, dim_fail, dim_extra) =
            match gate_basic_dims(&svg_path, &dxf_path, &measured, &labels, tolerance) {
                Ok(v) => v,
                Err(e) => return usage(e),
            };
        if dim_fail {
            all_lines.append(&mut dim_lines);
            all_lines.push(
                "Hint: regenerate the drawing or correct its dimension and tolerance annotations."
                    .into(),
            );
            return Outcome::new(Verdict::Fail, all_lines);
        }
        if dim_extra {
            unsupported = true;
        }
        match check_drawing_stackup(project, part, spec, &measured) {
            Ok(fails) => stackup_failures.extend(fails),
            Err(e) => return usage(e),
        }
        all_lines.push(format!(
            "{}: {part}: X/Y/Z overall dimensions agree with mesh within {tolerance} mm{}",
            if unsupported { "INCONCLUSIVE" } else { "PASS" },
            if part_check_only {
                " (read back from SVG and DXF)"
            } else {
                " (verified after writing SVG and DXF)"
            }
        ));
    }
    if missing_current_stl {
        Outcome::new(
            Verdict::Inconclusive(
                "current-render STL missing for one or more declared drawing parts".into(),
            ),
            all_lines,
        )
    } else if !feature_failures.is_empty() {
        all_lines.extend(feature_failures);
        all_lines.push(
            "Hint: correct the feature declaration or regenerate the drawing from the current STL."
                .into(),
        );
        Outcome::new(Verdict::Fail, all_lines)
    } else if !stackup_failures.is_empty() {
        all_lines.extend(stackup_failures);
        all_lines.push(
            "Hint: declare a drawing tolerance that covers the linked stack-up tolerance.".into(),
        );
        Outcome::new(Verdict::Fail, all_lines)
    } else if unsupported {
        all_lines.push("INCONCLUSIVE: one or more declared hole or feature dimensions could not be measured reliably from the current STL.".into());
        Outcome::new(
            Verdict::Inconclusive("drawing declarations exceed implemented native scope".into()),
            all_lines,
        )
    } else {
        Outcome::new(Verdict::Pass, all_lines)
    }
}

fn dimension_labels(
    spec: Option<&Value>,
    measured: &[(String, f64)],
) -> Result<BTreeMap<String, String>, String> {
    let values = measured
        .iter()
        .map(|(k, v)| (k.as_str(), *v))
        .collect::<BTreeMap<_, _>>();
    let mut labels = measured
        .iter()
        .map(|(k, v)| {
            (
                k.clone(),
                format!("{}{v:.2}", if k.ends_with("_D") { "Ø" } else { "" }),
            )
        })
        .collect::<BTreeMap<_, _>>();
    let Some(tols) = spec.and_then(|s| s.get("tolerances")) else {
        return Ok(labels);
    };
    let Some(tols) = tols.as_object() else {
        return Err("tolerances must be an object".into());
    };
    for (key, tol) in tols {
        let Some(nominal) = values.get(key.as_str()).copied() else {
            return Err(format!(
                "tolerance key {key} does not name a drawing dimension"
            ));
        };
        let base = format!("{}{nominal:.2}", if key.ends_with("_D") { "Ø" } else { "" });
        let label = if let Some(class) = tol.as_str() {
            let (low, high) = fit_limits::deviations(class, nominal)?;
            format!("{base} {class} {high:+.3}/{low:+.3}")
        } else if let Some(pair) = tol.as_array() {
            if pair.len() != 2 {
                return Err(format!(
                    "tolerance {key} must have [lower, upper] deviations"
                ));
            }
            let lo = pair[0]
                .as_f64()
                .filter(|x| x.is_finite())
                .ok_or_else(|| format!("tolerance {key} lower deviation must be finite"))?;
            let hi = pair[1]
                .as_f64()
                .filter(|x| x.is_finite())
                .ok_or_else(|| format!("tolerance {key} upper deviation must be finite"))?;
            if lo > hi {
                return Err(format!(
                    "tolerance {key}: lower deviation exceeds upper deviation"
                ));
            }
            format!("{base} {hi:+.3}/{lo:+.3}")
        } else {
            return Err(format!(
                "tolerance {key} must be a deviation pair or ISO 286 class"
            ));
        };
        labels.insert(key.clone(), label);
    }
    Ok(labels)
}

fn set_dimension(dimensions: &mut Vec<(String, f64)>, key: &str, value: f64) {
    if let Some((_, stored)) = dimensions.iter_mut().find(|(k, _)| k == key) {
        *stored = value;
    } else {
        dimensions.push((key.to_owned(), value));
    }
}

fn check_drawing_stackup(
    project: &Path,
    part: &str,
    spec: Option<&Value>,
    measured: &[(String, f64)],
) -> Result<Vec<String>, String> {
    let path = project.join("stackup.json");
    if !path.is_file() {
        return Ok(Vec::new());
    }
    let cfg = load_json(&path)?;
    let Some(chains) = cfg.get("chains").and_then(Value::as_array) else {
        return Err("stackup.json needs a chains array".into());
    };
    let mut fails = Vec::new();
    for chain in chains {
        let cname = chain.get("name").and_then(Value::as_str).unwrap_or("?");
        let Some(links) = chain.get("links").and_then(Value::as_array) else {
            continue;
        };
        for link in links {
            let reference = link.get("drawing").and_then(Value::as_str).unwrap_or("");
            let Some((owner, key)) = reference.split_once('.') else {
                continue;
            };
            if owner != part {
                continue;
            }
            let where_ = format!(
                "stackup.json chain {cname} link {}",
                link.get("name").and_then(Value::as_str).unwrap_or("?")
            );
            let Some((_, nominal)) = measured.iter().find(|(k, _)| k == key) else {
                return Err(format!(
                    "{where_}: drawing dimension {reference} does not exist"
                ));
            };
            let nominal_link = link
                .get("nominal_mm")
                .and_then(Value::as_f64)
                .filter(|v| v.is_finite())
                .ok_or_else(|| format!("{where_}: nominal_mm must be numeric"))?;
            let forms = ["tol_mm", "dev_mm", "iso"]
                .iter()
                .filter(|k| link.get(**k).is_some())
                .count();
            if forms != 1 {
                return Err(format!("{where_}: give exactly one of tol_mm, dev_mm, iso"));
            }
            let pair = if let Some(v) = link.get("tol_mm") {
                let t = v
                    .as_f64()
                    .filter(|x| x.is_finite())
                    .ok_or_else(|| format!("{where_}: tol_mm must be finite"))?
                    .abs();
                (-t, t)
            } else if let Some(v) = link.get("dev_mm") {
                let a = v
                    .as_array()
                    .filter(|a| a.len() == 2)
                    .ok_or_else(|| format!("{where_}: dev_mm must have two endpoints"))?;
                let lo = a[0]
                    .as_f64()
                    .filter(|x| x.is_finite())
                    .ok_or_else(|| format!("{where_}: dev_mm must be finite"))?;
                let hi = a[1]
                    .as_f64()
                    .filter(|x| x.is_finite())
                    .ok_or_else(|| format!("{where_}: dev_mm must be finite"))?;
                if lo > hi {
                    return Err(format!("{where_}: dev_mm lower exceeds upper"));
                }
                (lo, hi)
            } else {
                let class = link
                    .get("iso")
                    .and_then(Value::as_str)
                    .ok_or_else(|| format!("{where_}: iso must be a class"))?;
                fit_limits::deviations(class, nominal_link)?
            };
            let declared = spec
                .and_then(|s| s.get("tolerances"))
                .and_then(|t| t.get(key));
            let got = if let Some(t) = declared {
                if let Some(pair) = t.as_array().filter(|a| a.len() == 2) {
                    Some((
                        pair[0].as_f64().unwrap_or(f64::NAN),
                        pair[1].as_f64().unwrap_or(f64::NAN),
                    ))
                } else if let Some(class) = t.as_str() {
                    Some(fit_limits::deviations(class, *nominal)?)
                } else {
                    None
                }
            } else {
                None
            };
            if got.is_none_or(|(lo, hi)| (lo - pair.0).abs() > 1e-6 || (hi - pair.1).abs() > 1e-6) {
                fails.push(format!("FAIL: {part}: {key} drawing tolerance does not match {where_} (expected {:+.3}/{:+.3}) -- Hint: declare the stack-up tolerance in drawing.json",pair.1,pair.0));
            }
        }
    }
    Ok(fails)
}

fn rendered_dimensions(
    spec: Option<&Value>,
    measured: &[(String, f64)],
    holes: &[HoleDecl],
) -> Vec<(String, f64)> {
    if spec
        .and_then(|s| s.get("hole_dims"))
        .and_then(Value::as_str)
        != Some("ordinate")
    {
        return measured.to_vec();
    }
    let mut groups = BTreeMap::<(usize, char, i64), Vec<String>>::new();
    for (key, value) in measured {
        let Some(axis) = key
            .strip_prefix('H')
            .and_then(|s| s.rsplit_once('_'))
            .and_then(|(n, a)| {
                (!n.is_empty() && n.chars().all(|c| c.is_ascii_digit()) && a.len() == 1)
                    .then(|| a.chars().next())
                    .flatten()
            })
        else {
            continue;
        };
        let index = key
            .strip_prefix('H')
            .and_then(|s| s.rsplit_once('_'))
            .and_then(|(n, _)| n.parse::<usize>().ok())
            .unwrap_or(0);
        if matches!(axis, 'X' | 'Y' | 'Z') && index > 0 && index <= holes.len() {
            groups
                .entry((holes[index - 1].axis, axis, (value * 100.0).round() as i64))
                .or_default()
                .push(key.clone());
        }
    }
    let aliases = groups
        .into_iter()
        .filter_map(|((_, _, hundredths), mut keys)| {
            if keys.len() < 2 {
                return None;
            }
            keys.sort();
            Some((keys.join("+"), hundredths as f64 / 100.0))
        })
        .collect::<Vec<_>>();
    let grouped = aliases
        .iter()
        .flat_map(|(k, _)| k.split('+').map(str::to_owned))
        .collect::<std::collections::BTreeSet<_>>();
    let mut out = measured
        .iter()
        .filter(|(k, _)| !grouped.contains(k))
        .cloned()
        .collect::<Vec<_>>();
    out.extend(aliases);
    out.sort_by(|a, b| a.0.cmp(&b.0));
    out
}

#[derive(Clone, Debug)]
struct HoleDecl {
    center: [f64; 3],
    axis: usize,
    diameter: f64,
}

fn read_hole_declarations(path: &Path) -> Result<Vec<HoleDecl>, String> {
    let Ok(text) = fs::read_to_string(path) else {
        return Ok(Vec::new());
    };
    let re=Regex::new(r#"(?m)^\s*//\s*EXPECTED_HOLE\s*:\s*\[\s*([-+0-9.eE]+)\s*,\s*([-+0-9.eE]+)\s*,\s*([-+0-9.eE]+)\s*,\s*"([XYZ])"\s*,\s*([-+0-9.eE]+)\s*\]"#).map_err(|e|e.to_string())?;
    let mut holes = Vec::new();
    let markers = text.matches("EXPECTED_HOLE").count();
    for cap in re.captures_iter(&text) {
        let num = |i: usize| {
            cap.get(i)
                .and_then(|m| m.as_str().parse::<f64>().ok())
                .filter(|v| v.is_finite())
                .ok_or_else(|| format!("{}: EXPECTED_HOLE values must be finite", path.display()))
        };
        let center = [num(1)?, num(2)?, num(3)?];
        let axis = match cap.get(4).map(|m| m.as_str()) {
            Some("X") => 0,
            Some("Y") => 1,
            _ => 2,
        };
        let diameter = num(5)?;
        if diameter <= 0.0 {
            return Err(format!(
                "{}: EXPECTED_HOLE diameter must be positive",
                path.display()
            ));
        }
        holes.push(HoleDecl {
            center,
            axis,
            diameter,
        });
    }
    if markers != holes.len() {
        return Err(format!(
            "{}: malformed EXPECTED_HOLE declaration",
            path.display()
        ));
    }
    Ok(holes)
}

fn measure_hole_dimensions(
    mesh: &scad_mesh::Mesh,
    holes: &[HoleDecl],
    bounds_min: [f64; 3],
) -> (Vec<(String, f64)>, bool) {
    let mut dims = Vec::new();
    let mut unsupported = false;
    for (i, hole) in holes.iter().enumerate() {
        let axis = hole.axis;
        let mut origin = [0.0; 3];
        origin[axis] = hole.center[axis];
        let mut normal = [0.0; 3];
        normal[axis] = 1.0;
        let measured = mesh.section(origin, normal).and_then(|section| {
            let (h, v) = match axis {
                0 => (1, 2),
                1 => (0, 2),
                _ => (0, 1),
            };
            section
                .closed
                .iter()
                .filter_map(|ring| {
                    if ring.len() < 8 {
                        return None;
                    }
                    let pts = &ring[..ring.len().saturating_sub(1)];
                    if pts.len() < 6 {
                        return None;
                    }
                    let cx = pts.iter().map(|p| p[h]).sum::<f64>() / pts.len() as f64;
                    let cy = pts.iter().map(|p| p[v]).sum::<f64>() / pts.len() as f64;
                    let rs = pts
                        .iter()
                        .map(|p| (p[h] - cx).hypot(p[v] - cy))
                        .collect::<Vec<_>>();
                    let r = rs.iter().sum::<f64>() / rs.len() as f64;
                    let spread = rs.iter().fold(0.0_f64, |m, x| m.max((x - r).abs()));
                    (r > 0.0 && spread <= 0.15).then_some((r * 2.0, cx, cy))
                })
                .min_by(|a, b| {
                    (a.1 - hole.center[h])
                        .hypot(a.2 - hole.center[v])
                        .total_cmp(&(b.1 - hole.center[h]).hypot(b.2 - hole.center[v]))
                })
        });
        let Some((diameter, cx, cy)) = measured else {
            unsupported = true;
            continue;
        };
        if (diameter - hole.diameter).abs() > 0.05 {
            unsupported = true;
        }
        let name = format!("H{}", i + 1);
        dims.push((format!("{name}_D"), diameter));
        let mut center = hole.center;
        let (h, v) = match axis {
            0 => (1, 2),
            1 => (0, 2),
            _ => (0, 1),
        };
        center[h] = cx;
        center[v] = cy;
        for coordinate_axis in 0..3 {
            if coordinate_axis != axis {
                dims.push((
                    format!("{name}_{}", ["X", "Y", "Z"][coordinate_axis]),
                    center[coordinate_axis] - bounds_min[coordinate_axis],
                ));
            }
        }
    }
    (dims, unsupported)
}

#[derive(Clone, Debug)]
struct FeatureDecl {
    name: String,
    axis: usize,
    from: [f64; 3],
    to: [f64; 3],
}

fn feature_declarations(spec: Option<&Value>) -> Result<Vec<FeatureDecl>, String> {
    let Some(features) = spec.and_then(|s| s.get("features")) else {
        return Ok(Vec::new());
    };
    let Some(features) = features.as_object() else {
        return Err("features must be an object".into());
    };
    let name_re = Regex::new(r"^[A-Z][A-Z0-9]+(?:_D)?$").map_err(|e| e.to_string())?;
    let hole_dim_re = Regex::new(r"^H[1-9][0-9]*_(?:D|[XYZ])$").map_err(|e| e.to_string())?;
    let mut out = Vec::new();
    for (name, f) in features {
        if !name_re.is_match(name)
            || matches!(name.as_str(), "X" | "Y" | "Z")
            || hole_dim_re.is_match(name)
        {
            return Err(format!(
                "feature {name:?}: use a name like STEP / BOSS_D, not an automatic dimension key"
            ));
        }
        let axis = match f.get("axis").and_then(Value::as_str) {
            Some("X") => 0,
            Some("Y") => 1,
            Some("Z") => 2,
            _ => return Err(format!("feature {name}: axis must be X, Y, or Z")),
        };
        let point = |key: &str| -> Result<[f64; 3], String> {
            let a = f
                .get(key)
                .and_then(Value::as_array)
                .filter(|a| a.len() == 3)
                .ok_or_else(|| format!("feature {name}: {key} must be [x, y, z]"))?;
            let mut p = [0.0; 3];
            for i in 0..3 {
                p[i] = a[i].as_f64().filter(|v| v.is_finite()).ok_or_else(|| {
                    format!("feature {name}: {key} values must be finite numbers")
                })?;
            }
            Ok(p)
        };
        let from = point("from")?;
        let to = point("to")?;
        if (to[axis] - from[axis]).abs() < 1e-6 {
            return Err(format!(
                "feature {name}: from and to are at the same axis coordinate"
            ));
        }
        out.push(FeatureDecl {
            name: name.clone(),
            axis,
            from,
            to,
        });
    }
    Ok(out)
}

fn line_surface(mesh: &scad_mesh::Mesh, axis: usize, point: [f64; 3]) -> Option<f64> {
    let other: Vec<usize> = (0..3).filter(|i| *i != axis).collect();
    let (u, v) = (other[0], other[1]);
    let (x, y) = (point[u], point[v]);
    let mut hits = Vec::new();
    for face in &mesh.faces {
        let p = face
            .iter()
            .map(|&i| mesh.vertices[i as usize])
            .collect::<Vec<_>>();
        let (x0, y0, x1, y1, x2, y2) = (p[0][u], p[0][v], p[1][u], p[1][v], p[2][u], p[2][v]);
        let den = (y1 - y2) * (x0 - x2) + (x2 - x1) * (y0 - y2);
        if den.abs() < 1e-12 {
            continue;
        }
        let a = ((y1 - y2) * (x - x2) + (x2 - x1) * (y - y2)) / den;
        let b = ((y2 - y0) * (x - x2) + (x0 - x2) * (y - y2)) / den;
        let c = 1.0 - a - b;
        if a >= -1e-7 && b >= -1e-7 && c >= -1e-7 {
            hits.push(a * p[0][axis] + b * p[1][axis] + c * p[2][axis]);
        }
    }
    hits.into_iter().min_by(|a, b| {
        (*a - point[axis])
            .abs()
            .total_cmp(&(*b - point[axis]).abs())
            .then_with(|| a.total_cmp(b))
    })
}

fn measure_features(
    mesh: &scad_mesh::Mesh,
    features: &[FeatureDecl],
) -> (Vec<(String, f64)>, bool) {
    let mut dims = Vec::new();
    let mut unsupported = false;
    for f in features {
        match (
            line_surface(mesh, f.axis, f.from),
            line_surface(mesh, f.axis, f.to),
        ) {
            (Some(a), Some(b)) => dims.push((f.name.clone(), (b - a).abs())),
            _ => unsupported = true,
        }
    }
    (dims, unsupported)
}

#[derive(Clone, Debug)]
struct DetailDecl {
    letter: String,
    view: String,
    center: [f64; 2],
    radius: f64,
    scale: f64,
    keys: Vec<String>,
}

fn detail_declarations(
    spec: Option<&Value>,
    sections: &[(String, usize, f64)],
    features: &[FeatureDecl],
    measured: &[(String, f64)],
    bounds: [[f64; 3]; 2],
) -> Result<Vec<DetailDecl>, String> {
    let Some(entries) = spec.and_then(|s| s.get("details")) else {
        return Ok(Vec::new());
    };
    let entries = entries
        .as_array()
        .ok_or_else(|| "details must be an array".to_owned())?;
    let mut used = sections
        .iter()
        .map(|s| s.0.clone())
        .collect::<std::collections::BTreeSet<_>>();
    let mut out = Vec::new();
    for d in entries {
        let letter = d
            .get("letter")
            .and_then(Value::as_str)
            .ok_or_else(|| "detail needs letter A-Z".to_owned())?;
        if letter.len() != 1 || !letter.as_bytes()[0].is_ascii_uppercase() {
            return Err("detail letter must be one capital letter".into());
        }
        if !used.insert(letter.to_owned()) {
            return Err(format!(
                "detail {letter}: letter already used by a section or another detail"
            ));
        }
        let view = d
            .get("view")
            .and_then(Value::as_str)
            .ok_or_else(|| format!("detail {letter}: view must be front, top, or side"))?;
        let (h, v) = match view {
            "front" => (0, 2),
            "top" => (0, 1),
            "side" => (1, 2),
            _ => return Err(format!("detail {letter}: view must be front, top, or side")),
        };
        let center = d
            .get("center")
            .and_then(Value::as_array)
            .filter(|a| a.len() == 2)
            .ok_or_else(|| format!("detail {letter}: center must have two coordinates"))?;
        let c = [
            center[0]
                .as_f64()
                .filter(|x| x.is_finite())
                .ok_or_else(|| format!("detail {letter}: center must be numeric"))?,
            center[1]
                .as_f64()
                .filter(|x| x.is_finite())
                .ok_or_else(|| format!("detail {letter}: center must be numeric"))?,
        ];
        let radius = d
            .get("radius")
            .and_then(Value::as_f64)
            .filter(|x| x.is_finite() && *x > 0.0)
            .ok_or_else(|| format!("detail {letter}: radius must be positive"))?;
        let scale = d
            .get("scale")
            .and_then(Value::as_f64)
            .filter(|x| x.is_finite() && *x > 0.0)
            .ok_or_else(|| format!("detail {letter}: scale must be positive"))?;
        let inside = |p: [f64; 3]| (p[h] - c[0]).hypot(p[v] - c[1]) <= radius;
        let mut keys = Vec::new();
        let mut candidates = vec![
            (
                "FRONT".to_owned(),
                "X".to_owned(),
                [bounds[0][0], bounds[0][1], bounds[0][2]],
                [bounds[1][0], bounds[0][1], bounds[0][2]],
                "X".to_owned(),
            ),
            (
                "FRONT".to_owned(),
                "Z".to_owned(),
                [bounds[0][0], bounds[0][1], bounds[0][2]],
                [bounds[0][0], bounds[0][1], bounds[1][2]],
                "Z".to_owned(),
            ),
            (
                "TOP".to_owned(),
                "Y".to_owned(),
                [bounds[0][0], bounds[0][1], bounds[0][2]],
                [bounds[0][0], bounds[1][1], bounds[0][2]],
                "Y".to_owned(),
            ),
        ];
        for f in features {
            let view = if f.axis == 1 { "TOP" } else { "FRONT" };
            candidates.push((
                view.into(),
                ["X", "Y", "Z"][f.axis].into(),
                f.from,
                f.to,
                f.name.clone(),
            ));
        }
        for (candidate_view, _, a, b, key) in candidates {
            if candidate_view
                == match view {
                    "front" => "FRONT",
                    "top" => "TOP",
                    _ => "SIDE",
                }
                && inside(a)
                && inside(b)
                && measured.iter().any(|(k, _)| k == &key)
            {
                keys.push(key);
            }
        }
        out.push(DetailDecl {
            letter: letter.to_owned(),
            view: view.to_owned(),
            center: c,
            radius,
            scale,
            keys,
        });
    }
    Ok(out)
}

fn datum_declarations(
    spec: Option<&Value>,
    nholes: usize,
) -> Result<BTreeMap<String, String>, String> {
    let Some(value) = spec.and_then(|s| s.get("datums")) else {
        return Ok(BTreeMap::new());
    };
    let object = value
        .as_object()
        .ok_or_else(|| "datums must be an object".to_owned())?;
    let mut out = BTreeMap::new();
    for (letter, value) in object {
        if letter.len() != 1 || !letter.as_bytes()[0].is_ascii_uppercase() {
            return Err("datum names must be one capital letter".into());
        }
        let face = value
            .as_str()
            .ok_or_else(|| format!("datum {letter} must name a face or hole"))?;
        let hole_index = face
            .strip_prefix("hole")
            .and_then(|n| n.parse::<usize>().ok())
            .filter(|n| *n > 0 && *n <= nholes);
        if !matches!(face, "+X" | "-X" | "+Y" | "-Y" | "+Z" | "-Z") && hole_index.is_none() {
            return Err(format!(
                "datum {letter} on '{face}': not a face or declared hole"
            ));
        }
        out.insert(letter.clone(), face.to_owned());
    }
    Ok(out)
}

#[derive(Clone, Debug)]
struct GdtDecl {
    symbol: String,
    on: String,
    tol: f64,
    diameter: bool,
    datums: Vec<String>,
}

fn gdt_declarations(
    spec: Option<&Value>,
    datums: &BTreeMap<String, String>,
    nholes: usize,
) -> Result<Vec<GdtDecl>, String> {
    let Some(value) = spec.and_then(|s| s.get("gdt")) else {
        return Ok(Vec::new());
    };
    let entries = value
        .as_array()
        .ok_or_else(|| "gdt must be an array".to_owned())?;
    let mut out = Vec::new();
    for g in entries {
        let symbol = g
            .get("symbol")
            .and_then(Value::as_str)
            .ok_or_else(|| "GD&T frame needs symbol".to_owned())?;
        let class = match symbol {
            "flatness" | "straightness" | "circularity" | "cylindricity" => "form",
            "perpendicularity" | "parallelism" | "angularity" => "orientation",
            "position" => "location",
            "circular_runout" | "total_runout" => "runout",
            _ => return Err(format!("GD&T symbol '{symbol}' unknown")),
        };
        let on = g
            .get("on")
            .and_then(Value::as_str)
            .ok_or_else(|| format!("{symbol}: frame needs on"))?;
        let hole_on = on
            .strip_prefix("hole")
            .and_then(|n| n.parse::<usize>().ok())
            .filter(|n| *n > 0 && *n <= nholes)
            .is_some();
        if !hole_on && !matches!(on, "+X" | "-X" | "+Y" | "-Y" | "+Z" | "-Z") {
            return Err(format!(
                "{symbol}: feature '{on}' is not a face or declared hole"
            ));
        }
        let tol = g
            .get("tol_mm")
            .and_then(Value::as_f64)
            .filter(|x| x.is_finite() && *x > 0.0)
            .ok_or_else(|| format!("{symbol} on {on}: tol_mm must be a number > 0"))?;
        let ds = g
            .get("datums")
            .and_then(Value::as_array)
            .map(|a| {
                a.iter()
                    .map(|x| {
                        x.as_str()
                            .map(str::to_owned)
                            .ok_or_else(|| format!("{symbol}: datums must be letters"))
                    })
                    .collect::<Result<Vec<_>, _>>()
            })
            .transpose()?
            .unwrap_or_default();
        if class == "form" && !ds.is_empty() {
            return Err(format!("{symbol} on {on}: a form tolerance takes no datum"));
        }
        if matches!(class, "orientation" | "runout") && ds.is_empty() {
            return Err(format!(
                "{symbol} on {on}: an {class} tolerance needs a datum"
            ));
        }
        if symbol == "flatness" && hole_on
            || matches!(symbol, "circularity" | "cylindricity") && !hole_on
        {
            return Err(format!(
                "{symbol} on {on}: flatness goes on a face, circularity / cylindricity on a hole"
            ));
        }
        for d in &ds {
            if !datums.contains_key(d) {
                return Err(format!(
                    "{symbol} on {on}: datum {d} is not declared in datums"
                ));
            }
        }
        out.push(GdtDecl {
            symbol: symbol.to_owned(),
            on: on.to_owned(),
            tol,
            diameter: g.get("diameter").and_then(Value::as_bool).unwrap_or(false),
            datums: ds,
        });
    }
    Ok(out)
}

fn gate_basic_dims(
    svg: &Path,
    dxf: &Path,
    measured: &[(String, f64)],
    labels: &BTreeMap<String, String>,
    tolerance: f64,
) -> Result<(Vec<String>, bool, bool), String> {
    let expected = measured
        .iter()
        .map(|(k, v)| (k.clone(), *v))
        .collect::<BTreeMap<_, _>>();
    let mut failures = Vec::new();
    let mut extra = false;
    for (path, dims) in [(svg, read_svg_dims(svg)?), (dxf, read_dxf_dims(dxf)?)] {
        let source = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("drawing");
        for key in expected.keys() {
            if !dims.contains_key(key) {
                failures.push(format!(
                    "FAIL: {source}: dimension {key} missing (mesh measures {:.3})",
                    expected[key]
                ));
            }
        }
        for (key, text) in dims {
            let Some(want) = expected.get(&key) else {
                extra = true;
                continue;
            };
            let want_text = labels.get(&key).map(String::as_str).unwrap_or("");
            let numeric_text = text
                .trim_start_matches('Ø')
                .split_whitespace()
                .next()
                .and_then(|v| v.parse::<f64>().ok());
            let state = numeric_text.map_or_else(|| text.clone(), |v| format!("{v:.2}"));
            if text != want_text {
                failures.push(format!("FAIL: {source}: {key} states {state}, mesh measures {want:.2} (tolerance/declaration mismatch; expected {want_text}) -- Hint: correct the drawing annotation or regenerate it from the current STL."));
            }
            if !key.starts_with("SCALE_") {
                if numeric_text.is_none_or(|value| (value - want).abs() > tolerance) {
                    failures.push(format!("FAIL: {source}: {key} states {}, mesh measures {want:.2} (tol {tolerance} mm) -- Hint: correct the drawing annotation or regenerate it from the current STL.",numeric_text.map_or("non-numeric".into(),|v|format!("{v:.2}"))));
                }
            }
        }
    }
    let failed = !failures.is_empty();
    Ok((failures, failed, extra))
}

fn read_svg_dims(path: &Path) -> Result<BTreeMap<String, String>, String> {
    let text = fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let re = Regex::new(r#"data-dim="([^"]+)"[^>]*>([^<]*)<"#).map_err(|e| e.to_string())?;
    let mut out = BTreeMap::new();
    for c in re.captures_iter(&text) {
        let val = c
            .get(2)
            .map(|v| v.as_str().trim().to_owned())
            .ok_or_else(|| format!("{}: dimension text is missing", path.display()))?;
        for key in c.get(1).map_or("", |v| v.as_str()).split('+') {
            out.insert(key.to_owned(), val.clone());
        }
    }
    Ok(out)
}

fn read_dxf_dims(path: &Path) -> Result<BTreeMap<String, String>, String> {
    let text = fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let lines: Vec<&str> = text.lines().map(str::trim).collect();
    let mut out = BTreeMap::new();
    let mut i = 0;
    while i + 1 < lines.len() {
        if lines[i] == "0" && lines[i + 1] == "TEXT" {
            let mut layer = "";
            let mut value = None;
            i += 2;
            while i + 1 < lines.len() && lines[i] != "0" {
                match lines[i] {
                    "8" => layer = lines[i + 1],
                    "1" => value = Some(lines[i + 1]),
                    _ => {}
                }
                i += 2;
            }
            if let Some(keys) = layer.strip_prefix("DIM_") {
                let text = value
                    .ok_or_else(|| format!("{}: DIM layer text is missing", path.display()))?
                    .to_owned();
                for key in keys.split('+') {
                    out.insert(key.to_owned(), text.clone());
                }
            }
        } else {
            i += 1;
        }
    }
    Ok(out)
}

fn projected(mesh: &scad_mesh::Mesh, h: usize, v: usize) -> MultiPolygon<f64> {
    let mut result = MultiPolygon(Vec::new());
    for face in &mesh.faces {
        let mut points: Vec<Coord<f64>> = face
            .iter()
            .map(|&i| {
                let p = mesh.vertices[i as usize];
                Coord { x: p[h], y: p[v] }
            })
            .collect();
        if points.len() != 3 {
            continue;
        }
        points.push(points[0]);
        let polygon = Polygon::new(LineString::new(points), Vec::new());
        if polygon.unsigned_area() <= 1e-12 {
            continue;
        }
        result = if result.0.is_empty() {
            MultiPolygon(vec![polygon])
        } else {
            result.union(&MultiPolygon(vec![polygon]))
        };
    }
    result
}

fn append_dxf_polyline(dxf: &mut String, layer: &str, points: &[(f64, f64)]) {
    dxf.push_str(&format!(
        "0\nLWPOLYLINE\n100\nAcDbEntity\n8\n{layer}\n100\nAcDbPolyline\n90\n{}\n70\n0\n",
        points.len()
    ));
    for (x, y) in points {
        dxf.push_str(&format!("10\n{x:.4}\n20\n{y:.4}\n"));
    }
}

fn make_orthographic(
    part: &str,
    mesh: &scad_mesh::Mesh,
    dims: &[(String, f64)],
    labels: &BTreeMap<String, String>,
    third: bool,
    ordinate: bool,
    details: &[DetailDecl],
    datums: &BTreeMap<String, String>,
    gdt: &[GdtDecl],
    holes: &[HoleDecl],
    standard: &str,
    material: &str,
    general_tolerance: &str,
    sections: &[(String, usize, f64)],
) -> (String, String) {
    let front_y = if third { 205.0 } else { 50.0 };
    let top_y = if third { 50.0 } else { 205.0 };
    let views = [
        ("FRONT", 0, 2, 40.0, front_y),
        ("TOP", 0, 1, 40.0, top_y),
        ("SIDE", 1, 2, 360.0, front_y),
    ];
    let mut svg = format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="720" height="420" viewBox="0 0 720 420"><rect width="100%" height="100%" fill="white"/><text x="20" y="24">{part} - ORTHOGRAPHIC / mm</text>"#
    );
    let mut dxf = String::from(
        "0\nSECTION\n2\nHEADER\n9\n$ACADVER\n1\nAC1021\n9\n$DWGCODEPAGE\n3\nUTF-8\n0\nENDSEC\n0\nSECTION\n2\nTABLES\n0\nTABLE\n2\nLTYPE\n5\n100\n330\n0\n100\nAcDbSymbolTable\n70\n2\n0\nLTYPE\n5\n101\n330\n100\n100\nAcDbSymbolTableRecord\n100\nAcDbLinetypeTableRecord\n2\nCONTINUOUS\n70\n0\n3\nSolid line\n72\n65\n73\n0\n40\n0.0\n0\nLTYPE\n5\n102\n330\n100\n100\nAcDbSymbolTableRecord\n100\nAcDbLinetypeTableRecord\n2\nDASHED\n70\n0\n3\nDashed __ __ __\n72\n65\n73\n2\n40\n6.0\n49\n3.0\n74\n0\n49\n-3.0\n74\n0\n0\nENDTAB\n0\nTABLE\n2\nLAYER\n5\n103\n330\n0\n100\nAcDbSymbolTable\n70\n7\n0\nLAYER\n5\n104\n330\n103\n100\nAcDbSymbolTableRecord\n100\nAcDbLayerTableRecord\n2\n0\n70\n0\n62\n7\n6\nCONTINUOUS\n0\nLAYER\n5\n105\n330\n103\n100\nAcDbSymbolTableRecord\n100\nAcDbLayerTableRecord\n2\nHIDDEN_FRONT\n70\n0\n62\n7\n6\nDASHED\n0\nLAYER\n5\n106\n330\n103\n100\nAcDbSymbolTableRecord\n100\nAcDbLayerTableRecord\n2\nHIDDEN_SIDE\n70\n0\n62\n7\n6\nDASHED\n0\nLAYER\n5\n107\n330\n103\n100\nAcDbSymbolTableRecord\n100\nAcDbLayerTableRecord\n2\nHIDDEN_TOP\n70\n0\n62\n7\n6\nDASHED\n0\nLAYER\n5\n108\n330\n103\n100\nAcDbSymbolTableRecord\n100\nAcDbLayerTableRecord\n2\nEDGES_FRONT\n70\n0\n62\n7\n6\nCONTINUOUS\n0\nLAYER\n5\n109\n330\n103\n100\nAcDbSymbolTableRecord\n100\nAcDbLayerTableRecord\n2\nEDGES_TOP\n70\n0\n62\n7\n6\nCONTINUOUS\n0\nLAYER\n5\n10A\n330\n103\n100\nAcDbSymbolTableRecord\n100\nAcDbLayerTableRecord\n2\nEDGES_SIDE\n70\n0\n62\n7\n6\nCONTINUOUS\n0\nENDTAB\n0\nENDSEC\n0\nSECTION\n2\nENTITIES\n",
    );
    for (label, h, v, ox, oy) in views {
        let polygons = projected(mesh, h, v);
        svg.push_str(&format!("<text x=\"{ox}\" y=\"{}\">{label}</text><g fill=\"none\" stroke=\"black\" stroke-width=\"1.2\">",oy-6.0));
        for poly in polygons.0 {
            let mut path = String::new();
            for ring in std::iter::once(poly.exterior()).chain(poly.interiors()) {
                let mut first = true;
                for c in ring.0.iter() {
                    let (x, y) = (ox + c.x, oy - c.y);
                    if first {
                        path.push_str(&format!("M{x:.3},{y:.3}"));
                        first = false;
                    } else {
                        path.push_str(&format!("L{x:.3},{y:.3}"));
                    }
                }
                path.push('Z');
                dxf.push_str(&format!("0\nLWPOLYLINE\n100\nAcDbEntity\n8\nVIEW_{label}\n100\nAcDbPolyline\n90\n{}\n70\n1\n",ring.0.len()));
                for c in ring.0.iter() {
                    dxf.push_str(&format!(
                        "10\n{:.4}\n20\n{:.4}\n",
                        ox + c.x,
                        420.0 - (oy - c.y)
                    ));
                }
            }
            svg.push_str(&format!("<path d=\"{path}\"/>"));
        }
        svg.push_str("</g>");
    }
    if let Some([lo, hi]) = mesh.metrics().bounds {
        // A whole-mesh projection can fill a blind opening with its bottom
        // surface. Slice just below the top face and retain only circular
        // section rings that agree with a declared vertical hole.
        let depth = (hi[2] - lo[2]).abs();
        let z = hi[2] - (depth * 0.005).clamp(0.001, 0.1);
        if let Some(section) = mesh.section([0.0, 0.0, z], [0.0, 0.0, 1.0]) {
            for hole in holes.iter().filter(|h| h.axis == 2) {
                let mut selected: Option<(&Vec<[f64; 3]>, f64)> = None;
                for ring in section.closed.iter().filter(|r| r.len() >= 8) {
                    let pts = &ring[..ring.len() - 1];
                    let cx = pts.iter().map(|p| p[0]).sum::<f64>() / pts.len() as f64;
                    let cy = pts.iter().map(|p| p[1]).sum::<f64>() / pts.len() as f64;
                    let radii = pts.iter().map(|p| (p[0] - cx).hypot(p[1] - cy)).collect::<Vec<_>>();
                    let radius = radii.iter().sum::<f64>() / radii.len() as f64;
                    let radial_error = radii.iter().map(|r| (r - radius).abs()).fold(0.0_f64, f64::max);
                    let center_error = (cx - hole.center[0]).hypot(cy - hole.center[1]);
                    let diameter_error = (2.0 * radius - hole.diameter).abs();
                    if center_error <= 0.15 && diameter_error <= 0.25 && radial_error <= 0.2
                        && selected.is_none_or(|(_,score)| center_error + diameter_error < score)
                    {
                        selected = Some((ring, center_error + diameter_error));
                    }
                }
                if let Some((ring, _)) = selected {
                    let points = ring.iter().map(|p| (40.0 + p[0], 420.0 - top_y + p[1])).collect::<Vec<_>>();
                    append_dxf_polyline(&mut dxf, "EDGES_TOP", &points);
                    let mut path = String::new();
                    for (i, p) in ring.iter().enumerate() {
                        path.push_str(&format!("{}{:.3},{:.3}", if i == 0 { "M" } else { "L" }, 40.0 + p[0], top_y - p[1]));
                    }
                    path.push('Z');
                    svg.push_str(&format!("<path class=\"EDGES_TOP\" d=\"{path}\" fill=\"none\" stroke=\"black\"/>"));
                }
            }
        }
        for hole in holes.iter().filter(|h| h.axis == 2) {
            let mut probe = hole.center;
            probe[0] -= lo[0];
            probe[1] -= lo[1];
            let Some(bottom) = line_surface(mesh, 2, hole.center) else {
                continue;
            };
            if bottom <= lo[2] + 0.05 || bottom >= hi[2] - 0.05 {
                continue;
            }
            let r = hole.diameter / 2.0;
            let top = hi[2] - 0.1;
            for (layer, hcenter, xbase) in [("FRONT", probe[0], 40.0), ("SIDE", probe[1], 360.0)] {
                let (x0, x1) = if layer == "FRONT" {
                    (xbase + hcenter - r, xbase + hcenter + r)
                } else {
                    (xbase + hcenter - r, xbase + hcenter + r)
                };
                let y0 = 420.0 - front_y + bottom;
                let y1 = 420.0 - front_y + top;
                for x in [x0, x1] {
                    append_dxf_polyline(&mut dxf, &format!("HIDDEN_{layer}"), &[(x, y0), (x, y1)]);
                    svg.push_str(&format!("<path class=\"HIDDEN_{layer}\" stroke-dasharray=\"4,2\" d=\"M{x:.3},{:.3} L{x:.3},{:.3}\" fill=\"none\" stroke=\"black\"/>",front_y-bottom,front_y-top));
                }
                let xa = xbase + hcenter - r;
                let xb = xbase + hcenter + r;
                append_dxf_polyline(&mut dxf, &format!("HIDDEN_{layer}"), &[(xa, y0), (xb, y0)]);
                svg.push_str(&format!("<path class=\"HIDDEN_{layer}\" stroke-dasharray=\"4,2\" d=\"M{xa:.3},{:.3} L{xb:.3},{:.3}\" fill=\"none\" stroke=\"black\"/>",front_y-bottom,front_y-bottom));
            }
        }
    }
    for (i, (key, value)) in dims.iter().enumerate() {
        let label = labels.get(key).map(String::as_str).unwrap_or("");
        let ordinate_axis = ordinate
            .then(|| key.rsplit_once('_').map(|(_, a)| a))
            .flatten();
        let x = if ordinate_axis == Some("X") {
            500.0 + value
        } else {
            500.0
        };
        let y = match ordinate_axis {
            Some("X") => 292.0,
            Some("Y") => 304.0 + value,
            _ => match ordinate_axis {
                None => 300.0 + i as f64 * 12.0,
                _ => 316.0,
            },
        };
        svg.push_str(&format!(
            "<text x=\"{x}\" y=\"{y}\" data-dim=\"{key}\">{label}</text>"
        ));
        dxf.push_str(&format!("0\nTEXT\n100\nAcDbEntity\n8\nDIM_{key}\n100\nAcDbText\n10\n{x}\n20\n{y}\n40\n2.5\n1\n{label}\n"));
    }
    if ordinate {
        for (x, y) in [(40.0, 50.0), (40.0, 205.0)] {
            svg.push_str(&format!(
                "<text x=\"{x}\" y=\"{y}\" data-ordinate-origin=\"true\">0</text>"
            ));
            dxf.push_str(&format!(
                "0\nTEXT\n100\nAcDbEntity\n8\nORD\n100\nAcDbText\n10\n{x}\n20\n{y}\n40\n2.5\n1\n0\n"
            ));
        }
    }
    for (i, d) in details.iter().enumerate() {
        let (ox, oy) = match d.view.as_str() {
            "front" => (40.0, front_y),
            "top" => (40.0, top_y),
            _ => (360.0, front_y),
        };
        let (cx, cy) = (ox + d.center[0], oy - d.center[1]);
        svg.push_str(&format!("<circle class=\"DETAIL_{}\" cx=\"{cx:.3}\" cy=\"{cy:.3}\" r=\"{:.3}\" fill=\"none\" stroke=\"black\"/><text x=\"{}\" y=\"{}\">{}</text>",d.letter,d.radius,cx+d.radius+1.0,cy-d.radius-1.0,d.letter));
        dxf.push_str(&format!("0\nCIRCLE\n100\nAcDbEntity\n8\nDETAIL_{}\n100\nAcDbCircle\n10\n{cx:.4}\n20\n{cy:.4}\n30\n0\n40\n{:.4}\n",d.letter,d.radius));
        let (tx, ty) = (640.0, 100.0 + i as f64 * (2.0 * d.radius * d.scale + 12.0));
        let big = d.radius * d.scale;
        svg.push_str(&format!("<circle class=\"DETAIL_{}\" cx=\"{tx:.3}\" cy=\"{ty:.3}\" r=\"{big:.3}\" fill=\"none\" stroke=\"black\"/>",d.letter));
        dxf.push_str(&format!("0\nCIRCLE\n100\nAcDbEntity\n8\nDETAIL_{}\n100\nAcDbCircle\n10\n{tx:.4}\n20\n{ty:.4}\n30\n0\n40\n{big:.4}\n",d.letter));
        let (h, v) = match d.view.as_str() {
            "front" => (0, 2),
            "top" => (0, 1),
            _ => (1, 2),
        };
        for poly in projected(mesh, h, v).0 {
            for ring in std::iter::once(poly.exterior()).chain(poly.interiors()) {
                for edge in ring.0.windows(2) {
                    let mx = (edge[0].x + edge[1].x) / 2.0;
                    let my = (edge[0].y + edge[1].y) / 2.0;
                    if (mx - d.center[0]).hypot(my - d.center[1]) <= d.radius {
                        let (x1, y1) = (
                            tx + (edge[0].x - d.center[0]) * d.scale,
                            ty - (edge[0].y - d.center[1]) * d.scale,
                        );
                        let (x2, y2) = (
                            tx + (edge[1].x - d.center[0]) * d.scale,
                            ty - (edge[1].y - d.center[1]) * d.scale,
                        );
                        svg.push_str(&format!("<path d=\"M{x1:.3},{y1:.3} L{x2:.3},{y2:.3}\" class=\"DETAIL_{}\" fill=\"none\" stroke=\"black\"/>",d.letter));
                        dxf.push_str(&format!("0\nLWPOLYLINE\n100\nAcDbEntity\n8\nDETAIL_{}\n100\nAcDbPolyline\n90\n2\n70\n0\n10\n{x1:.4}\n20\n{y1:.4}\n10\n{x2:.4}\n20\n{y2:.4}\n",d.letter));
                    }
                }
            }
        }
        let scale = if d.scale.fract() == 0.0 {
            format!("{:.0}", d.scale)
        } else {
            d.scale.to_string()
        };
        svg.push_str(&format!(
            "<text x=\"{:.3}\" y=\"{:.3}\">DETAIL {} ({scale}:1)</text>",
            tx - big,
            ty + big + 12.0,
            d.letter
        ));
    }
    for (letter, face) in datums {
        if face.starts_with("hole") {
            continue;
        }
        let (points, svg_points) = match face.as_str() {
            "-Z" => (
                [(0.0, 0.0), (3.0, 0.0), (1.5, -2.6)],
                [(41.5, front_y), (44.5, front_y), (43.0, front_y + 2.6)],
            ),
            "+Z" => (
                [(0.0, 10.0), (3.0, 10.0), (1.5, 12.6)],
                [
                    (41.5, front_y - 10.0),
                    (44.5, front_y - 10.0),
                    (43.0, front_y - 12.6),
                ],
            ),
            "-X" => (
                [(0.0, -1.5), (0.0, 1.5), (-2.6, 0.0)],
                [
                    (40.0, front_y - 6.0),
                    (40.0, front_y - 9.0),
                    (37.4, front_y - 7.5),
                ],
            ),
            "+X" => (
                [(10.0, -1.5), (10.0, 1.5), (12.6, 0.0)],
                [
                    (50.0, front_y - 6.0),
                    (50.0, front_y - 9.0),
                    (52.6, front_y - 7.5),
                ],
            ),
            "-Y" => (
                [(0.0, 0.0), (3.0, 0.0), (1.5, -2.6)],
                [(41.5, top_y), (44.5, top_y), (43.0, top_y + 2.6)],
            ),
            _ => (
                [(0.0, 10.0), (3.0, 10.0), (1.5, 12.6)],
                [
                    (41.5, top_y - 10.0),
                    (44.5, top_y - 10.0),
                    (43.0, top_y - 12.6),
                ],
            ),
        };
        svg.push_str(&format!("<polygon class=\"DATUM_{letter}\" points=\"{:.3},{:.3} {:.3},{:.3} {:.3},{:.3}\" fill=\"#000\"/>",svg_points[0].0,svg_points[0].1,svg_points[1].0,svg_points[1].1,svg_points[2].0,svg_points[2].1));
        dxf.push_str(&format!("0\nSOLID\n100\nAcDbEntity\n8\nDATUM_{letter}\n100\nAcDbTrace\n10\n{:.4}\n20\n{:.4}\n30\n0\n11\n{:.4}\n21\n{:.4}\n31\n0\n12\n{:.4}\n22\n{:.4}\n32\n0\n13\n{:.4}\n23\n{:.4}\n33\n0\n",points[0].0,points[0].1,points[1].0,points[1].1,points[2].0,points[2].1,points[2].0,points[2].1));
        let (tx, ty) = (points[2].0 - 5.0, points[2].1 - 4.0);
        dxf.push_str(&format!("0\nLINE\n100\nAcDbEntity\n8\nDATUM_{letter}\n100\nAcDbLine\n10\n{:.4}\n20\n{:.4}\n30\n0\n11\n{tx:.4}\n21\n{ty:.4}\n31\n0\n0\nTEXT\n100\nAcDbEntity\n8\nDATUM_{letter}\n100\nAcDbText\n10\n{tx:.4}\n20\n{ty:.4}\n40\n2.5\n1\nDATUM {letter}\n",points[2].0,points[2].1));
    }
    for (i, g) in gdt.iter().enumerate() {
        let class = match g.symbol.as_str() {
            "flatness" => "FLATNESS",
            "straightness" => "STRAIGHTNESS",
            "circularity" => "CIRCULARITY",
            "cylindricity" => "CYLINDRICITY",
            "perpendicularity" => "PERPENDICULARITY",
            "parallelism" => "PARALLELISM",
            "angularity" => "ANGULARITY",
            "position" => "POSITION",
            "circular_runout" => "CIRCULAR RUNOUT",
            _ => "TOTAL RUNOUT",
        };
        let tol_text = format!("{:.3}", g.tol)
            .trim_end_matches('0')
            .trim_end_matches('.')
            .to_owned();
        let mut text = format!("{class} | {}{tol_text}", if g.diameter { "Ø" } else { "" });
        for datum in &g.datums {
            text.push_str(&format!(" | {datum}"));
        }
        let y = 24.0 + i as f64 * 14.0;
        let x = 500.0;
        let width = (text.chars().count() as f64 * 2.0).max(28.0);
        svg.push_str(&format!("<rect class=\"GDT\" x=\"{x}\" y=\"{}\" width=\"{width}\" height=\"8\" fill=\"none\" stroke=\"black\"/><text x=\"{}\" y=\"{}\">{text}</text>",y-6.0,x+1.0,y));
        dxf.push_str(&format!("0\nLWPOLYLINE\n100\nAcDbEntity\n8\nGDT\n100\nAcDbPolyline\n90\n4\n70\n1\n10\n{x}\n20\n{:.3}\n10\n{}\n20\n{:.3}\n10\n{}\n20\n{:.3}\n10\n{x}\n20\n{:.3}\n0\nTEXT\n100\nAcDbEntity\n8\nGDT\n100\nAcDbText\n10\n{}\n20\n{y:.3}\n40\n2.5\n1\n{text}\n",y-6.0,x+width,y-6.0,x+width,y+2.0,y+2.0,x+1.0));
        let target = mesh.metrics().bounds.map(|[lo, hi]| {
            if let Some(ix) =
                g.on.strip_prefix("hole")
                    .and_then(|s| s.parse::<usize>().ok())
                    .and_then(|n| holes.get(n.saturating_sub(1)))
            {
                let center = ix.center;
                match ix.axis {
                    2 => (
                        "TOP",
                        40.0 + center[0] + ix.diameter / 2.0,
                        420.0 - top_y + center[1],
                    ),
                    1 => (
                        "FRONT",
                        40.0 + center[0] + ix.diameter / 2.0,
                        420.0 - front_y + center[2],
                    ),
                    _ => (
                        "SIDE",
                        360.0 + center[1] + ix.diameter / 2.0,
                        420.0 - front_y + center[2],
                    ),
                }
            } else {
                match g.on.as_str() {
                    "-X" => (
                        "FRONT",
                        40.0 + lo[0],
                        420.0 - front_y + (lo[2] + hi[2]) / 2.0,
                    ),
                    "+X" => (
                        "FRONT",
                        40.0 + hi[0],
                        420.0 - front_y + (lo[2] + hi[2]) / 2.0,
                    ),
                    "-Y" => ("TOP", 40.0 + (lo[0] + hi[0]) / 2.0, 420.0 - top_y + lo[1]),
                    "+Y" => ("TOP", 40.0 + (lo[0] + hi[0]) / 2.0, 420.0 - top_y + hi[1]),
                    "+Z" => (
                        "FRONT",
                        40.0 + (lo[0] + hi[0]) / 2.0,
                        420.0 - front_y + hi[2],
                    ),
                    _ => (
                        "FRONT",
                        40.0 + (lo[0] + hi[0]) / 2.0,
                        420.0 - front_y + lo[2],
                    ),
                }
            }
        });
        if let Some((_, tx, ty)) = target {
            dxf.push_str(&format!("0\nLINE\n100\nAcDbEntity\n8\nLEADER_{}\n100\nAcDbLine\n10\n{x}\n20\n{y}\n30\n0\n11\n{tx:.4}\n21\n{ty:.4}\n31\n0\n",i+1));
        }
    }
    for (name, axis, at) in sections {
        let mut origin = [0.0; 3];
        origin[*axis] = *at;
        let mut normal = [0.0; 3];
        normal[*axis] = 1.0;
        if let Some(section) = mesh.section(origin, normal) {
            let (h, v) = match axis {
                0 => (1, 2),
                1 => (0, 2),
                _ => (0, 1),
            };
            let rings = section
                .closed
                .iter()
                .filter(|r| r.len() >= 4)
                .collect::<Vec<_>>();
            if !rings.is_empty() {
                svg.push_str(&format!(
                    "<g fill=\"#ddd\" fill-rule=\"evenodd\" stroke=\"black\" stroke-width=\"1.2\">"
                ));
                let mut section_path = String::new();
                for ring in rings.iter() {
                    let mut path = String::new();
                    for (i, p) in ring.iter().enumerate() {
                        let (x, y) = (520.0 + p[h], 205.0 - p[v]);
                        path.push_str(&format!("{}{x:.3},{y:.3}", if i == 0 { "M" } else { "L" }));
                    }
                    path.push('Z');
                    section_path.push_str(&path);
                    dxf.push_str(&format!("0\nLWPOLYLINE\n100\nAcDbEntity\n8\nSECTION_{name}\n100\nAcDbPolyline\n90\n{}\n70\n1\n",ring.len()));
                    for p in ring.iter() {
                        dxf.push_str(&format!(
                            "10\n{:.4}\n20\n{:.4}\n",
                            520.0 + p[h],
                            205.0 - p[v]
                        ));
                    }
                }
                svg.push_str(&format!("<path d=\"{section_path}\"/></g>"));
                let min_sum = rings
                    .iter()
                    .flat_map(|r| r.iter().map(|p| p[h] + p[v]))
                    .fold(f64::INFINITY, f64::min);
                let max_sum = rings
                    .iter()
                    .flat_map(|r| r.iter().map(|p| p[h] + p[v]))
                    .fold(f64::NEG_INFINITY, f64::max);
                let mut c = min_sum;
                while c <= max_sum {
                    let mut xs = Vec::new();
                    for ring in &rings {
                        for edge in ring.windows(2) {
                            let a = edge[0][h] + edge[0][v] - c;
                            let b = edge[1][h] + edge[1][v] - c;
                            if (a < 0.0 && b >= 0.0) || (b < 0.0 && a >= 0.0) {
                                let t = a / (a - b);
                                xs.push(edge[0][h] + t * (edge[1][h] - edge[0][h]));
                            }
                        }
                    }
                    xs.sort_by(f64::total_cmp);
                    for pair in xs.chunks_exact(2) {
                        let x0 = pair[0];
                        let x1 = pair[1];
                        let y0 = c - x0;
                        let y1 = c - x1;
                        svg.push_str(&format!("<path d=\"M{:.3},{:.3} L{:.3},{:.3}\" stroke=\"#555\" stroke-width=\"0.5\"/>",520.0+x0,205.0-y0,520.0+x1,205.0-y1));
                        dxf.push_str(&format!("0\nLINE\n100\nAcDbEntity\n8\nHATCH_{name}\n100\nAcDbLine\n10\n{:.4}\n20\n{:.4}\n30\n0\n11\n{:.4}\n21\n{:.4}\n31\n0\n",520.0+x0,205.0-y0,520.0+x1,205.0-y1));
                    }
                    c += 2.0_f64.sqrt() * 2.0;
                }
                svg.push_str(&format!(
                    "<text x=\"520\" y=\"{}\">SECTION {name}-{name}</text>",
                    205.0 + 12.0
                ));
            } else {
                unsupported_section_label(&mut svg, name);
            }
        } else {
            unsupported_section_label(&mut svg, name);
        }
        let Some([lo, hi]) = mesh.metrics().bounds else {
            continue;
        };
        let (sx, sy, ex, ey, dx, dy) = match axis {
            1 => (
                40.0 + lo[0],
                420.0 - top_y + *at,
                40.0 + hi[0],
                420.0 - top_y + *at,
                0.0,
                2.0,
            ),
            0 => (
                40.0 + *at,
                420.0 - top_y + lo[1],
                40.0 + *at,
                420.0 - top_y + hi[1],
                if third { -2.0 } else { 2.0 },
                0.0,
            ),
            _ => (
                40.0 + lo[0],
                420.0 - top_y + lo[1],
                40.0 + hi[0],
                420.0 - top_y + lo[1],
                0.0,
                -2.0,
            ),
        };
        let (svg_sy, svg_ey) = (420.0 - sy, 420.0 - ey);
        svg.push_str(&format!("<path d=\"M{sx},{svg_sy} L{ex},{svg_ey}\" class=\"CUT_{name}\" stroke=\"black\"/><text x=\"{sx}\" y=\"{}\">{name}</text><text x=\"{ex}\" y=\"{}\">{name}</text>",svg_sy-3.0,svg_ey-3.0));
        dxf.push_str(&format!("0\nLINE\n100\nAcDbEntity\n8\nCUT_{name}\n100\nAcDbLine\n10\n{sx}\n20\n{sy}\n30\n0\n11\n{ex}\n21\n{ey}\n31\n0\n"));
        for (x, y) in [(sx, sy), (ex, ey)] {
            dxf.push_str(&format!("0\nLINE\n100\nAcDbEntity\n8\nARROW_{name}\n100\nAcDbLine\n10\n{x}\n20\n{y}\n30\n0\n11\n{}\n21\n{}\n31\n0\n",x+dx,y+dy));
            dxf.push_str(&format!("0\nTEXT\n100\nAcDbEntity\n8\nCUT_{name}\n100\nAcDbText\n10\n{x}\n20\n{}\n40\n2.5\n1\n{name}\n",y-3.0));
        }
        dxf.push_str(&format!("0\nTEXT\n100\nAcDbEntity\n8\nNOTE\n100\nAcDbText\n10\n520\n20\n{}\n40\n2.5\n1\nSECTION {name}-{name}\n",205.0+12.0));
    }
    let projection = if third { "THIRD ANGLE" } else { "FIRST ANGLE" };
    let standard_label = if standard == "ASME" {
        "ASME Y14.5-2018"
    } else {
        "ISO 5456-2"
    };
    svg.push_str(&format!("<text x=\"500\" y=\"370\">{part} | {material} | 1:1 | mm | {projection} | {standard_label} | {general_tolerance}</text></svg>"));
    dxf.push_str(&format!("0\nTEXT\n100\nAcDbEntity\n8\nTITLE\n100\nAcDbText\n10\n10\n20\n0\n40\n2.5\n1\n{part} | {material} | 1:1 | mm | {projection} | {standard_label} | {general_tolerance}\n"));
    let (x0, y0, x1, y1) = (550.0, 0.0, 570.0, 10.0);
    dxf.push_str(&format!("0\nLWPOLYLINE\n100\nAcDbEntity\n8\nTITLE\n100\nAcDbPolyline\n90\n5\n70\n1\n10\n{x0}\n20\n3\n10\n{x1}\n20\n{y0}\n10\n{x1}\n20\n{y1}\n10\n{x0}\n20\n7\n10\n{x0}\n20\n3\n"));
    let circle_x = if third { 530.0 } else { 590.0 };
    for radius in [4.0, 2.0] {
        dxf.push_str(&format!("0\nCIRCLE\n100\nAcDbEntity\n8\nTITLE\n100\nAcDbCircle\n10\n{circle_x}\n20\n5\n30\n0\n40\n{radius}\n"));
    }
    dxf.push_str("0\nENDSEC\n0\nEOF\n");
    (svg, dxf)
}

fn unsupported_section_label(svg: &mut String, name: &str) {
    svg.push_str(&format!(
        "<text x=\"520\" y=\"220\">SECTION {name}-{name} (no cut material)</text>"
    ));
}

fn section_defs(
    spec: Option<&Value>,
    bounds: [[f64; 3]; 2],
) -> Result<Vec<(String, usize, f64)>, String> {
    let mut defs = Vec::new();
    let entries: Vec<&Value> = match spec {
        Some(s) if s.get("sections").and_then(Value::as_array).is_some() => s["sections"]
            .as_array()
            .map(|a| a.iter().collect())
            .unwrap_or_default(),
        Some(s) if s.get("section").is_some() => vec![&s["section"]],
        _ => Vec::new(),
    };
    for entry in entries {
        let name = entry.get("name").and_then(Value::as_str).unwrap_or("A");
        let axis = entry
            .get("axis")
            .and_then(Value::as_str)
            .ok_or_else(|| "section needs axis X, Y, or Z".to_owned())?;
        let k = match axis {
            "X" => 0,
            "Y" => 1,
            "Z" => 2,
            _ => return Err("section axis must be X, Y, or Z".into()),
        };
        let at = entry
            .get("at")
            .and_then(Value::as_f64)
            .ok_or_else(|| format!("section {name}: at must be a number"))?;
        if name.len() != 1 || !name.as_bytes()[0].is_ascii_uppercase() {
            return Err("section name must be one capital letter".into());
        }
        if defs.iter().any(|d: &(String, usize, f64)| d.0 == name) {
            return Err(format!("two sections named {name}: use unique letters"));
        }
        if !(bounds[0][k] < at && at < bounds[1][k]) {
            return Err(format!("section {name}: {axis} = {at} is outside the part"));
        }
        defs.push((name.to_owned(), k, at));
    }
    Ok(defs)
}

fn measure_sections(
    mesh: &scad_mesh::Mesh,
    defs: &[(String, usize, f64)],
) -> Result<Vec<(String, f64)>, String> {
    let mut out = Vec::new();
    for (name, axis, at) in defs {
        let mut origin = [0.0; 3];
        origin[*axis] = *at;
        let mut normal = [0.0; 3];
        normal[*axis] = 1.0;
        let Some(section) = mesh.section(origin, normal) else {
            return Err(format!("section {name}: cannot section mesh"));
        };
        let (h, v) = match axis {
            0 => (1, 2),
            1 => (0, 2),
            _ => (0, 1),
        };
        let rings = section
            .closed
            .iter()
            .filter(|r| r.len() >= 4)
            .collect::<Vec<_>>();
        if rings.is_empty() {
            return Err(format!(
                "section {name}: plane cuts no closed material region"
            ));
        }
        let min_h = rings
            .iter()
            .flat_map(|r| r.iter().map(|p| p[h]))
            .fold(f64::INFINITY, f64::min);
        let max_h = rings
            .iter()
            .flat_map(|r| r.iter().map(|p| p[h]))
            .fold(f64::NEG_INFINITY, f64::max);
        let min_v = rings
            .iter()
            .flat_map(|r| r.iter().map(|p| p[v]))
            .fold(f64::INFINITY, f64::min);
        let max_v = rings
            .iter()
            .flat_map(|r| r.iter().map(|p| p[v]))
            .fold(f64::NEG_INFINITY, f64::max);
        let horizontal = (min_v + max_v) / 2.0;
        let vertical = (min_h + max_h) / 2.0;
        let w = section_runs(&rings, v, horizontal, h);
        let t = section_runs(&rings, h, vertical, v);
        if w.is_empty() || t.is_empty() {
            return Err(format!("section {name}: ambiguous mid-line wall runs"));
        }
        for (i, (a, b)) in w.iter().enumerate() {
            out.push((format!("{name}_W{}", i + 1), b - a));
        }
        for (i, (a, b)) in t.iter().enumerate() {
            out.push((format!("{name}_T{}", i + 1), b - a));
        }
    }
    Ok(out)
}

fn section_runs(
    rings: &[&Vec<[f64; 3]>],
    fixed_axis: usize,
    fixed: f64,
    value_axis: usize,
) -> Vec<(f64, f64)> {
    let mut hits = Vec::new();
    for ring in rings {
        for edge in ring.windows(2) {
            let a = edge[0][fixed_axis];
            let b = edge[1][fixed_axis];
            if (a <= fixed && b > fixed) || (b <= fixed && a > fixed) {
                let t = (fixed - a) / (b - a);
                hits.push(edge[0][value_axis] + t * (edge[1][value_axis] - edge[0][value_axis]));
            }
        }
    }
    hits.sort_by(f64::total_cmp);
    hits.chunks_exact(2).map(|p| (p[0], p[1])).collect()
}

#[cfg(test)]
mod tests {
    use super::{
        HoleDecl, csv_cell, dimension_labels, gate_basic_dims, measure_hole_dimensions,
        rendered_dimensions, run,
    };
    use scad_core::Verdict;
    use std::{
        fs,
        path::PathBuf,
        time::{SystemTime, UNIX_EPOCH},
    };

    #[test]
    fn csv_escapes_cells_with_quotes_and_commas() {
        assert_eq!(csv_cell("a,\"b\""), "\"a,\"\"b\"\"\"");
    }

    #[test]
    fn drawing_tolerances_format_numeric_and_iso286_annotations() {
        let measured = vec![("X".to_owned(), 60.0), ("H1_D".to_owned(), 8.0)];
        let spec = serde_json::json!({"tolerances":{"X":[-0.1,0.1],"H1_D":"H7"}});
        let labels = dimension_labels(Some(&spec), &measured).unwrap_or_default();
        assert_eq!(
            labels.get("X").map(String::as_str),
            Some("60.00 +0.100/-0.100")
        );
        assert_eq!(
            labels.get("H1_D").map(String::as_str),
            Some("Ø8.00 H7 +0.015/+0.000")
        );
    }

    #[test]
    fn drawing_tolerance_readback_detects_a_hand_edited_svg_or_dxf_label() {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        let root =
            std::env::temp_dir().join(format!("scad-drawing-tol-{}-{nonce}", std::process::id()));
        let svg = root.join("p.svg");
        let dxf = root.join("p.dxf");
        assert!(fs::create_dir_all(&root).is_ok());
        let expected = vec![("X".to_owned(), 60.0)];
        let labels =
            std::collections::BTreeMap::from([("X".to_owned(), "60.00 +0.100/-0.100".to_owned())]);
        assert!(
            fs::write(
                &svg,
                "<svg><text data-dim=\"X\">60.00 +0.100/-0.100</text></svg>"
            )
            .is_ok()
        );
        assert!(fs::write(&dxf, "0\nTEXT\n8\nDIM_X\n1\n60.00 +0.100/-0.100\n").is_ok());
        let good = gate_basic_dims(&svg, &dxf, &expected, &labels, 0.05);
        assert!(good.is_ok_and(|(_, failed, _)| !failed));
        assert!(
            fs::write(
                &svg,
                "<svg><text data-dim=\"X\">60.00 +0.100/-0.200</text></svg>"
            )
            .is_ok()
        );
        let edited = gate_basic_dims(&svg, &dxf, &expected, &labels, 0.05);
        assert!(edited.is_ok_and(|(_, failed, _)| failed));
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn ordinate_dimensions_group_equal_coordinates_once() {
        let measured = vec![
            ("H1_X".into(), 20.0),
            ("H2_X".into(), 40.0),
            ("H3_X".into(), 40.0),
            ("H1_Y".into(), 15.0),
            ("H2_Y".into(), 15.0),
            ("H3_Y".into(), 30.0),
            ("H1_D".into(), 8.0),
        ];
        let spec = serde_json::json!({"hole_dims":"ordinate"});
        let holes = vec![
            HoleDecl {
                center: [0.0, 0.0, 0.0],
                axis: 2,
                diameter: 8.0
            };
            3
        ];
        let got = rendered_dimensions(Some(&spec), &measured, &holes);
        let keys = got.iter().map(|(k, _)| k.as_str()).collect::<Vec<_>>();
        assert!(keys.contains(&"H2_X+H3_X"));
        assert!(keys.contains(&"H1_Y+H2_Y"));
        assert!(!keys.contains(&"H2_X"));
        assert!(keys.contains(&"H1_D"));
    }

    #[test]
    fn circular_hole_dimensions_are_measured_from_mesh_section() {
        let mut mesh = scad_mesh::Mesh::default();
        let n = 64usize;
        for i in 0..n {
            let a = std::f64::consts::TAU * i as f64 / n as f64;
            let b = std::f64::consts::TAU * (i + 1) as f64 / n as f64;
            let base = mesh.vertices.len() as u32;
            mesh.vertices.extend([
                [20.0 + 4.0 * a.cos(), 15.0 + 4.0 * a.sin(), 0.0],
                [20.0 + 4.0 * b.cos(), 15.0 + 4.0 * b.sin(), 0.0],
                [20.0 + 4.0 * a.cos(), 15.0 + 4.0 * a.sin(), 10.0],
                [20.0 + 4.0 * b.cos(), 15.0 + 4.0 * b.sin(), 10.0],
            ]);
            mesh.faces
                .extend([[base, base + 1, base + 2], [base + 1, base + 3, base + 2]]);
        }
        let hole = HoleDecl {
            center: [20.0, 15.0, 5.0],
            axis: 2,
            diameter: 8.0,
        };
        let (dims, unsupported) = measure_hole_dimensions(&mesh, &[hole], [0.0, 0.0, 0.0]);
        assert!(!unsupported, "{dims:?}");
        assert!(
            dims.iter()
                .any(|(k, v)| k == "H1_D" && (*v - 8.0).abs() < 0.02),
            "{dims:?}"
        );
        assert!(
            dims.iter()
                .any(|(k, v)| k == "H1_X" && (*v - 20.0).abs() < 0.02),
            "{dims:?}"
        );
        assert!(
            dims.iter()
                .any(|(k, v)| k == "H1_Y" && (*v - 15.0).abs() < 0.02),
            "{dims:?}"
        );
    }

    #[test]
    fn bom_counts_instances_and_keeps_purchased_mass_declared() {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        let root =
            std::env::temp_dir().join(format!("scad-drawing-bom-{}-{nonce}", std::process::id()));
        let project = root.join("project");
        let build = root.join("build");
        let setup = (|| -> std::io::Result<()> {
            fs::create_dir_all(project.join("parts"))?;
            fs::create_dir_all(&build)?;
            fs::write(
                project.join("layout.scad"),
                "LAYOUT = [\n [\"plate\", [0,0,0]],\n [\"plate\", [1,0,0]],\n];\n",
            )?;
            fs::write(
                project.join("parts/plate.scad"),
                "// EXPECTED_MASS: 1g @ 7.85 g/cm3\n",
            )?;
            fs::write(
                project.join("fasteners.json"),
                r#"{"fasteners":[{"spec":"socket head","d":3,"length":8,"name":"screw_a"},{"spec":"socket head","d":3,"length":8,"name":"screw_b"}],"purchased":{"bearing":{"designation":"608-2Z","qty":2,"mass_g":12}}}"#,
            )?;
            fs::write(
                build.join("plate.stl"),
                "solid tetra\n facet normal 0 0 -1\n  outer loop\n   vertex 0 0 0\n   vertex 0 1 0\n   vertex 1 0 0\n  endloop\n endfacet\n facet normal 0 -1 0\n  outer loop\n   vertex 0 0 0\n   vertex 1 0 0\n   vertex 0 0 1\n  endloop\n endfacet\n facet normal -1 0 0\n  outer loop\n   vertex 0 0 0\n   vertex 0 0 1\n   vertex 0 1 0\n  endloop\n endfacet\n facet normal 1 1 1\n  outer loop\n   vertex 1 0 0\n   vertex 0 1 0\n   vertex 0 0 1\n  endloop\n endfacet\nendsolid tetra\n",
            )?;
            Ok(())
        })();
        assert!(setup.is_ok());
        let declaration: PathBuf = project.join("drawing.json");
        fs::write(&declaration, r#"{"parts":{"plate":{"material":"PLA"}},"purchased":{"bearing":{"designation":"608-2Z","qty":2,"mass_g":12}}}"#).unwrap_or_else(|e| panic!("fixture write: {e}"));
        let result = run(&project, &declaration, &build, None, true);
        assert_eq!(result.verdict, Verdict::Pass, "{:?}", result.lines);
        let csv = fs::read_to_string(build.join("drawings/bom.csv"))
            .unwrap_or_else(|e| panic!("BOM output: {e}"));
        assert!(csv.contains("plate,2,PLA,0.2,0.00,part"), "{csv}");
        assert!(
            csv.contains("M3x8,2,,,,\"fastener socket head (screw_a, screw_b)\""),
            "{csv}"
        );
        assert!(
            csv.contains("608-2Z,2,,,12.00,purchased (bearing)"),
            "{csv}"
        );
        let _ = fs::remove_dir_all(root);
    }
}
