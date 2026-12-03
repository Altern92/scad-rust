use scad_core::{ExitMap, Outcome, Verdict};
use scad_mesh::{
    Containment, Mesh, Point,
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
    query: Option<&QueryMesh>,
    fs: &[Face],
    min_wall: f64,
    cap: usize,
) -> (Option<f64>, usize, usize, usize) {
    let n = fs.len();
    let idx = samples(n, cap);
    let Some(query) = query else {
        return (None, idx.len(), 0, idx.len());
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

const DRAIN_HOLE_MM: f64 = 3.5;
const INPLACE_GAP_MM: f64 = 0.5;
const SLS_GAP_MM: f64 = 0.6;
const MAX_THICK_SAMPLES: usize = 2_000_000;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PrintProcess {
    #[default]
    Fdm,
    Sla,
    Sls,
}

impl PrintProcess {
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "fdm" => Some(Self::Fdm),
            "sla" => Some(Self::Sla),
            "sls" => Some(Self::Sls),
            _ => None,
        }
    }

    fn name(self) -> &'static str {
        match self {
            Self::Fdm => "fdm",
            Self::Sla => "sla",
            Self::Sls => "sls",
        }
    }

    fn default_gap(self) -> f64 {
        match self {
            Self::Sls => SLS_GAP_MM,
            Self::Fdm | Self::Sla => INPLACE_GAP_MM,
        }
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct PrintabilityOptions {
    pub process: PrintProcess,
    pub inplace_gap: Option<f64>,
    pub max_thick: Option<f64>,
}

fn bounds(mesh: &Mesh) -> Option<[Point; 2]> {
    mesh.metrics().bounds
}

fn print_bodies(mesh: &Mesh) -> (Vec<Mesh>, Vec<(Mesh, f64)>) {
    let (mut solids, cavities): (Vec<_>, Vec<_>) = mesh
        .split()
        .into_iter()
        .filter_map(|part| {
            let volume = part.metrics().volume;
            (volume != 0.0).then_some((part, volume))
        })
        .partition(|(_, volume)| *volume > 0.0);
    let containment: Vec<_> = solids
        .iter()
        .map(|(solid, _)| Containment::new(solid))
        .collect();
    for (cavity, _) in &cavities {
        let Some(&sample) = cavity.vertices.first() else {
            continue;
        };
        let Some(owner) = containment
            .iter()
            .enumerate()
            .filter(|(_, inside)| {
                inside
                    .as_ref()
                    .is_some_and(|inside| inside.contains(sample))
            })
            .min_by(|(a, _), (b, _)| solids[*a].1.total_cmp(&solids[*b].1))
            .map(|(index, _)| index)
        else {
            continue;
        };
        let solid = &mut solids[owner].0;
        if u32::try_from(solid.vertices.len() + cavity.vertices.len()).is_ok() {
            let first = solid.vertices.len() as u32;
            solid.vertices.extend_from_slice(&cavity.vertices);
            solid.faces.extend(
                cavity
                    .faces
                    .iter()
                    .map(|face| face.map(|index| first + index)),
            );
        }
    }
    (
        solids.into_iter().map(|(solid, _)| solid).collect(),
        cavities
            .into_iter()
            .map(|(mesh, volume)| (mesh, -volume))
            .collect(),
    )
}

fn surface_samples(mesh: &Mesh) -> Vec<Point> {
    let mut points = mesh.vertices.clone();
    points.extend(mesh.faces.iter().map(|face| {
        let [a, b, c] = face.map(|i| mesh.vertices[i as usize]);
        scale(
            [a[0] + b[0] + c[0], a[1] + b[1] + c[1], a[2] + b[2] + c[2]],
            1.0 / 3.0,
        )
    }));
    points
}

fn sampled_gap(a: &Mesh, b: &Mesh) -> Option<(f64, Point)> {
    let qa = QueryMesh::new(a).ok()?;
    let qb = QueryMesh::new(b).ok()?;
    let ca = Containment::new(a)?;
    let cb = Containment::new(b)?;
    let mut best: Option<(f64, Point)> = None;
    for (source, query, containment) in [(&a, &qb, &cb), (&b, &qa, &ca)] {
        for point in surface_samples(source) {
            if containment.contains(point) {
                return Some((0.0, point));
            }
            let hit = query
                .closest_point(&QueryPose::IDENTITY, point, false, None)
                .ok()??;
            let distance = norm(sub(hit.point, point));
            if best.is_none_or(|(current, _)| distance < current) {
                best = Some((distance, scale(add(point, hit.point), 0.5)));
            }
        }
    }
    best
}

fn add(a: Point, b: Point) -> Point {
    std::array::from_fn(|i| a[i] + b[i])
}

fn inplace_gaps(solids: &[Mesh], near: f64) -> Vec<(f64, usize, usize, Point)> {
    let mut gaps = Vec::new();
    for i in 0..solids.len() {
        for j in i + 1..solids.len() {
            let (Some(a), Some(b)) = (bounds(&solids[i]), bounds(&solids[j])) else {
                continue;
            };
            if (0..3).any(|axis| a[1][axis] + near < b[0][axis] || b[1][axis] + near < a[0][axis]) {
                continue;
            }
            if let Some((gap, point)) = sampled_gap(&solids[i], &solids[j]) {
                gaps.push((gap, i, j, point));
            }
        }
    }
    gaps.sort_by(|a, b| a.0.total_cmp(&b.0));
    gaps
}

fn thickest_section(mesh: &Mesh, max_thick: f64) -> Option<(f64, Point, f64)> {
    let [lo, hi] = bounds(mesh)?;
    let extents = sub(hi, lo);
    let volume = extents.into_iter().product::<f64>();
    let pitch = (max_thick / 20.0).max((volume / MAX_THICK_SAMPLES as f64).cbrt());
    if !pitch.is_finite() || pitch <= 0.0 {
        return None;
    }
    let dims = extents.map(|span| ((span / pitch).ceil() as usize).max(1));
    if dims.into_iter().try_fold(1usize, usize::checked_mul)? > MAX_THICK_SAMPLES {
        return None;
    }
    let containment = Containment::new(mesh)?;
    let query = QueryMesh::new(mesh).ok()?;
    let mut thickest = (0.0, [0.0; 3]);
    for ix in 0..dims[0] {
        for iy in 0..dims[1] {
            for iz in 0..dims[2] {
                let point = [
                    lo[0] + (ix as f64 + 0.5) * pitch,
                    lo[1] + (iy as f64 + 0.5) * pitch,
                    lo[2] + (iz as f64 + 0.5) * pitch,
                ];
                if !containment.contains(point) {
                    continue;
                }
                let hit = query
                    .closest_point(&QueryPose::IDENTITY, point, false, None)
                    .ok()??;
                let diameter = 2.0 * norm(sub(hit.point, point));
                if diameter > thickest.0 {
                    thickest = (diameter, point);
                }
            }
        }
    }
    Some((thickest.0, thickest.1, pitch))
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
    run_with_options(
        stl,
        axis,
        overhang_deg,
        nozzle,
        min_wall,
        wall_samples,
        baseplate_eps,
        PrintabilityOptions::default(),
    )
}

pub fn run_with_options(
    stl: &Path,
    axis: Point,
    overhang_deg: f64,
    nozzle: f64,
    min_wall: Option<f64>,
    wall_samples: usize,
    baseplate_eps: f64,
    options: PrintabilityOptions,
) -> Outcome {
    run_with_assets(
        stl,
        axis,
        overhang_deg,
        nozzle,
        min_wall,
        wall_samples,
        baseplate_eps,
        options,
        None,
    )
}

pub(crate) fn run_with_assets(
    stl: &Path,
    axis: Point,
    overhang_deg: f64,
    nozzle: f64,
    min_wall: Option<f64>,
    wall_samples: usize,
    baseplate_eps: f64,
    options: PrintabilityOptions,
    assets: Option<&crate::mesh_assets::MeshAssets>,
) -> Outcome {
    if !stl.is_file() {
        return usage(format!("error: {} not found", stl.display()));
    }
    if options
        .inplace_gap
        .is_some_and(|value| !value.is_finite() || value < 0.0)
        || options
            .max_thick
            .is_some_and(|value| !value.is_finite() || value <= 0.0)
    {
        return usage("error: --inplace-gap must be finite and nonnegative; --max-thick must be finite and positive".into());
    }
    if !axis.iter().all(|v| v.is_finite()) || norm(axis) == 0.0 {
        return usage("error: --build-axis must be a nonzero finite vector".into());
    }
    let decoded;
    let mesh = if let Some(mesh) = assets.and_then(|assets| assets.get(stl)) {
        mesh
    } else {
        decoded = match scad_mesh::load(stl) {
            Ok(m) => m,
            Err(e) => return usage(format!("ERROR: cannot load mesh {}: {e}", stl.display())),
        };
        &decoded
    };
    if mesh.faces.is_empty() {
        return usage(format!("ERROR: {} contains no geometry.", stl.display()));
    }
    let fs = faces(mesh);
    let min_wall = min_wall.unwrap_or(2.0 * nozzle);
    let mut lines = Vec::new();
    let mut failures = Vec::new();
    let mut degraded = false;
    let watertight = mesh.topology().is_watertight;
    if !watertight {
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
    if watertight {
        let query = assets
            .map_or_else(
                || QueryMesh::new(mesh).map(std::rc::Rc::new),
                |assets| assets.query(stl, mesh),
            )
            .ok();
        let (min_t, n, below, misses) = thickness(query.as_deref(), &fs, min_wall, wall_samples);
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

    if watertight {
        let (solids, cavities) = print_bodies(&mesh);
        if !cavities.is_empty() {
            let total = cavities.iter().map(|(_, volume)| volume).sum::<f64>();
            let largest = cavities
                .iter()
                .map(|(_, volume)| *volume)
                .fold(0.0, f64::max);
            let mut center = [0.0; 3];
            if let Some((cavity, _)) = cavities.first() {
                if let Some([lo, hi]) = bounds(cavity) {
                    center = scale(add(lo, hi), 0.5);
                }
            }
            let noun = if cavities.len() == 1 {
                "cavity"
            } else {
                "cavities"
            };
            let message = format!(
                "TRAPPED VOLUME: {} closed {noun}, {total:.1} mm^3 (largest {largest:.1} mm^3; one near ({:.1}, {:.1}, {:.1})) with no path out",
                cavities.len(),
                center[0],
                center[1],
                center[2]
            );
            if options.process == PrintProcess::Fdm {
                lines.push(format!("WARN: {message} -- FDM prints it closed, but support inside it can never be removed."));
            } else {
                failures.push(format!("{message} -- uncured resin/unsintered powder stays inside ({}). Hint: add at least one drain hole of >= {} mm per cavity (two help it vent and rinse), or make the part solid.", options.process.name(), DRAIN_HOLE_MM));
            }
        }
        let gap = options
            .inplace_gap
            .unwrap_or_else(|| options.process.default_gap());
        if solids.len() > 1 {
            let gaps = inplace_gaps(&solids, gap + 1.0);
            lines.push(format!(
                "In-place gap: {} bodies, {} (limit {} mm, {}{}).",
                solids.len(),
                gaps.first().map_or_else(
                    || format!("all > {} mm apart", gap + 1.0),
                    |(g, _, _, _)| format!("min {g:.2} mm")
                ),
                gap,
                options.process.name(),
                if options.inplace_gap.is_some() {
                    ""
                } else {
                    " default"
                }
            ));
            for (g, i, j, point) in gaps.into_iter().filter(|(g, _, _, _)| *g < gap) {
                failures.push(format!("IN-PLACE GAP: bodies {} and {} printed together are {g:.2} mm < {} mm apart near ({:.1}, {:.1}, {:.1}) -- they fuse into one. Hint: widen the clearance to at least {} mm in the .scad, or pass the gap your printer holds (--inplace-gap) after a test print.", i + 1, j + 1, gap, point[0], point[1], point[2], gap));
            }
        }
        if let Some(max_thick) = options.max_thick {
            match thickest_section(&mesh, max_thick) {
                Some((thick, point, pitch)) => {
                    lines.push(format!("Thick section: max {thick:.2} mm (inscribed ball, voxel {pitch:.2} mm) vs limit {} mm.", max_thick));
                    if thick > max_thick {
                        failures.push(format!("THICK SECTION: solid {thick:.1} mm thick near ({:.1}, {:.1}, {:.1}) > --max-thick {} mm (largest inscribed ball, +-{pitch:.2} mm). Hint: hollow or core it out, or split the section.", point[0], point[1], point[2], max_thick));
                    }
                }
                None => {
                    degraded = true;
                    lines.push("DEGRADED: thick-section sampling could not be completed -- treat as not checked.".into());
                }
            }
        }
    } else if options.max_thick.is_some() {
        lines.push(
            "Thick section / trapped volume / in-place gap: SKIPPED (mesh not watertight).".into(),
        );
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
    use super::{PrintProcess, inplace_gaps, print_bodies, thickest_section};
    use super::{check_overhang, samples};
    use scad_core::Verdict;
    use scad_mesh::Mesh;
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

    fn cube(lo: [f64; 3], hi: [f64; 3], reverse: bool) -> Mesh {
        let vertices = vec![
            [lo[0], lo[1], lo[2]],
            [hi[0], lo[1], lo[2]],
            [hi[0], hi[1], lo[2]],
            [lo[0], hi[1], lo[2]],
            [lo[0], lo[1], hi[2]],
            [hi[0], lo[1], hi[2]],
            [hi[0], hi[1], hi[2]],
            [lo[0], hi[1], hi[2]],
        ];
        let outward = [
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
        ];
        let faces = outward
            .into_iter()
            .map(|face| {
                if reverse {
                    [face[0], face[2], face[1]]
                } else {
                    face
                }
            })
            .collect();
        Mesh { vertices, faces }
    }

    #[test]
    fn process_defaults_and_trapped_cavity_detection() {
        assert_eq!(PrintProcess::Fdm.default_gap(), 0.5);
        assert_eq!(PrintProcess::Sla.default_gap(), 0.5);
        assert_eq!(PrintProcess::Sls.default_gap(), 0.6);
        let outer = cube([0.0; 3], [10.0; 3], false);
        let inner = cube([2.0; 3], [4.0; 3], true);
        let mut nested = outer.clone();
        let offset = nested.vertices.len() as u32;
        nested.vertices.extend(inner.vertices);
        nested
            .faces
            .extend(inner.faces.into_iter().map(|face| face.map(|i| i + offset)));
        let (solids, cavities) = print_bodies(&nested);
        assert_eq!(cavities.len(), 1);
        assert_eq!(solids[0].faces.len(), nested.faces.len());
    }

    #[test]
    fn separated_cubes_report_an_in_place_gap_and_thick_core() {
        let left = cube([0.0; 3], [2.0; 3], false);
        let right = cube([2.4, 0.0, 0.0], [4.4, 2.0, 2.0], false);
        let gaps = inplace_gaps(&[left.clone(), right], 1.0);
        assert_eq!(gaps.len(), 1);
        assert!((gaps[0].0 - 0.4).abs() < 1e-6);
        let (thick, _, _) = thickest_section(&left, 4.0).expect("closed cube has a thick section");
        assert!(thick > 1.5);
    }
}
