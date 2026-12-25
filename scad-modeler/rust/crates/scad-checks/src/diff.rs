//! Compare two rendered geometries while separating material changes from rigid translation.

use crate::{check_features, dynamics, model};
use scad_core::{Checked, Outcome, Verdict, tessellation};
use scad_mesh::{
    Mesh,
    boolean::{PreparedSolid, intersection_prepared},
};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
};

pub const EXIT_MAP: scad_core::ExitMap = scad_core::ExitMap {
    pass: 0,
    fail: 0,
    degraded: Some(2),
    usage: 4,
    extra: &[("mesh-error-bound", 5)],
};

#[derive(Clone)]
struct PartInput {
    name: String,
    stl: PathBuf,
    scad: Option<PathBuf>,
}

fn failure(code: i32, message: impl Into<String>) -> Outcome {
    let message = message.into();
    let verdict = match code {
        2 => Verdict::Degraded("not-computed".into()),
        4 => Verdict::Usage(message.clone()),
        _ => Verdict::Inconclusive("mesh-error-bound".into()),
    };
    Outcome::new(verdict, vec![message])
}

fn part_name(path: &Path) -> String {
    path.file_stem()
        .map_or_else(String::new, |s| s.to_string_lossy().into_owned())
}

fn inputs(path: &Path) -> Result<Vec<PartInput>, String> {
    if path.is_file() {
        if !path
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("stl"))
        {
            return Err(format!(
                "expected an STL file or project directory: {}",
                path.display()
            ));
        }
        return Ok(vec![PartInput {
            name: part_name(path),
            stl: path.to_path_buf(),
            scad: None,
        }]);
    }
    if !path.is_dir() {
        return Err(format!("missing input: {}", path.display()));
    }
    let project = model::instances(path, None);
    if project.instances.is_empty() {
        return Err(format!(
            "no rendered parts in {} (expected build/positioned/*.stl)",
            path.display()
        ));
    }
    Ok(project
        .instances
        .into_iter()
        .map(|instance| {
            let name = instance
                .part
                .as_ref()
                .map_or_else(|| instance.id.0.clone(), |part| part.0.clone());
            let scad = project
                .parts
                .iter()
                .find(|part| part.id.0 == name)
                .map(|part| part.scad.clone());
            PartInput {
                name,
                stl: instance.stl,
                scad,
            }
        })
        .collect())
}

fn center(mesh: &Mesh) -> Option<[f64; 3]> {
    mesh.metrics()
        .bounds
        .map(|[lo, hi]| std::array::from_fn(|i| (lo[i] + hi[i]) / 2.0))
}

fn recenter(mesh: &Mesh, at: [f64; 3]) -> Mesh {
    Mesh {
        vertices: mesh
            .vertices
            .iter()
            .map(|p| std::array::from_fn(|i| p[i] - at[i]))
            .collect(),
        faces: mesh.faces.clone(),
    }
}

fn volume_bound(a: &Mesh, b: &Mesh) -> f64 {
    let dim = [a, b]
        .into_iter()
        .filter_map(|m| m.metrics().bounds)
        .flat_map(|[lo, hi]| (0..3).map(move |i| hi[i] - lo[i]))
        .fold(0.0_f64, f64::max);
    let delta = tessellation::bbox_error_bound(
        dim,
        0.0,
        tessellation::DEFAULT_FA,
        tessellation::DEFAULT_FS,
    )
    .unwrap_or(0.0);
    (a.metrics().area + b.metrics().area) * delta
}

#[derive(Clone)]
struct HoleReading {
    axis: usize,
    diameter: f64,
}

fn holes(mesh: &Mesh, scad: Option<&Path>) -> Vec<HoleReading> {
    let Some(path) = scad else { return Vec::new() };
    let Ok(source) = fs::read_to_string(path) else {
        return Vec::new();
    };
    source
        .lines()
        .enumerate()
        .filter_map(|(i, line)| {
            let capture = check_features::DECLARATION.captures(line)?;
            let hole = check_features::Hole::parse(capture, i + 1)?;
            let diameter = check_features::measure(mesh, &hole)
                .ok()
                .map_or(hole.diameter, |measured| measured[0]);
            Some(HoleReading {
                axis: hole.axis,
                diameter,
            })
        })
        .collect()
}

fn hole_diff(a: &[HoleReading], b: &[HoleReading], bound: f64) -> Vec<String> {
    let mut lines = Vec::new();
    if a.len() != b.len() {
        lines.push(format!("holes count {} -> {}", a.len(), b.len()));
    }
    let n = a.len().min(b.len());
    for i in 0..n {
        if a[i].axis != b[i].axis {
            lines.push(format!(
                "hole {} axis {} -> {}",
                i + 1,
                ['X', 'Y', 'Z'][a[i].axis],
                ['X', 'Y', 'Z'][b[i].axis]
            ));
        }
        if (a[i].diameter - b[i].diameter).abs() > bound.max(1e-6) {
            lines.push(format!(
                "hole {} diameter {:.3} -> {:.3} mm",
                i + 1,
                a[i].diameter,
                b[i].diameter
            ));
        }
    }
    lines
}

fn density(project: Option<&Path>, name: &str) -> Option<f64> {
    let value: Value =
        serde_json::from_slice(&fs::read(project?.join("dynamics.json")).ok()?).ok()?;
    let density = value
        .get("bodies")?
        .as_array()?
        .iter()
        .find(|body| {
            body.get("part")
                .and_then(Value::as_str)
                .is_some_and(|part| part == name || part == format!("{name}.stl"))
        })?
        .get("density_kg_m3")?;
    scad_core::num::finite(density, "density_kg_m3").ok()
}

fn compare_part(
    a: &PartInput,
    b: &PartInput,
    projects: [Option<&Path>; 2],
) -> Result<(Value, Vec<String>, bool), String> {
    let ma = scad_mesh::load(&a.stl).map_err(|e| format!("{}: {e}", a.stl.display()))?;
    let mb = scad_mesh::load(&b.stl).map_err(|e| format!("{}: {e}", b.stl.display()))?;
    let (ca, cb) = (
        center(&ma).ok_or_else(|| format!("{} has no triangles", a.stl.display()))?,
        center(&mb).ok_or_else(|| format!("{} has no triangles", b.stl.display()))?,
    );
    let va = ma.metrics().volume.abs();
    let vb = mb.metrics().volume.abs();
    // Equal-volume meshes can be registered by their bounding-box centres to cancel a pure
    // translation. For a real volume edit, retain the source coordinates so an added boss does
    // not shift the registration and manufacture a false removed-material result.
    let register_translation = (va - vb).abs() <= va.max(vb).max(1.0) * 1.0e-7;
    let (aligned_a, aligned_b) = if register_translation {
        (recenter(&ma, ca), recenter(&mb, cb))
    } else {
        (ma.clone(), mb.clone())
    };
    let pa = PreparedSolid::new(&aligned_a).map_err(|e| format!("{}: {e}", a.stl.display()))?;
    let pb = PreparedSolid::new(&aligned_b).map_err(|e| format!("{}: {e}", b.stl.display()))?;
    let common = intersection_prepared(&pa, &pb)
        .map_err(|e| e.to_string())?
        .metrics()
        .volume
        .abs();
    let removed = (va - common).max(0.0);
    let added = (vb - common).max(0.0);
    let bound = volume_bound(&ma, &mb);
    let position: [f64; 3] = std::array::from_fn(|i| cb[i] - ca[i]);
    let moved = position.iter().any(|v| v.abs() > 1e-6);
    let holes_a = holes(&ma, a.scad.as_deref());
    let holes_b = holes(&mb, b.scad.as_deref());
    let hole_tol = tessellation::bbox_error_bound(
        [&ma, &mb]
            .into_iter()
            .filter_map(|m| m.metrics().bounds)
            .flat_map(|[lo, hi]| (0..3).map(move |i| hi[i] - lo[i]))
            .fold(0.0_f64, f64::max),
        0.0,
        tessellation::DEFAULT_FA,
        tessellation::DEFAULT_FS,
    )
    .unwrap_or(0.0);
    let hole_changes = hole_diff(&holes_a, &holes_b, hole_tol);
    let mut mass_delta = None;
    let mut inertia_delta = None;
    let rho_a = density(projects[0], &a.name);
    let rho_b = density(projects[1], &b.name);
    if let Some(rho) = rho_a.or(rho_b) {
        let mass_a = dynamics::mass_props(&ma, rho_a.unwrap_or(rho), &a.name)?;
        let mass_b = dynamics::mass_props(&mb, rho_b.unwrap_or(rho), &b.name)?;
        mass_delta = Some(mass_b.mass - mass_a.mass);
        inertia_delta = Some(std::array::from_fn::<_, 6, _>(|i| {
            let (r, c) = [(0, 0), (1, 1), (2, 2), (0, 1), (1, 2), (0, 2)][i];
            mass_b.inertia[r][c] - mass_a.inertia[r][c]
        }));
    }
    let mut lines = vec![format!(
        "{}: added {:.3} mm^3, removed {:.3} mm^3 (mesh bound {:.3} mm^3)",
        a.name, added, removed, bound
    )];
    if moved {
        lines.push(format!(
            "  bbox centre shift ({:.3}, {:.3}, {:.3}) mm",
            position[0], position[1], position[2]
        ));
    }
    for change in &hole_changes {
        lines.push(format!("  {change}"));
    }
    if let Some(delta) = mass_delta {
        lines.push(format!("  mass change {delta:.9} kg"));
    }
    if let Some(delta) = inertia_delta {
        lines.push(format!("  inertia change [Ixx Iyy Izz Ixy Iyz Ixz] [{:.9}, {:.9}, {:.9}, {:.9}, {:.9}, {:.9}] kg m^2", delta[0],delta[1],delta[2],delta[3],delta[4],delta[5]));
    }
    let changed = added + removed > 1e-8 || moved || !hole_changes.is_empty();
    let tiny = changed && added + removed > 0.0 && added + removed <= bound;
    Ok((
        json!({"part":a.name,"added_volume_mm3":added,"removed_volume_mm3":removed,"mesh_error_bound_mm3":bound,"bbox_centre_change_mm":position,"holes":{"before":holes_a.len(),"after":holes_b.len(),"changes":hole_changes},"mass_change_kg":mass_delta,"inertia_change_kg_m2":inertia_delta}),
        lines,
        tiny,
    ))
}

/// Compare two STL files or two rendered project directories.
pub fn run(a: &Path, b: &Path) -> Outcome {
    let a_stl = a
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("stl"));
    let b_stl = b
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("stl"));
    if a_stl != b_stl || (a.is_dir() && b_stl) || (b.is_dir() && a_stl) {
        return failure(
            4,
            "inputs must both be STL files or both be project directories",
        );
    }
    let ia = match inputs(a) {
        Ok(x) => x,
        Err(e) => return failure(if a.exists() { 4 } else { 2 }, e),
    };
    let mut ib = match inputs(b) {
        Ok(x) => x,
        Err(e) => return failure(if b.exists() { 4 } else { 2 }, e),
    };
    if a_stl && b_stl && ia.len() == 1 && ib.len() == 1 {
        ib[0].name = ia[0].name.clone();
    }
    let ma: BTreeMap<_, _> = ia.into_iter().map(|p| (p.name.clone(), p)).collect();
    let mb: BTreeMap<_, _> = ib.into_iter().map(|p| (p.name.clone(), p)).collect();
    if ma.keys().collect::<Vec<_>>() != mb.keys().collect::<Vec<_>>() {
        return failure(2, "part sets differ; comparison not computed");
    }
    let projects = [a.is_dir().then_some(a), b.is_dir().then_some(b)];
    let mut rows = Vec::new();
    let mut lines = Vec::new();
    let mut tiny = false;
    for (name, left) in ma {
        let Some(right) = mb.get(&name) else { continue };
        match compare_part(&left, right, projects) {
            Ok((row, mut part_lines, is_tiny)) => {
                rows.push(row);
                lines.append(&mut part_lines);
                tiny |= is_tiny;
            }
            Err(e) => return failure(2, format!("diff not computed: {e}")),
        }
    }
    let changed = rows.iter().any(|row| {
        scad_core::num::produced(&row["added_volume_mm3"]).unwrap_or(0.0)
            + scad_core::num::produced(&row["removed_volume_mm3"]).unwrap_or(0.0)
            > 1e-8
            || row["bbox_centre_change_mm"].as_array().is_some_and(|v| {
                v.iter()
                    .any(|x| scad_core::num::produced(x).unwrap_or(0.0).abs() > 1e-6)
            })
            || row["holes"]["changes"]
                .as_array()
                .is_some_and(|v| !v.is_empty())
    });
    let verdict = Checked::new(rows.len()).map_or_else(
        || Verdict::NotApplicable("no-parts".into()),
        Verdict::Passed,
    );
    let outcome = Outcome::new(
        if tiny {
            Verdict::Inconclusive("mesh-error-bound".into())
        } else {
            verdict
        },
        lines,
    );
    Outcome {
        json: Some(json!({"data":{"diff":{"parts":rows,"changed":changed}}})),
        ..outcome
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    struct Temp(PathBuf);
    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
    fn temp() -> Temp {
        let path = std::env::temp_dir().join(format!("scad-diff-{}", scad_core::unique_suffix()));
        fs::create_dir_all(&path).unwrap_or_else(|e| panic!("create temp: {e}"));
        Temp(path)
    }

    #[allow(clippy::cast_possible_wrap, clippy::cast_precision_loss)]
    fn voxel_mesh(size: [usize; 3], fill: impl Fn([usize; 3]) -> bool) -> Mesh {
        let inside = |v: [i64; 3]| {
            v.iter()
                .enumerate()
                .all(|(i, c)| *c >= 0 && *c < size[i] as i64)
                && fill(v.map(|c| usize::try_from(c).unwrap_or(0)))
        };
        let mut mesh = Mesh::default();
        let mut indices = HashMap::<[i64; 3], u32>::new();
        let mut vertex = |p: [i64; 3], mesh: &mut Mesh| {
            *indices.entry(p).or_insert_with(|| {
                mesh.vertices
                    .push(std::array::from_fn(|i| p[i] as f64 - size[i] as f64 / 2.0));
                u32::try_from(mesh.vertices.len() - 1).unwrap_or(0)
            })
        };
        for x in 0..size[0] as i64 {
            for y in 0..size[1] as i64 {
                for z in 0..size[2] as i64 {
                    let cell = [x, y, z];
                    if !inside(cell) {
                        continue;
                    }
                    for axis in 0..3 {
                        for side in [0, 1] {
                            let mut neighbor = cell;
                            neighbor[axis] += if side == 1 { 1 } else { -1 };
                            if inside(neighbor) {
                                continue;
                            }
                            let (u, w) = ((axis + 1) % 3, (axis + 2) % 3);
                            let corner = |du: i64, dw: i64| {
                                let mut p = cell;
                                p[axis] += side;
                                p[u] += du;
                                p[w] += dw;
                                p
                            };
                            let q = [corner(0, 0), corner(1, 0), corner(1, 1), corner(0, 1)]
                                .map(|p| vertex(p, &mut mesh));
                            let (a, b) = if side == 1 { (1, 3) } else { (3, 1) };
                            mesh.faces.push([q[0], q[a], q[2]]);
                            mesh.faces.push([q[0], q[2], q[b]]);
                        }
                    }
                }
            }
        }
        mesh
    }
    fn box_mesh(z_size: usize) -> Mesh {
        voxel_mesh([4, 4, z_size], |_| true)
    }
    fn write(path: &Path, mesh: &Mesh) {
        let mut file = fs::File::create(path).unwrap_or_else(|e| panic!("create STL: {e}"));
        scad_mesh::write_stl(&mut file, mesh).unwrap_or_else(|e| panic!("write STL: {e}"));
    }
    fn compare(a: &Mesh, b: &Mesh, declarations: [&str; 2]) -> (Value, bool) {
        let dir = temp();
        let paths = [dir.0.join("part.stl"), dir.0.join("part2.stl")];
        let scads = [dir.0.join("part.scad"), dir.0.join("part2.scad")];
        write(&paths[0], a);
        write(&paths[1], b);
        for i in 0..2 {
            fs::write(&scads[i], declarations[i]).unwrap_or_else(|e| panic!("write SCAD: {e}"));
        }
        let left = PartInput {
            name: "part".into(),
            stl: paths[0].clone(),
            scad: Some(scads[0].clone()),
        };
        let right = PartInput {
            name: "part".into(),
            stl: paths[1].clone(),
            scad: Some(scads[1].clone()),
        };
        let (row, _, tiny) =
            compare_part(&left, &right, [None, None]).unwrap_or_else(|e| panic!("compare: {e}"));
        (row, tiny)
    }

    #[test]
    fn identical_meshes_have_zero_diff() {
        let mesh = box_mesh(4);
        let (row, _) = compare(&mesh, &mesh, ["", ""]);
        assert!(
            scad_core::num::produced(&row["added_volume_mm3"])
                .unwrap_or(1.0)
                .abs()
                < 1e-6
        );
        assert!(
            scad_core::num::produced(&row["removed_volume_mm3"])
                .unwrap_or(1.0)
                .abs()
                < 1e-6
        );
    }

    #[test]
    fn diff_count_is_the_number_of_part_pairs_compared() {
        let left = temp();
        let right = temp();
        fs::create_dir_all(left.0.join("build/positioned")).unwrap_or_else(|e| panic!("left: {e}"));
        fs::create_dir_all(right.0.join("build/positioned"))
            .unwrap_or_else(|e| panic!("right: {e}"));
        for name in ["a", "b"] {
            write(
                &left.0.join(format!("build/positioned/{name}.stl")),
                &box_mesh(4),
            );
            write(
                &right.0.join(format!("build/positioned/{name}.stl")),
                &box_mesh(4),
            );
        }
        let outcome = run(&left.0, &right.0);
        assert_eq!(
            outcome.verdict,
            Checked::new(2).map_or(Verdict::NotApplicable("no-parts".into()), Verdict::Passed)
        );
    }

    #[test]
    fn translated_part_changes_position_without_material_change() {
        let original = box_mesh(4);
        let moved = Mesh {
            vertices: original
                .vertices
                .iter()
                .map(|p| [p[0] + 12.0, p[1] - 3.0, p[2] + 2.5])
                .collect(),
            faces: original.faces.clone(),
        };
        let (row, _) = compare(&original, &moved, ["", ""]);
        assert!(
            scad_core::num::produced(&row["added_volume_mm3"])
                .unwrap_or(1.0)
                .abs()
                < 1e-5
        );
        assert!(
            scad_core::num::produced(&row["removed_volume_mm3"])
                .unwrap_or(1.0)
                .abs()
                < 1e-5
        );
        assert_eq!(row["bbox_centre_change_mm"][0], 12.0);
    }

    #[test]
    fn added_boss_volume_is_measured_within_mesh_error_bound() {
        let base = voxel_mesh([20, 20, 40], |p| p[2] < 20);
        let boss = voxel_mesh([20, 20, 40], |p| p[2] < 20 || (p[2] >= 20 && p[0] < 10));
        let (row, _) = compare(&base, &boss, ["", ""]);
        let added = scad_core::num::produced(&row["added_volume_mm3"]).unwrap_or_default();
        let bound = scad_core::num::produced(&row["mesh_error_bound_mm3"]).unwrap_or_default();
        assert!(
            added > bound,
            "added {added} should exceed mesh bound {bound}"
        );
        assert!(
            (added - 4000.0).abs() <= bound,
            "added {added}, expected 4000 within bound {bound}"
        );
        assert!(scad_core::num::produced(&row["removed_volume_mm3"]).unwrap_or_default() <= bound);
    }

    #[test]
    fn mass_and_inertia_changes_use_declared_density_and_are_absent_without_it() {
        // AC-R59.1: a 4x4x4 mm cube grown to 4x4x8 mm at 1000 kg/m^3.
        let (short, tall) = (box_mesh(4), box_mesh(8));
        let (row, _) = compare(&short, &tall, ["", ""]);
        assert!(row["mass_change_kg"].is_null() && row["inertia_change_kg_m2"].is_null());
        let dir = temp();
        let paths = [dir.0.join("a.stl"), dir.0.join("b.stl")];
        write(&paths[0], &short);
        write(&paths[1], &tall);
        fs::write(
            dir.0.join("dynamics.json"),
            r#"{"bodies":[{"part":"part","density_kg_m3":1000}]}"#,
        )
        .unwrap_or_else(|e| panic!("write dynamics.json: {e}"));
        let input = |stl: &Path| PartInput {
            name: "part".into(),
            stl: stl.to_path_buf(),
            scad: None,
        };
        let project = Some(dir.0.as_path());
        let (row, lines, _) = compare_part(&input(&paths[0]), &input(&paths[1]), [project; 2])
            .unwrap_or_else(|e| panic!("compare: {e}"));
        let mass = |side: f64, height: f64| 1000.0 * side * side * height * 1e-9;
        let close = |got: &Value, want: f64| {
            let got = scad_core::num::produced(got).unwrap_or(f64::NAN);
            assert!(
                (got - want).abs() <= 1e-9 * want.abs().max(1e-12),
                "{got} vs {want}"
            );
        };
        close(&row["mass_change_kg"], mass(4.0, 8.0) - mass(4.0, 4.0));
        let ixx = |h: f64| mass(4.0, h) * (16.0 + h * h) * 1e-6 / 12.0;
        let izz = |h: f64| mass(4.0, h) * 32.0 * 1e-6 / 12.0;
        let inertia = &row["inertia_change_kg_m2"];
        close(&inertia[0], ixx(8.0) - ixx(4.0));
        close(&inertia[1], ixx(8.0) - ixx(4.0));
        close(&inertia[2], izz(8.0) - izz(4.0));
        for i in 3..6 {
            assert!(scad_core::num::produced(&inertia[i]).unwrap_or(1.0).abs() < 1e-15);
        }
        assert!(lines.iter().any(|l| l.contains("mass change")));
        assert!(lines.iter().any(|l| l.contains("inertia change")));
    }

    #[test]
    fn changed_hole_diameter_is_reported() {
        let perforated = |half: usize| {
            voxel_mesh([8, 8, 8], move |p| {
                !(p[2] < 8
                    && (4 - half..4 + half).contains(&p[0])
                    && (4 - half..4 + half).contains(&p[1]))
            })
        };
        let declaration = "// EXPECTED_HOLE: [0, 0, 0, Z, 2]\\n";
        let (row, _) = compare(&perforated(1), &perforated(2), [declaration, declaration]);
        let changes = row["holes"]["changes"]
            .as_array()
            .cloned()
            .unwrap_or_default();
        assert!(
            changes
                .iter()
                .any(|change| change.as_str().unwrap_or_default().contains("diameter")),
            "{changes:?}"
        );
    }
}
