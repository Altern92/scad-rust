use scad_core::{ExitMap, Outcome, Verdict};
use scad_mesh::{
    Mesh, Point,
    query::{QueryMesh, QueryPose},
};
use std::path::Path;

pub const EXIT_MAP: ExitMap = ExitMap {
    pass: 0,
    fail: 3,
    degraded: Some(2),
    usage: 4,
    extra: &[],
};

fn usage(message: String) -> Outcome {
    Outcome::new(Verdict::Usage(message.clone()), Vec::new()).with_stderr(vec![message])
}
fn dot(a: Point, b: Point) -> f64 {
    a.into_iter().zip(b).map(|(x, y)| x * y).sum()
}
fn norm(a: Point) -> f64 {
    dot(a, a).sqrt()
}
fn sub(a: Point, b: Point) -> Point {
    std::array::from_fn(|i| a[i] - b[i])
}
fn scale(a: Point, s: f64) -> Point {
    a.map(|x| x * s)
}
fn cross(a: Point, b: Point) -> Point {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

#[derive(Clone, Copy)]
struct Face {
    center: Point,
    normal: Point,
    area: f64,
}
fn faces(mesh: &Mesh) -> Vec<Face> {
    mesh.faces
        .iter()
        .map(|face| {
            let [a, b, c] =
                face.map(|i| mesh.vertices.get(i as usize).copied().unwrap_or([0.0; 3]));
            let n = cross(sub(b, a), sub(c, a));
            let twice = norm(n);
            Face {
                center: scale(
                    [a[0] + b[0] + c[0], a[1] + b[1] + c[1], a[2] + b[2] + c[2]],
                    1.0 / 3.0,
                ),
                normal: if twice.is_finite() && twice > 0.0 {
                    scale(n, 1.0 / twice)
                } else {
                    [0.0; 3]
                },
                area: if twice.is_finite() { twice / 2.0 } else { 0.0 },
            }
        })
        .collect()
}

fn check_overhang(faces: &[Face], axis: Point, angle: f64, eps: f64) -> (f64, f64, Option<f64>) {
    let length = norm(axis);
    let up = scale(axis, 1.0 / length);
    let min = faces
        .iter()
        .map(|f| dot(f.center, up))
        .fold(f64::INFINITY, f64::min);
    let down: Vec<_> = faces
        .iter()
        .filter_map(|f| {
            let c = dot(f.normal, scale(up, -1.0));
            (c > 0.0 && dot(f.center, up) > min + eps).then_some((f, c))
        })
        .collect();
    let total = down.iter().map(|(f, _)| f.area).sum::<f64>();
    if total == 0.0 {
        return (0.0, 0.0, None);
    }
    let angles: Vec<_> = down
        .iter()
        .map(|(_, c)| c.clamp(-1.0, 1.0).acos().to_degrees())
        .collect();
    let mut bad = down
        .iter()
        .zip(&angles)
        .filter(|(_, a)| **a < 90.0 - angle)
        .map(|((f, _), _)| f.area)
        .sum::<f64>();
    if bad == 0.0 {
        bad = 0.0;
    }
    let worst = angles.into_iter().min_by(f64::total_cmp);
    (bad, total, worst)
}

fn samples(n: usize, cap: usize) -> Vec<usize> {
    if n <= cap {
        (0..n).collect()
    } else {
        scad_mesh::sampling::sample_face_indices_seed_zero(n, cap)
    }
}

fn thickness(
    mesh: &Mesh,
    fs: &[Face],
    min_wall: f64,
    cap: usize,
) -> (Option<f64>, usize, usize, usize) {
    let n = fs.len();
    let idx = samples(n, cap);
    let query = match QueryMesh::new(mesh) {
        Ok(q) => q,
        Err(_) => return (None, idx.len(), 0, idx.len()),
    };
    let mut ts = Vec::new();
    let mut misses = 0;
    for i in &idx {
        let f = fs[*i];
        let origin = sub(f.center, scale(f.normal, 1e-4));
        match query.cast_ray(
            &QueryPose::IDENTITY,
            origin,
            scale(f.normal, -1.0),
            f64::MAX,
        ) {
            Ok(Some(hit)) => ts.push(hit.distance),
            _ => misses += 1,
        }
    }
    let Some(min) = ts.iter().copied().min_by(f64::total_cmp) else {
        return (None, idx.len(), 0, misses);
    };
    let below = ts.iter().filter(|t| **t < min_wall).count();
    (Some(min), idx.len(), below, misses)
}

pub fn run(
    stl: &Path,
    axis: Point,
    overhang_deg: f64,
    nozzle: f64,
    min_wall: Option<f64>,
    wall_samples: usize,
    baseplate_eps: f64,
) -> Outcome {
    if !stl.is_file() {
        return usage(format!("error: {} not found", stl.display()));
    }
    if !axis.iter().all(|v| v.is_finite()) || norm(axis) == 0.0 {
        return usage("error: --build-axis must be a nonzero finite vector".into());
    }
    let mesh = match scad_mesh::load(stl) {
        Ok(m) => m,
        Err(e) => return usage(format!("ERROR: cannot load mesh {}: {e}", stl.display())),
    };
    if mesh.faces.is_empty() {
        return usage(format!("ERROR: {} contains no geometry.", stl.display()));
    }
    let fs = faces(&mesh);
    let min_wall = min_wall.unwrap_or(2.0 * nozzle);
    let mut lines = Vec::new();
    let mut failures = Vec::new();
    let mut degraded = false;
    if !mesh.topology().is_watertight {
        lines.push(format!("DEGRADED: {} is not watertight -- overhang area is still measured (face-normal based, doesn't need watertightness), but wall-thickness ray-casting on it is unreliable.",stl.display()));
        degraded = true;
    }
    let (bad, total, worst) = check_overhang(&fs, axis, overhang_deg, baseplate_eps);
    if total == 0.0 {
        lines.push("Overhang: no downward-facing area at all -- nothing to flag.".into());
    } else {
        let pct = 100.0 * bad / total;
        lines.push(format!("Overhang: {bad:.1} mm^2 of {total:.1} mm^2 downward-facing area ({pct:.1}%) exceeds {overhang_deg:.0} deg from vertical (worst face {:.1} deg from vertical).",90.0-worst.unwrap_or(90.0)));
        if bad > 0.0 {
            failures.push(format!("UNSUPPORTED OVERHANG: {bad:.1} mm^2 steeper than {overhang_deg:.0} deg from vertical (build axis ({:?}, {:?}, {:?})) -- will need support material or a different print orientation.",axis[0],axis[1],axis[2]));
        }
    }
    if mesh.topology().is_watertight {
        let (min_t, n, below, misses) = thickness(&mesh, &fs, min_wall, wall_samples);
        if let Some(t) = min_t {
            lines.push(format!("Wall thickness: min {t:.3} mm found across {n} sample(s) ({below} below {min_wall:.2} mm threshold, {misses} ray miss(es))."));
            if below > 0 {
                failures.push(format!("THIN WALL: minimum measured thickness {t:.3} mm < required {min_wall:.2} mm ({below}/{n} sample(s) below threshold) -- likely to fail or warp during printing."));
            }
            if misses as f64 > n as f64 * 0.1 {
                lines.push(format!("DEGRADED: {misses}/{n} wall-thickness rays missed entirely -- results may be incomplete."));
                degraded = true;
            }
        } else {
            lines.push(format!("DEGRADED: wall-thickness ray-cast produced no valid hits out of {n} sample(s) -- treat as not checked."));
            degraded = true;
        }
    } else {
        lines.push("Wall thickness: SKIPPED (mesh not watertight).".into());
    }
    if !failures.is_empty() {
        lines.push("FAIL:".into());
        lines.extend(failures.into_iter().map(|f| format!("  - {f}")));
        lines.push("Fix by changing wall thickness or print orientation at the source -- do not loosen --overhang-deg/--min-wall just to silence a real printability problem.".into());
        return Outcome::new(Verdict::Fail, lines);
    }
    if degraded {
        lines.push(
            "DEGRADED: no failures found, but some results are unreliable. Treat as not checked."
                .into(),
        );
        return Outcome::new(Verdict::Degraded("printability incomplete".into()), lines);
    }
    lines.push("OK: no overhang or thin-wall violation found.".into());
    Outcome::new(Verdict::Pass, lines)
}

#[cfg(test)]
mod tests {
    use super::Face;
    use super::{check_overhang, samples};
    use scad_core::Verdict;
    use std::path::Path;

    #[test]
    fn printability_numpy_choice_rng_matches_pinned_default_rng() {
        let ids = samples(2048, 1500);
        assert_eq!(ids.len(), 1500);
        assert_eq!(ids[0], 1950);
        assert_eq!(ids[1], 221);
        assert_eq!(ids[2], 707);
        assert_eq!(ids.iter().sum::<usize>(), 1_544_007);
    }

    #[test]
    fn printability_degraded_and_usage_paths_are_covered() {
        let fs = [Face {
            center: [0.0, 0.0, 1.0],
            normal: [0.0, 0.0, -1.0],
            area: 1.0,
        }];
        let (bad, total, worst) = check_overhang(&fs, [0.0, 0.0, 1.0], 45.0, 0.05);
        assert_eq!((bad, total), (0.0, 0.0));
        assert_eq!(worst, None);
        let result = super::run(
            Path::new("missing-printability.stl"),
            [0.0, 0.0, 1.0],
            45.0,
            0.4,
            None,
            1500,
            0.05,
        );
        assert!(matches!(result.verdict, Verdict::Usage(_)));

        let path =
            std::env::temp_dir().join(format!("printability-open-{}.stl", std::process::id()));
        let triangle = "solid open\nfacet normal 0 0 1\nouter loop\nvertex 0 0 0\nvertex 1 0 0\nvertex 0 1 0\nendloop\nendfacet\nendsolid open\n";
        let written = std::fs::write(&path, triangle);
        assert!(written.is_ok());
        let degraded = super::run(&path, [0.0, 0.0, 1.0], 45.0, 0.4, None, 1500, 0.05);
        let removed = std::fs::remove_file(&path);
        assert!(removed.is_ok());
        assert!(matches!(degraded.verdict, Verdict::Degraded(_)));
    }
}
