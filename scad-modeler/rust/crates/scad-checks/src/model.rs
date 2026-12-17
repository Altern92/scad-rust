//! Builds the engineering model (`scad_core::model`) of a project directory: parts, positioned
//! instances and the declarations that name them. JSON formats are read as they are.
use scad_core::model::{
    Body, BodyId, Feature, FeatureGeometry, FeatureId, FeatureKind, FeatureOrigin, Instance,
    InstanceId, Joint, JointId, Model, Part, PartId, Scenario, ScenarioId, ScenarioKind,
};
use scad_mesh::Mesh;
use scad_mesh::boolean::{PreparedSolid, symmetric_difference_volume};
use serde_json::Value;
use std::fs;
use std::path::{Path, PathBuf};

#[cfg(test)]
thread_local! {
    static BUILD_COUNT: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

fn files(dir: &Path, extension: &str) -> Vec<PathBuf> {
    let mut files: Vec<_> = fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| {
            path.extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case(extension))
        })
        .collect();
    files.sort();
    files
}

fn stem(path: &Path) -> String {
    path.file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// Parts (`parts/*.scad`) and instances: the given positioned STL paths (used as they are),
/// else `build/positioned/*.stl`. No declaration is read, so this cannot fail.
pub fn instances(project: &Path, positioned: Option<&[PathBuf]>) -> Model {
    #[cfg(test)]
    BUILD_COUNT.with(|count| count.set(count.get() + 1));
    let mut model = Model {
        parts: files(&project.join("parts"), "scad")
            .into_iter()
            .map(|scad| Part {
                id: PartId(stem(&scad)),
                scad,
                material: None,
            })
            .collect(),
        ..Model::default()
    };
    let stls = positioned.map_or_else(
        || files(&project.join("build/positioned"), "stl"),
        <[PathBuf]>::to_vec,
    );
    for stl in stls {
        let id = stem(&stl);
        let part = model.resolve_part(&id).ok().map(|p| p.id.clone());
        model.instances.push(Instance {
            id: InstanceId(id),
            part,
            stl,
        });
    }
    model
}

/// Refresh positioned instances after validate renders them, without rebuilding part identity.
pub(crate) fn set_positioned(model: &mut Model, positioned: &[PathBuf]) {
    model.instances.clear();
    for stl in positioned {
        let id = InstanceId(stem(stl));
        let part = model.resolve_part(&id.0).ok().map(|part| part.id.clone());
        model.instances.push(Instance {
            id,
            part,
            stl: stl.clone(),
        });
    }
}

/// Use the shared model for ambiguity detection when it knows a part, while preserving
/// checker-specific legacy lookup for names outside the model's assembly inventory.
pub(crate) fn resolve_part_or_name(
    model: &Model,
    name: &str,
) -> Result<String, scad_core::model::ResolveError> {
    match model.resolve_part(name) {
        Ok(part) => Ok(part.id.0.clone()),
        Err(scad_core::model::ResolveError::Missing(_)) => Ok(name.to_owned()),
        Err(error) => Err(error),
    }
}

#[cfg(test)]
pub(crate) fn reset_build_count() {
    BUILD_COUNT.with(|count| count.set(0));
}

#[cfg(test)]
pub(crate) fn build_count() -> usize {
    BUILD_COUNT.with(std::cell::Cell::get)
}

#[cfg(test)]
mod build_count_tests {
    use super::*;

    #[test]
    fn full_validate_builds_engineering_model_once() {
        if !super::tests::openscad_available() {
            return;
        }
        let source = Path::new(env!("CARGO_MANIFEST_DIR"))
            .ancestors()
            .nth(4)
            .unwrap()
            .join("scad-modeler/examples/minimal_fit");
        let root = std::env::temp_dir().join(format!("validate-model-once-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("parts")).unwrap();
        for name in [
            "assembly.scad",
            "behavior.json",
            "joints.json",
            "params.scad",
        ] {
            fs::copy(source.join(name), root.join(name)).unwrap();
        }
        for name in ["peg.scad", "hole.scad"] {
            fs::copy(
                source.join("parts").join(name),
                root.join("parts").join(name),
            )
            .unwrap();
        }
        reset_build_count();
        let outcome = crate::validate::run(&root, None);
        assert_eq!(build_count(), 1);
        assert!(
            outcome
                .lines
                .iter()
                .any(|line| line.contains("CHECK_RESULT fits=PASS")),
            "validate did not use the refreshed shared model for fits: {outcome:?}"
        );
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn one_model_build_is_shared_without_checker_rebuilds() {
        let root = std::env::temp_dir().join(format!("model-once-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("parts")).unwrap();
        fs::write(root.join("parts/Arm.scad"), "cube(1);").unwrap();
        reset_build_count();
        let model = instances(&root, None);
        assert_eq!(build_count(), 1);
        assert_eq!(model.resolve_part("Arm").unwrap().id.0, "Arm");
        let _ = crate::behavior::run(&root, Path::new("missing-behavior.json"), &model, &[]);
        let _ = crate::drawing::run_with_artifacts(
            &root,
            Path::new("drawing.json"),
            &root.join("build"),
            &[],
            &model,
        );
        let _ = crate::dynamics::run_with_artifacts(
            &root,
            Path::new("build"),
            Path::new("dynamics.json"),
            &model,
            None,
        );
        assert_eq!(build_count(), 1);
        let _ = fs::remove_dir_all(root);
    }
}

fn declaration(project: &Path, name: &str) -> Result<Value, String> {
    let path = project.join(name);
    if !path.is_file() {
        return Ok(Value::Null);
    }
    let text = fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    serde_json::from_str(&text).map_err(|e| format!("{}: {e}", path.display()))
}

/// `key` of an object, or the whole value when it is already a list.
fn rows<'a>(value: &'a Value, key: &str) -> &'a [Value] {
    value
        .get(key)
        .unwrap_or(value)
        .as_array()
        .map_or(&[], Vec::as_slice)
}

/// Shared declaration keys: check_limits writes these into limits.lock and the model uses them
/// as IDs, so both must stay byte-identical. A missing or non-string name prints as `None`.
fn name_or_none(entry: &Value, key: &str) -> String {
    entry
        .get(key)
        .and_then(Value::as_str)
        .unwrap_or("None")
        .to_owned()
}

/// `joints.json contacts[a|b]` (non-string names print empty).
pub fn contact_key(pair: &[Value]) -> String {
    let names: Vec<&str> = pair.iter().map(|v| v.as_str().unwrap_or("")).collect();
    format!("joints.json contacts[{}]", names.join("|"))
}

/// The check-fits record ID of a contact: pair sorted, singular `contact` (the check_limits flag
/// key spelling). Requirement coverage selects fits records by this ID, so both use this function.
pub fn fits_record_id(a: &str, b: &str) -> String {
    let mut pair = [a, b];
    pair.sort_unstable();
    format!("joints.json contact[{}|{}]", pair[0], pair[1])
}

/// `joints.json motion[id]`.
pub fn motion_key(motion: &Value) -> String {
    format!("joints.json motion[{}]", name_or_none(motion, "id"))
}

/// `<file> cases[name]`, e.g. `loads.json cases[c1]`.
pub fn case_key(file: &str, case: &Value) -> String {
    format!("{file} cases[{}]", name_or_none(case, "name"))
}

fn text(value: &Value) -> String {
    value
        .as_str()
        .map_or_else(|| value.to_string(), str::to_owned)
}

/// Render the source part without its assembly placement. `build/positioned` meshes are in
/// world coordinates, while feature ids and declarations are part local.
fn local_feature_mesh(part: &Part) -> Option<Mesh> {
    local_feature_mesh_with(
        part,
        crate::process::openscad(),
        crate::process::render_timeout(),
    )
}

fn local_feature_mesh_with(
    part: &Part,
    openscad: PathBuf,
    timeout: std::time::Duration,
) -> Option<Mesh> {
    // Unique per call: parallel imports of same-named parts in one process must not share a file.
    let output = std::env::temp_dir().join(format!(
        "scad-feature-{}-{}-{}.stl",
        std::process::id(),
        part.id.0,
        scad_core::unique_suffix()
    ));
    let result = crate::process::run_with_timeout(
        std::process::Command::new(openscad).args(["-o", output.to_str()?, part.scad.to_str()?]),
        timeout,
    )
    .ok()?;
    if result.truncated {
        let _ = fs::remove_file(output);
        return None;
    }
    let mesh = result
        .status
        .success()
        .then(|| scad_mesh::load(&output).ok())
        .flatten();
    let _ = fs::remove_file(output);
    mesh
}

/// The whole model: [`instances`] plus joints, bodies, scenarios and the `dangling` names in
/// joints/relations/loads/fasteners. A declaration that is not valid JSON is a usage error.
pub fn import(project: &Path, positioned: Option<&[PathBuf]>) -> Result<Model, String> {
    let mut model = instances(project, positioned);
    let drawing = declaration(project, "drawing.json")?;
    if let Some(parts) = drawing.get("parts").and_then(Value::as_object) {
        for (part_name, spec) in parts {
            let Ok(part) = model.resolve_part(part_name) else {
                eprintln!(
                    "WARNING: drawing.json part '{part_name}' has no matching .scad; skipping its datums"
                );
                continue;
            };
            let part = part.id.clone();
            if let Some(datums) = spec.get("datums").and_then(Value::as_object) {
                for (name, reference) in datums {
                    let reference = reference.as_str().ok_or_else(|| {
                        format!("drawing.json datum {name} must name a face or hole")
                    })?;
                    push_feature(
                        &mut model,
                        Feature {
                            id: FeatureId(format!("{}:datum:{name}", part.0)),
                            part: part.clone(),
                            body: None,
                            kind: FeatureKind::Datum,
                            geometry: FeatureGeometry::Datum {
                                name: name.clone(),
                                reference: reference.to_owned(),
                            },
                            discovered_geometry: None,
                            origin: FeatureOrigin::Declared,
                            origins: vec![FeatureOrigin::Declared],
                        },
                    )?;
                }
            }
        }
    }
    for extension in ["step", "stp"] {
        for step in files(&project.join("parts"), extension) {
            let Some(name) = step.file_stem().and_then(|stem| stem.to_str()) else {
                continue;
            };
            let Ok(part) = model.resolve_part(name) else {
                continue;
            };
            let part = part.id.clone();
            let parsed = match crate::pmi::read(&step) {
                Ok(parsed) => parsed,
                Err(error) => {
                    eprintln!(
                        "WARNING: could not read STEP PMI {}: {error}; skipping imported features",
                        step.display()
                    );
                    continue;
                }
            };
            let mut labels = std::collections::BTreeSet::new();
            for name in parsed.datum_names() {
                if !labels.insert(name.clone()) {
                    eprintln!(
                        "WARNING: STEP {} repeats datum label '{name}'; ignoring duplicate",
                        step.display()
                    );
                    continue;
                }
                let id = FeatureId(format!("{}:datum:{name}", part.0));
                if model
                    .features
                    .iter()
                    .any(|feature| feature.id == id && feature.origin == FeatureOrigin::Imported)
                {
                    eprintln!(
                        "WARNING: duplicate STEP datum label '{name}' for part '{}'; ignoring duplicate",
                        part.0
                    );
                    continue;
                }
                push_feature(
                    &mut model,
                    Feature {
                        id,
                        part: part.clone(),
                        body: None,
                        kind: FeatureKind::Datum,
                        geometry: FeatureGeometry::Datum {
                            name,
                            reference: format!(
                                "{} PMI",
                                step.file_name().unwrap_or_default().to_string_lossy()
                            ),
                        },
                        discovered_geometry: None,
                        origin: FeatureOrigin::Imported,
                        origins: vec![FeatureOrigin::Imported],
                    },
                )?;
            }
        }
    }
    let parts = model.parts.clone();
    for part in &parts {
        let source = fs::read_to_string(&part.scad)
            .map_err(|error| format!("{}: {error}", part.scad.display()))?;
        for (line_no, line) in source.lines().enumerate() {
            if let Some(captures) = crate::check_features::DECLARATION.captures(line)
                && let Some(hole) = crate::check_features::Hole::parse(captures, line_no + 1)
            {
                let mut direction = [0.0; 3];
                direction[hole.axis] = 1.0;
                let geometry = FeatureGeometry::Hole {
                    axis_point: hole.xyz,
                    axis_direction: direction,
                    diameter_mm: hole.diameter,
                    depth_mm: hole.depth.unwrap_or(0.0),
                    through: false,
                };
                let id = Feature::geometric_id(&part.id, FeatureKind::Hole, &geometry);
                push_feature(
                    &mut model,
                    Feature {
                        id,
                        part: part.id.clone(),
                        body: None,
                        kind: FeatureKind::Hole,
                        geometry,
                        discovered_geometry: None,
                        origin: FeatureOrigin::Declared,
                        origins: vec![FeatureOrigin::Declared],
                    },
                )?;
            }
        }
    }
    let joints = declaration(project, "joints.json")?;
    for contact in rows(&joints, "contacts") {
        let Some(pair) = contact.get("pair").and_then(Value::as_array) else {
            continue;
        };
        let Ok([a, b]) = <&[Value; 2]>::try_from(pair.as_slice()) else {
            continue;
        };
        let id = contact_key(pair);
        let (a, b) = (text(a), text(b));
        model.check_name(id.clone(), &a);
        model.check_name(id.clone(), &b);
        model.joints.push(Joint {
            id: JointId(id),
            a,
            b,
            source: "joints.json".into(),
            raw: contact.clone(),
        });
    }
    if joints.is_object() {
        for motion in rows(&joints, "motion") {
            let id = motion_key(motion);
            model.scenarios.push(Scenario {
                id: ScenarioId(id),
                kind: ScenarioKind::Motion,
                raw: motion.clone(),
            });
        }
    }
    let behavior = declaration(project, "behavior.json")?;
    if let Some(bodies) = behavior.get("bodies").and_then(Value::as_object) {
        for name in bodies.keys() {
            let instances = model
                .resolve(name)
                .map(|i| i.id.clone())
                .into_iter()
                .collect();
            model.bodies.push(Body {
                id: BodyId(name.clone()),
                instances,
            });
        }
    }
    for (file, kind) in [
        ("loads.json", ScenarioKind::Load),
        ("metal_loads.json", ScenarioKind::Metal),
    ] {
        let loads = declaration(project, file)?;
        for case in rows(&loads, "cases") {
            let id = case_key(file, case);
            if let Some(part) = case.get("part").and_then(Value::as_str) {
                model.check_name(format!("{id}.part"), part);
            }
            model.scenarios.push(Scenario {
                id: ScenarioId(id),
                kind,
                raw: case.clone(),
            });
        }
    }
    let relations = declaration(project, "relations.json")?;
    for (i, relation) in rows(&relations, "relations").iter().enumerate() {
        for part in relation
            .get("parts")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
        {
            model.check_name(format!("relations.json relations[{i}].parts"), part);
        }
    }
    let fasteners = declaration(project, "fasteners.json")?;
    for (i, fastener) in rows(&fasteners, "fasteners").iter().enumerate() {
        if let Some(host) = fastener.get("insert_in").and_then(Value::as_str) {
            model.check_name(format!("fasteners.json [{i}].insert_in"), host);
        }
    }
    let instances = model.instances.clone();
    for instance in &instances {
        let (Some(part_id), Some(part)) = (
            &instance.part,
            model
                .parts
                .iter()
                .find(|part| Some(&part.id) == instance.part.as_ref()),
        ) else {
            continue;
        };
        // A MODE=part render is positioned by assembly.scad. Render the source file itself so
        // discovery and its stable key use the same local coordinates as declarations.
        let Some(mesh) = local_feature_mesh(part) else {
            eprintln!(
                "WARNING: could not render part {} in its local frame; skipping discovery",
                part.id.0
            );
            continue;
        };
        for (point, normal) in crate::check_relations::discovered_planar_faces(&mesh) {
            let geometry = FeatureGeometry::Plane { point, normal };
            let id = Feature::geometric_id(part_id, FeatureKind::PlanarFace, &geometry);
            push_feature(
                &mut model,
                Feature {
                    id,
                    part: part_id.clone(),
                    body: None,
                    kind: FeatureKind::PlanarFace,
                    geometry,
                    discovered_geometry: None,
                    origin: FeatureOrigin::Discovered,
                    origins: vec![FeatureOrigin::Discovered],
                },
            )?;
        }
        // Reconcile in the part's SCAD frame: axis parallel within 1 degree, axis-line
        // distance at most 0.2 mm, and diameter within max(0.1 mm, 2 percent).
        for candidate in scad_mesh::feature_discovery::discover(&mesh) {
            if candidate.kind != "hole" {
                continue;
            }
            let axis_point = candidate.axis_point;
            let geometry = FeatureGeometry::Hole {
                axis_point,
                axis_direction: candidate.axis_direction,
                diameter_mm: candidate.diameter_mm,
                depth_mm: candidate.depth_mm,
                through: candidate.through,
            };
            let id = Feature::geometric_id(part_id, FeatureKind::Hole, &geometry);
            let match_index = model.features.iter().position(|declared| {
                if declared.part != *part_id
                    || declared.kind != FeatureKind::Hole
                    || declared.origin != FeatureOrigin::Declared
                {
                    return false;
                }
                let FeatureGeometry::Hole {
                    axis_point: p,
                    axis_direction: d,
                    diameter_mm,
                    ..
                } = declared.geometry
                else {
                    return false;
                };
                let dot = d
                    .iter()
                    .zip(candidate.axis_direction)
                    .map(|(a, b)| a * b)
                    .sum::<f64>()
                    .abs()
                    .clamp(-1.0, 1.0);
                let parallel = dot.acos().to_degrees() <= 1.0;
                let offset = [
                    axis_point[0] - p[0],
                    axis_point[1] - p[1],
                    axis_point[2] - p[2],
                ];
                let cross = [
                    offset[1] * d[2] - offset[2] * d[1],
                    offset[2] * d[0] - offset[0] * d[2],
                    offset[0] * d[1] - offset[1] * d[0],
                ];
                let line_distance = cross.iter().map(|v| v * v).sum::<f64>().sqrt();
                parallel
                    && line_distance <= 0.2
                    && (diameter_mm - candidate.diameter_mm).abs()
                        <= 0.1_f64.max(diameter_mm * 0.02)
            });
            if let Some(index) = match_index {
                let declared = &mut model.features[index];
                if declared.origins.contains(&FeatureOrigin::Discovered) {
                    eprintln!(
                        "WARNING: repeated discovered hole for feature '{}'; ignoring duplicate",
                        declared.id.0
                    );
                    continue;
                }
                declared.origins.push(FeatureOrigin::Discovered);
                declared.discovered_geometry = Some(geometry.clone());
            } else {
                push_feature(
                    &mut model,
                    Feature {
                        id,
                        part: part_id.clone(),
                        body: None,
                        kind: FeatureKind::Hole,
                        geometry,
                        discovered_geometry: None,
                        origin: FeatureOrigin::Discovered,
                        origins: vec![FeatureOrigin::Discovered],
                    },
                )?;
            }
            let cylindrical = FeatureGeometry::Axis {
                point: axis_point,
                direction: candidate.axis_direction,
                radius_mm: candidate.diameter_mm / 2.0,
            };
            let cylinder_id =
                Feature::geometric_id(part_id, FeatureKind::CylindricalFace, &cylindrical);
            push_feature(
                &mut model,
                Feature {
                    id: cylinder_id,
                    part: part_id.clone(),
                    body: None,
                    kind: FeatureKind::CylindricalFace,
                    geometry: cylindrical,
                    discovered_geometry: None,
                    origin: FeatureOrigin::Discovered,
                    origins: vec![FeatureOrigin::Discovered],
                },
            )?;
        }
    }
    Ok(model)
}

fn push_feature(model: &mut Model, feature: Feature) -> Result<(), String> {
    if let Some(existing) = model
        .features
        .iter_mut()
        .find(|existing| existing.id == feature.id)
    {
        if existing.origins.contains(&feature.origin) {
            return Err(format!("duplicate feature key '{}'", feature.id.0));
        }
        existing.origins.push(feature.origin);
        if feature.origin == FeatureOrigin::Discovered {
            existing.discovered_geometry = Some(feature.geometry.clone());
        }
        if existing.origin == FeatureOrigin::Discovered && feature.origin == FeatureOrigin::Declared
        {
            existing.id = feature.id;
            existing.origin = FeatureOrigin::Declared;
            existing.geometry = feature.geometry;
        }
        return Ok(());
    }
    model.features.push(feature);
    Ok(())
}

/// Whether two meshes are the same solid.
#[derive(Clone, Debug, PartialEq)]
pub enum Geometry {
    Same,
    Different,
    /// The boolean could not run; never read as "different".
    Inconclusive(String),
}

/// Same solid when the symmetric difference is within 1e-6 of the larger volume (at least
/// 1 mm^3), the tolerance validate.rs uses for its MODE/PART tripwire.
pub fn same_geometry(a: &Mesh, b: &Mesh) -> Geometry {
    let (va, vb) = (a.metrics().volume.abs(), b.metrics().volume.abs());
    let tolerance = 1e-6 * va.max(vb).max(1.0);
    let difference = PreparedSolid::new(a).and_then(|pa| {
        let pb = PreparedSolid::new(b)?;
        symmetric_difference_volume(&pa, va, &pb, vb)
    });
    match difference {
        Ok(d) if d.abs() <= tolerance => Geometry::Same,
        Ok(_) => Geometry::Different,
        Err(error) => Geometry::Inconclusive(error.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use scad_core::model::ResolveError;

    struct Temp(PathBuf);
    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
    fn project(files: &[(&str, &str)]) -> Temp {
        let root = std::env::temp_dir().join(format!(
            "scad-model-{}-{}",
            std::process::id(),
            scad_core::unique_suffix()
        ));
        for (name, body) in files {
            let path = root.join(name);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, body).unwrap();
        }
        Temp(root)
    }

    #[cfg(unix)]
    #[test]
    fn local_feature_mesh_returns_none_when_render_times_out() {
        use std::os::unix::fs::PermissionsExt;

        let p = project(&[("parts/slow.scad", "cube(1);\n")]);
        let slow = p.0.join("slow-openscad");
        fs::write(&slow, "#!/bin/sh\nexec sleep 30\n").unwrap();
        fs::set_permissions(&slow, fs::Permissions::from_mode(0o700)).unwrap();
        let started = std::time::Instant::now();
        let part = Part {
            id: PartId("slow".into()),
            scad: p.0.join("parts/slow.scad"),
            material: None,
        };

        assert!(
            local_feature_mesh_with(&part, slow, std::time::Duration::from_millis(100)).is_none()
        );
        assert!(started.elapsed() < std::time::Duration::from_secs(3));
    }

    /// The genkit box_with_lid output (genkit.rs composite_files) after a build.
    const GENKIT: &[(&str, &str)] = &[
        ("parts/box.scad", "cube(1);\n"),
        ("parts/lid.scad", "cube(1);\n"),
        ("build/positioned/box.stl", ""),
        ("build/positioned/lid.stl", ""),
        (
            "joints.json",
            r#"{"contacts":[{"pair":["box","lid"],"joint_type":"touching","expected_interference_mm":[0.0,0.0]}]}"#,
        ),
        (
            "behavior.json",
            r#"{"bodies":{"box":{"render":[{"MODE":"part","PART":"box"}]},"lid":{"render":[{"MODE":"part","PART":"lid"}]}},"joints":[{"a":"box","b":"lid","max_gap":0.05}]}"#,
        ),
    ];

    #[test]
    fn genkit_project_imports_two_instances_one_joint_no_dangling() {
        let p = project(GENKIT);
        let m = import(&p.0, None).unwrap();
        assert_eq!(m.parts.len(), 2);
        assert_eq!(m.instances.len(), 2);
        assert_eq!(
            m.instances[0].part,
            Some(PartId("box".into())),
            "{:?}",
            m.instances
        );
        assert_eq!(m.joints.len(), 1);
        assert_eq!(m.joints[0].id.0, "joints.json contacts[box|lid]");
        assert_eq!(m.bodies.len(), 2);
        assert_eq!(m.bodies[1].instances, vec![InstanceId("lid".into())]);
        assert!(m.dangling.is_empty(), "{:?}", m.dangling);
    }

    #[test]
    fn model_ids_are_the_check_limits_keys() {
        let mut files = GENKIT.to_vec();
        files.push((
            "joints.json",
            r#"{"contacts":[{"pair":["box","lid"],"min_clearance_mm":0.1}],"motion":[{"id":"hinge","min_clearance_mm":0.2}]}"#,
        ));
        files.push((
            "loads.json",
            r#"{"cases":[{"name":"c1","part":"box","safety":2}]}"#,
        ));
        let p = project(&files);
        let m = import(&p.0, None).unwrap();
        let mut ids: Vec<String> = m.joints.iter().map(|j| j.id.0.clone()).collect();
        ids.extend(m.scenarios.iter().map(|s| s.id.0.clone()));
        let limits = crate::check_limits::inventory_keys(&p.0).unwrap();
        for id in &ids {
            assert!(
                limits.iter().any(|k| k.starts_with(&format!("{id}."))),
                "{id} not in {limits:?}"
            );
        }
        assert_eq!(ids.len(), 3);
        // Golden: the limits.lock key spellings from before the shared key functions (AC-8).
        for key in [
            "joints.json contacts[box|lid].min_clearance_mm",
            "joints.json contacts[box|lid].expected_interference_mm[lo]",
            "joints.json motion[hinge].min_clearance_mm",
            "loads.json cases[c1].safety",
        ] {
            assert!(limits.iter().any(|k| k == key), "{key} not in {limits:?}");
        }
    }

    #[test]
    fn fits_record_id_is_sorted_and_singular() {
        assert_eq!(
            fits_record_id("peg", "hole"),
            "joints.json contact[hole|peg]"
        );
        assert_eq!(
            fits_record_id("hole", "peg"),
            "joints.json contact[hole|peg]"
        );
    }

    #[test]
    fn ghost_names_are_dangling() {
        let mut files = GENKIT.to_vec();
        files.push(("loads.json", r#"{"cases":[{"name":"c1","part":"ghost"}]}"#));
        files.push((
            "relations.json",
            r#"{"relations":[{"type":"parallel","parts":["box","ghost"]}]}"#,
        ));
        files.push(("fasteners.json", r#"[{"insert":"M3","insert_in":"ghost"}]"#));
        let p = project(&files);
        let m = import(&p.0, None).unwrap();
        let sources: Vec<_> = m.dangling.iter().map(|d| d.source.as_str()).collect();
        assert_eq!(
            sources,
            [
                "loads.json cases[c1].part",
                "relations.json relations[0].parts",
                "fasteners.json [0].insert_in"
            ]
        );
        assert!(
            m.dangling
                .iter()
                .all(|d| d.name == "ghost" && d.error == ResolveError::Missing("ghost".into()))
        );
        assert_eq!(m.scenarios.len(), 1);
    }

    #[test]
    fn malformed_declaration_is_a_usage_error() {
        let mut files = GENKIT.to_vec();
        files.push(("loads.json", "{"));
        let p = project(&files);
        let err = import(&p.0, None).unwrap_err();
        assert!(err.contains("loads.json"), "{err}");
    }

    #[test]
    fn import_scopes_datums_and_reconciles_declared_with_step_pmi() {
        let p = project(&[
            ("parts/left.scad", "cube(1);"),
            ("parts/right.scad", "cube(1);"),
            (
                "parts/left.step",
                "#1=DATUM('',#9,.F.,'A');#2=DATUM('',#9,.F.,'A');",
            ),
            (
                "drawing.json",
                r#"{"parts":{"left":{"datums":{"A":"face-1"}},"right":{"datums":{"A":"face-2"}}}}"#,
            ),
        ]);
        let model = import(&p.0, None).unwrap();
        let left = model
            .features
            .iter()
            .find(|f| f.id.0 == "left:datum:A")
            .unwrap();
        assert_eq!(
            left.origins,
            [FeatureOrigin::Declared, FeatureOrigin::Imported]
        );
        assert!(model.features.iter().any(|f| f.id.0 == "right:datum:A"));
        assert_eq!(model.features.len(), 2);
    }

    #[test]
    fn import_skips_drawing_parts_without_scad_and_unparsable_step() {
        let p = project(&[
            ("parts/kept.scad", "cube(1);"),
            ("parts/kept.step", "#1=FOO("),
            (
                "drawing.json",
                r#"{"parts":{"missing":{"datums":{"A":"face"}}}}"#,
            ),
        ]);
        assert!(import(&p.0, None).unwrap().features.is_empty());
    }

    #[test]
    fn import_rejects_duplicate_declared_feature_key() {
        let p = project(&[(
            "parts/plate.scad",
            "// EXPECTED_HOLE: [1, 2, 0, Z, 4, 8]\n// EXPECTED_HOLE: [1, 2, 0, Z, 4, 8]\ncube(1);",
        )]);
        assert!(
            import(&p.0, None)
                .unwrap_err()
                .contains("duplicate feature key")
        );
    }

    #[test]
    fn declared_hole_ids_repeat_and_only_move_with_their_geometry() {
        let p = project(&[(
            "parts/plate.scad",
            "// EXPECTED_HOLE: [1, 2, 0, Z, 4, 8]\n// EXPECTED_HOLE: [8, 2, 0, Z, 4, 8]\ncube(1);\n",
        )]);
        let first = import(&p.0, None).unwrap();
        let second = import(&p.0, None).unwrap();
        assert_eq!(
            first
                .features
                .iter()
                .map(|f| f.id.clone())
                .collect::<Vec<_>>(),
            second
                .features
                .iter()
                .map(|f| f.id.clone())
                .collect::<Vec<_>>()
        );
        let moved = project(&[(
            "parts/plate.scad",
            "// EXPECTED_HOLE: [1, 2.001, 0, Z, 4, 8]\n// EXPECTED_HOLE: [8, 2, 0, Z, 4, 8]\ncube(1);\n",
        )]);
        let moved = import(&moved.0, None).unwrap();
        assert_ne!(first.features[0].id, moved.features[0].id);
        assert_eq!(first.features[1].id, moved.features[1].id);
        let subresolution = project(&[(
            "parts/plate.scad",
            "// EXPECTED_HOLE: [1, 2.0004, 0, Z, 4, 8]\n// EXPECTED_HOLE: [8, 2, 0, Z, 4, 8]\ncube(1);\n",
        )]);
        let subresolution = import(&subresolution.0, None).unwrap();
        assert_eq!(first.features[0].id, subresolution.features[0].id);
    }

    #[test]
    fn duplicate_geometric_feature_key_is_an_error() {
        let mut model = Model::default();
        let geometry = FeatureGeometry::Hole {
            axis_point: [0.0; 3],
            axis_direction: [0.0, 0.0, 1.0],
            diameter_mm: 4.0,
            depth_mm: 8.0,
            through: false,
        };
        let part = PartId("plate".into());
        let feature = Feature {
            id: Feature::geometric_id(&part, FeatureKind::Hole, &geometry),
            part: part.clone(),
            body: None,
            kind: FeatureKind::Hole,
            geometry: geometry.clone(),
            discovered_geometry: None,
            origin: FeatureOrigin::Declared,
            origins: vec![FeatureOrigin::Declared],
        };
        push_feature(&mut model, feature.clone()).unwrap();
        assert!(
            push_feature(&mut model, feature)
                .unwrap_err()
                .contains("duplicate feature key")
        );
    }

    pub(super) fn openscad_available() -> bool {
        let banner = std::process::Command::new(crate::process::openscad())
            .arg("--version")
            .output()
            .is_ok_and(|output| {
                format!(
                    "{}{}",
                    String::from_utf8_lossy(&output.stdout),
                    String::from_utf8_lossy(&output.stderr)
                )
                .contains("OpenSCAD")
            });
        assert!(
            banner || std::env::var("SCAD_TEST_REQUIRE_TOOLS").as_deref() != Ok("1"),
            "SCAD_TEST_REQUIRE_TOOLS=1 but OpenSCAD version banner was not found"
        );
        banner
    }

    #[test]
    fn mesh_import_populates_discovered_planar_face_features() {
        if !openscad_available() {
            return;
        }
        let p = project(&[("parts/plate.scad", "cube(10);\n")]);
        let stl = p.0.join("build/positioned/plate.stl");
        fs::create_dir_all(stl.parent().unwrap()).unwrap();
        scad_mesh::write_stl(&mut fs::File::create(&stl).unwrap(), &cube(10.0, 0.0)).unwrap();
        let model = import(&p.0, None).unwrap();
        let faces: Vec<_> = model
            .features
            .iter()
            .filter(|feature| feature.kind == FeatureKind::PlanarFace)
            .collect();
        assert_eq!(faces.len(), 6);
        assert!(
            faces
                .iter()
                .all(|feature| feature.origin == FeatureOrigin::Discovered)
        );
        assert!(
            faces
                .iter()
                .all(|feature| matches!(feature.geometry, FeatureGeometry::Plane { .. }))
        );
        assert_ne!(faces[0].id, faces[1].id);
    }

    #[test]
    fn mesh_discovered_ids_are_stable_across_two_real_openscad_renders() {
        if !openscad_available() {
            return;
        }
        use std::process::Command;
        let p = project(&[(
            "parts/plate.scad",
            "// EXPECTED_HOLE: [10,10,0,Z,5,10]\ndifference(){cube([20,20,10]);translate([10,10,-1])cylinder(h=12,d=5,$fn=48);}",
        )]);
        let first = p.0.join("render-one/plate.stl");
        let second = p.0.join("render-two/plate.stl");
        fs::create_dir_all(first.parent().unwrap()).unwrap();
        fs::create_dir_all(second.parent().unwrap()).unwrap();
        for output in [&first, &second] {
            let result = Command::new(crate::process::openscad())
                .args([
                    "-o",
                    output.to_str().unwrap(),
                    p.0.join("parts/plate.scad").to_str().unwrap(),
                ])
                .output()
                .expect("OpenSCAD must be available for this render stability test");
            assert!(
                result.status.success(),
                "OpenSCAD failed: {}",
                String::from_utf8_lossy(&result.stderr)
            );
        }
        let model_a = import(&p.0, Some(std::slice::from_ref(&first))).unwrap();
        let model_b = import(&p.0, Some(std::slice::from_ref(&second))).unwrap();
        let ids = |model: &Model| {
            model
                .features
                .iter()
                .map(|f| f.id.clone())
                .collect::<Vec<_>>()
        };
        assert!(
            !model_a.features.is_empty(),
            "render yielded no discovered features"
        );
        assert_eq!(ids(&model_a), ids(&model_b));
        let holes: Vec<_> = model_a
            .features
            .iter()
            .filter(|f| f.kind == FeatureKind::Hole)
            .collect();
        assert_eq!(
            holes.len(),
            1,
            "declared and discovered bore should reconcile"
        );
        assert_eq!(
            holes[0].origins,
            [FeatureOrigin::Declared, FeatureOrigin::Discovered]
        );
        let Some(FeatureGeometry::Hole {
            diameter_mm,
            depth_mm,
            through,
            ..
        }) = &holes[0].discovered_geometry
        else {
            panic!("the reconciled feature must retain its measured hole geometry");
        };
        assert!((*diameter_mm - 5.0).abs() < 0.1);
        assert!((*depth_mm - 10.0).abs() < 0.1);
        assert!(*through);
    }

    #[test]
    fn discovered_feature_ids_ignore_assembly_translation() {
        let p = project(&[("parts/plate.scad", "cube(10);")]);
        let a = p.0.join("build/positioned/plate.stl");
        fs::create_dir_all(a.parent().unwrap()).unwrap();
        scad_mesh::write_stl(&mut fs::File::create(&a).unwrap(), &cube(10.0, 0.0)).unwrap();
        let first = import(&p.0, None).unwrap();
        scad_mesh::write_stl(&mut fs::File::create(&a).unwrap(), &cube(10.0, 25.0)).unwrap();
        let moved = import(&p.0, None).unwrap();
        assert_eq!(
            first.features.iter().map(|f| &f.id).collect::<Vec<_>>(),
            moved.features.iter().map(|f| &f.id).collect::<Vec<_>>()
        );
    }

    #[test]
    fn discovered_features_use_local_frame_for_rotated_assembly_instance() {
        if !openscad_available() {
            return;
        }
        use std::process::Command;
        let p = project(&[
            (
                "parts/plate.scad",
                "difference(){cube([20,20,10]); translate([10,10,-1]) cylinder(h=12,d=5,$fn=48);}",
            ),
            (
                "assembly.scad",
                "MODE=is_undef(MODE)?\"assembly\":MODE; PART=is_undef(PART)?\"\":PART; if(MODE==\"part\" && PART==\"plate\") translate([50,0,0]) rotate([90,0,0]) import(\"build/part.stl\");",
            ),
        ]);
        // The positioned file simulates the assembly transform; import discovers by rendering
        // parts/plate.scad independently, preserving the local bore axis.
        let stl = p.0.join("build/positioned/plate.stl");
        fs::create_dir_all(stl.parent().unwrap()).unwrap();
        let part_stl = p.0.join("build/part.stl");
        let rendered = Command::new(crate::process::openscad())
            .args([
                "-o",
                part_stl.to_str().unwrap(),
                p.0.join("parts/plate.scad").to_str().unwrap(),
            ])
            .output()
            .unwrap();
        assert!(rendered.status.success());
        let positioned = Command::new(crate::process::openscad())
            .args([
                "-o",
                stl.to_str().unwrap(),
                "-D",
                "MODE=\"part\"",
                "-D",
                "PART=\"plate\"",
                p.0.join("assembly.scad").to_str().unwrap(),
            ])
            .output()
            .unwrap();
        assert!(
            positioned.status.success(),
            "{}",
            String::from_utf8_lossy(&positioned.stderr)
        );
        let model = import(&p.0, None).unwrap();
        let hole = model
            .features
            .iter()
            .find(|f| f.kind == FeatureKind::Hole)
            .unwrap();
        let FeatureGeometry::Hole { axis_point, .. } = hole.geometry else {
            panic!("hole expected")
        };
        assert!((axis_point[0] - 10.0).abs() < 0.1);
        assert!((axis_point[1] - 10.0).abs() < 0.1);
        assert!(
            axis_point[0] < 20.0,
            "assembly translation leaked into local geometry: {axis_point:?}"
        );
    }

    fn cube(size: f64, offset: f64) -> Mesh {
        let v = |x: f64, y: f64, z: f64| [x * size + offset, y * size, z * size];
        Mesh {
            vertices: vec![
                v(0., 0., 0.),
                v(1., 0., 0.),
                v(1., 1., 0.),
                v(0., 1., 0.),
                v(0., 0., 1.),
                v(1., 0., 1.),
                v(1., 1., 1.),
                v(0., 1., 1.),
            ],
            faces: vec![
                [0, 2, 1],
                [0, 3, 2],
                [4, 5, 6],
                [4, 6, 7],
                [0, 1, 5],
                [0, 5, 4],
                [1, 2, 6],
                [1, 6, 5],
                [2, 3, 7],
                [2, 7, 6],
                [3, 0, 4],
                [3, 4, 7],
            ],
        }
    }

    #[test]
    fn same_geometry_same_different_and_inconclusive() {
        assert_eq!(
            same_geometry(&cube(10.0, 0.0), &cube(10.0, 0.0)),
            Geometry::Same
        );
        assert_eq!(
            same_geometry(&cube(10.0, 0.0), &cube(10.0, 0.5)),
            Geometry::Different
        );
        let mut broken = cube(10.0, 0.0);
        broken.faces.pop();
        assert!(matches!(
            same_geometry(&broken, &cube(10.0, 0.0)),
            Geometry::Inconclusive(_)
        ));
    }

    #[test]
    fn discovered_hole_axis_uses_part_coordinates_with_negative_geometry() {
        if !openscad_available() {
            return;
        }
        use std::process::Command;
        let p = project(&[(
            "parts/plate.scad",
            "difference(){translate([-15,-10,-10]) cube([20,20,20]); translate([-5,0,-11]) cylinder(h=22,d=5,$fn=48);}",
        )]);
        let stl = p.0.join("build/positioned/plate.stl");
        fs::create_dir_all(stl.parent().unwrap()).unwrap();
        let result = Command::new(crate::process::openscad())
            .args([
                "-o",
                stl.to_str().unwrap(),
                p.0.join("parts/plate.scad").to_str().unwrap(),
            ])
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "OpenSCAD failed: {}",
            String::from_utf8_lossy(&result.stderr)
        );
        let model = import(&p.0, None).unwrap();
        let hole = model
            .features
            .iter()
            .find(|f| f.kind == FeatureKind::Hole)
            .unwrap();
        let FeatureGeometry::Hole { axis_point, .. } = hole.geometry else {
            panic!("hole geometry expected")
        };
        assert!(
            (axis_point[0] + 5.0).abs() < 0.1,
            "unexpected part-local point: {axis_point:?}"
        );
        assert!(
            axis_point[0] < 0.0,
            "negative SCAD coordinates must remain negative"
        );
    }
}
