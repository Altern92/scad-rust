#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! Acceptance tests for audit fable-06 findings F-01, F-04, F-06, F-07, F-08 and F-12
//! (`scan-deviation` coverage and rejected-point gates, `--transform` validation, and
//! `scan-register` unmatched-point gate and start poses).
//!
//! Every input is generated here, after the audit's `nominal.scad` (40 x 30 x 5 plate with an
//! off-centre boss r=4 at (30,22), h=10, `$fn = 96`) and `fin.scad` (same plate with a
//! 0.4 x 8 mm fin). Exit codes from `schema/cli-surface.json`: scan-deviation and scan-register
//! pass 0, fail 3, usage 4, inconclusive 5.

use scad_mesh::{Mesh, write_stl};
use std::collections::HashMap;
use std::f64::consts::TAU;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

type Point = [f64; 3];
type Patch = Vec<Vec<Option<Point>>>;

const BIN: &str = env!("CARGO_BIN_EXE_scad-check");
const PLATE: [f64; 3] = [40.0, 30.0, 5.0];
const BOSS_CENTRE: [f64; 2] = [30.0, 22.0];
const BOSS_RADIUS: f64 = 4.0;
const BOSS_HEIGHT: f64 = 10.0;
/// The defective part of the audit: the boss is 6 mm instead of 10 mm tall.
const SHORT_BOSS_HEIGHT: f64 = 6.0;
const BOSS_SEGMENTS: u32 = 96;
/// The audit's deviation arguments (`scan.sh`); the sampling radius stays at its default.
const DEVIATION_ARGS: [&str; 4] = ["--max-match-mm", "2", "--tolerance-band", "0.2"];

// ---------------------------------------------------------------------------------------------
// Nominal meshes (closed, outward-facing, built the way OpenSCAD meshes look: `$fn` polygon).
// ---------------------------------------------------------------------------------------------

#[derive(Default)]
struct Builder {
    vertices: Vec<Point>,
    faces: Vec<[u32; 3]>,
    index: HashMap<[u64; 3], u32>,
}

impl Builder {
    fn vertex(&mut self, p: Point) -> u32 {
        let key = p.map(f64::to_bits);
        if let Some(&i) = self.index.get(&key) {
            return i;
        }
        let i = u32::try_from(self.vertices.len()).unwrap();
        self.vertices.push(p);
        self.index.insert(key, i);
        i
    }

    fn tri(&mut self, a: Point, b: Point, c: Point) {
        let face = [self.vertex(a), self.vertex(b), self.vertex(c)];
        self.faces.push(face);
    }

    /// Outward side walls of a counter-clockwise ring extruded from `z0` to `z1`.
    fn walls(&mut self, ring: &[[f64; 2]], z0: f64, z1: f64) {
        for (k, &a) in ring.iter().enumerate() {
            let b = ring[(k + 1) % ring.len()];
            self.tri([a[0], a[1], z0], [b[0], b[1], z0], [b[0], b[1], z1]);
            self.tri([a[0], a[1], z0], [b[0], b[1], z1], [a[0], a[1], z1]);
        }
    }

    /// A fan from `centre` over a closed counter-clockwise ring; `up` gives a +z normal.
    fn fan(&mut self, centre: [f64; 2], ring: &[[f64; 2]], z: f64, up: bool) {
        let c = [centre[0], centre[1], z];
        for (k, &a) in ring.iter().enumerate() {
            let b = ring[(k + 1) % ring.len()];
            let (a, b) = ([a[0], a[1], z], [b[0], b[1], z]);
            if up {
                self.tri(c, a, b);
            } else {
                self.tri(c, b, a);
            }
        }
    }

    /// A fan from the first vertex of an open convex counter-clockwise polygon, +z normal.
    fn convex_up(&mut self, polygon: &[[f64; 2]], z: f64) {
        let lift = |p: [f64; 2]| [p[0], p[1], z];
        for pair in polygon[1..].windows(2) {
            self.tri(lift(polygon[0]), lift(pair[0]), lift(pair[1]));
        }
    }

    fn mesh(self) -> Mesh {
        Mesh {
            vertices: self.vertices,
            faces: self.faces,
        }
    }
}

fn boss_vertex(i: u32) -> [f64; 2] {
    let angle = TAU * f64::from(i % BOSS_SEGMENTS) / f64::from(BOSS_SEGMENTS);
    [
        BOSS_CENTRE[0] + BOSS_RADIUS * angle.cos(),
        BOSS_CENTRE[1] + BOSS_RADIUS * angle.sin(),
    ]
}

/// Where the ray from the boss centre at `angle` leaves the plate outline.
fn plate_edge_hit(angle: f64) -> [f64; 2] {
    let (dx, dy) = (angle.cos(), angle.sin());
    let [cx, cy] = BOSS_CENTRE;
    let mut t = f64::INFINITY;
    if dx > 1e-12 {
        t = t.min((PLATE[0] - cx) / dx);
    }
    if dx < -1e-12 {
        t = t.min(-cx / dx);
    }
    if dy > 1e-12 {
        t = t.min((PLATE[1] - cy) / dy);
    }
    if dy < -1e-12 {
        t = t.min(-cy / dy);
    }
    let snap = |value: f64, limit: f64| {
        if value.abs() < 1e-9 {
            0.0
        } else if (value - limit).abs() < 1e-9 {
            limit
        } else {
            value
        }
    };
    [snap(cx + t * dx, PLATE[0]), snap(cy + t * dy, PLATE[1])]
}

/// The audit's `nominal.scad`: `cube([40,30,5]); translate([30,22,5]) cylinder(r=4,h=10);`
/// with `$fn = 96`, as one watertight union mesh.
fn boss_nominal() -> Mesh {
    let mut b = Builder::default();
    // Plate outline: one point per boss ray plus the four corners, sorted counter-clockwise.
    let mut outline: Vec<(f64, [f64; 2], Option<u32>)> = (0..BOSS_SEGMENTS)
        .map(|i| {
            let angle = TAU * f64::from(i) / f64::from(BOSS_SEGMENTS);
            (angle, plate_edge_hit(angle), Some(i))
        })
        .collect();
    for corner in [
        [0.0, 0.0],
        [PLATE[0], 0.0],
        [PLATE[0], PLATE[1]],
        [0.0, PLATE[1]],
    ] {
        let angle = (corner[1] - BOSS_CENTRE[1])
            .atan2(corner[0] - BOSS_CENTRE[0])
            .rem_euclid(TAU);
        outline.push((angle, corner, None));
    }
    outline.sort_by(|a, b| a.0.total_cmp(&b.0));
    let ring: Vec<[f64; 2]> = outline.iter().map(|entry| entry.1).collect();
    let slot = |i: u32| usize::try_from(i).unwrap();
    let mut position = vec![0_usize; slot(BOSS_SEGMENTS)];
    for (k, entry) in outline.iter().enumerate() {
        if let Some(i) = entry.2 {
            position[slot(i)] = k;
        }
    }
    let top = PLATE[2];
    let lift = |p: [f64; 2], z: f64| [p[0], p[1], z];
    // Plate top: the annulus between the outline and the boss polygon, one sector per ray.
    for i in 0..BOSS_SEGMENTS {
        let j = (i + 1) % BOSS_SEGMENTS;
        let inner = lift(boss_vertex(i), top);
        let mut k = position[slot(i)];
        let end = position[slot(j)];
        while k != end {
            let m = (k + 1) % ring.len();
            b.tri(inner, lift(ring[k], top), lift(ring[m], top));
            k = m;
        }
        b.tri(inner, lift(ring[end], top), lift(boss_vertex(j), top));
    }
    b.walls(&ring, 0.0, top);
    b.fan(BOSS_CENTRE, &ring, 0.0, false);
    let boss: Vec<[f64; 2]> = (0..BOSS_SEGMENTS).map(boss_vertex).collect();
    b.walls(&boss, top, top + BOSS_HEIGHT);
    b.fan(BOSS_CENTRE, &boss, top + BOSS_HEIGHT, true);
    b.mesh()
}

/// The audit's `fin.scad`: `cube([40,30,5]); translate([10,14.8,5]) cube([20,0.4,8]);`
fn fin_nominal() -> Mesh {
    let (x0, x1, y0, y1, fin_top) = (10.0, 30.0, 14.8, 15.2, 13.0);
    let (w, d, top) = (PLATE[0], PLATE[1], PLATE[2]);
    let mut b = Builder::default();
    let ring = [
        [0.0, 0.0],
        [w, 0.0],
        [w, y0],
        [w, y1],
        [w, d],
        [0.0, d],
        [0.0, y1],
        [0.0, y0],
    ];
    b.walls(&ring, 0.0, top);
    b.fan([20.0, 15.0], &ring, 0.0, false);
    // Plate top in four convex pieces that share the fin's base corners (no T-junctions).
    b.convex_up(
        &[[0.0, 0.0], [w, 0.0], [w, y0], [x1, y0], [x0, y0], [0.0, y0]],
        top,
    );
    b.convex_up(
        &[[0.0, d], [0.0, y1], [x0, y1], [x1, y1], [w, y1], [w, d]],
        top,
    );
    b.convex_up(&[[0.0, y0], [x0, y0], [x0, y1], [0.0, y1]], top);
    b.convex_up(&[[x1, y0], [w, y0], [w, y1], [x1, y1]], top);
    let fin = [[x0, y0], [x1, y0], [x1, y1], [x0, y1]];
    b.walls(&fin, top, fin_top);
    b.fan([20.0, 15.0], &fin, fin_top, true);
    b.mesh()
}

// ---------------------------------------------------------------------------------------------
// Synthetic scans: grid patches on the true surfaces, every face scanned (bottom included).
// ---------------------------------------------------------------------------------------------

/// Cell centres of `[lo, hi)` at `step` spacing.
fn steps(lo: f64, hi: f64, step: f64) -> Vec<f64> {
    let mut values = Vec::new();
    let mut k = 0_u32;
    loop {
        let value = lo + step * (f64::from(k) + 0.5);
        if value >= hi {
            return values;
        }
        values.push(value);
        k += 1;
    }
}

fn grid(rows: &[f64], cols: &[f64], node: impl Fn(f64, f64) -> Option<Point>) -> Patch {
    rows.iter()
        .map(|&r| cols.iter().map(|&c| node(r, c)).collect())
        .collect()
}

/// Bottom, four side walls and the top of the plate; `hidden(x, y)` removes top nodes that a
/// feature standing on the plate covers.
fn plate_patches(h: f64, hidden: impl Fn(f64, f64) -> bool) -> Vec<Patch> {
    let (w, d, t) = (PLATE[0], PLATE[1], PLATE[2]);
    let (xs, ys, zs) = (steps(0.0, w, h), steps(0.0, d, h), steps(0.0, t, h));
    vec![
        grid(&ys, &xs, |y, x| Some([x, y, 0.0])),
        grid(&ys, &xs, |y, x| (!hidden(x, y)).then_some([x, y, t])),
        grid(&zs, &ys, |z, y| Some([0.0, y, z])),
        grid(&zs, &ys, |z, y| Some([w, y, z])),
        grid(&zs, &xs, |z, x| Some([x, 0.0, z])),
        grid(&zs, &xs, |z, x| Some([x, d, z])),
    ]
}

fn inside_boss(x: f64, y: f64) -> bool {
    (x - BOSS_CENTRE[0]).hypot(y - BOSS_CENTRE[1]) < BOSS_RADIUS
}

/// A scan of the boss part whose boss is `boss_height` tall; `boss_scanned = false` crops the
/// boss out of the scan (the plate top under the boss is never visible).
fn boss_part_patches(h: f64, boss_height: f64, boss_scanned: bool) -> Vec<Patch> {
    let mut patches = plate_patches(h, inside_boss);
    if boss_scanned {
        let top = PLATE[2] + boss_height;
        let mut columns = 1_u32;
        while TAU * BOSS_RADIUS / f64::from(columns) > h {
            columns += 1;
        }
        let angles: Vec<f64> = (0..columns)
            .map(|k| TAU * (f64::from(k) + 0.5) / f64::from(columns))
            .collect();
        patches.push(grid(&steps(PLATE[2], top, h), &angles, |z, a| {
            Some([
                BOSS_CENTRE[0] + BOSS_RADIUS * a.cos(),
                BOSS_CENTRE[1] + BOSS_RADIUS * a.sin(),
                z,
            ])
        }));
        let xs = steps(
            BOSS_CENTRE[0] - BOSS_RADIUS,
            BOSS_CENTRE[0] + BOSS_RADIUS,
            h,
        );
        let ys = steps(
            BOSS_CENTRE[1] - BOSS_RADIUS,
            BOSS_CENTRE[1] + BOSS_RADIUS,
            h,
        );
        patches.push(grid(&ys, &xs, |y, x| {
            inside_boss(x, y).then_some([x, y, top])
        }));
    }
    patches
}

/// A complete scan of the fin part (`fin = true`) or of the same plate without the fin.
fn fin_part_patches(h: f64, fin: bool) -> Vec<Patch> {
    let (x0, x1, y0, y1, fin_top) = (10.0, 30.0, 14.8, 15.2, 13.0);
    let mut patches = plate_patches(h, |x, y| (x0..=x1).contains(&x) && (y0..=y1).contains(&y));
    if fin {
        let (xs, zs) = (steps(x0, x1, h), steps(PLATE[2], fin_top, h));
        let mid = [f64::midpoint(y0, y1)];
        patches.push(grid(&zs, &xs, |z, x| Some([x, y0, z])));
        patches.push(grid(&zs, &xs, |z, x| Some([x, y1, z])));
        patches.push(grid(&zs, &mid, |z, y| Some([x0, y, z])));
        patches.push(grid(&zs, &mid, |z, y| Some([x1, y, z])));
        patches.push(grid(&mid, &xs, |y, x| Some([x, y, fin_top])));
    }
    patches
}

fn points(patches: &[Patch]) -> Vec<Point> {
    patches
        .iter()
        .flatten()
        .flatten()
        .flatten()
        .copied()
        .collect()
}

/// An STL scan: two triangles per grid cell whose four nodes exist.
fn stl_scan(patches: &[Patch], map: impl Fn(Point) -> Point) -> Mesh {
    let mut b = Builder::default();
    for patch in patches {
        for rows in patch.windows(2) {
            for (low, high) in rows[0].windows(2).zip(rows[1].windows(2)) {
                if let (Some(a), Some(bb), Some(cc), Some(dd)) = (low[0], low[1], high[0], high[1])
                {
                    b.tri(map(a), map(bb), map(dd));
                    b.tri(map(a), map(dd), map(cc));
                }
            }
        }
    }
    b.mesh()
}

fn good_points(h: f64) -> Vec<Point> {
    points(&boss_part_patches(h, BOSS_HEIGHT, true))
}

/// The conforming part turned 180 degrees about z through the plate centre (boss moves).
fn rot180(p: Point) -> Point {
    [PLATE[0] - p[0], PLATE[1] - p[1], p[2]]
}

/// The conforming part mirrored in x through the plate centre.
fn mirror_x(p: Point) -> Point {
    [PLATE[0] - p[0], p[1], p[2]]
}

/// Scan spacing for deviation and XYZ registration: a 1 mm grid at cell centres leaves every
/// surface point within 0.71 mm of a scan point, inside the default 1 mm sampling radius.
const SPACING: f64 = 1.0;
/// Coarser spacing for STL registration scans, which run the multi-start.
const STL_SPACING: f64 = 2.0;

// ---------------------------------------------------------------------------------------------
// Files and commands
// ---------------------------------------------------------------------------------------------

fn case_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("scan-coverage-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn write_mesh(path: &Path, mesh: &Mesh) {
    let mut bytes = Vec::new();
    write_stl(&mut bytes, mesh).unwrap();
    fs::write(path, bytes).unwrap();
}

fn xyz_text(points: &[Point], nan_lines: usize) -> String {
    let mut lines: Vec<String> = points
        .iter()
        .map(|p| format!("{} {} {}", p[0], p[1], p[2]))
        .collect();
    lines.extend(std::iter::repeat_n("nan nan nan".to_owned(), nan_lines));
    lines.join("\n") + "\n"
}

fn write_xyz(path: &Path, points: &[Point]) {
    fs::write(path, xyz_text(points, 0)).unwrap();
}

fn path_str(path: &Path) -> &str {
    path.to_str().unwrap()
}

fn deviation(dir: &Path, nominal: &Path, scan: &Path, extra: &[&str]) -> Output {
    Command::new(BIN)
        .arg("scan-deviation")
        .arg("--nominal")
        .arg(nominal)
        .arg("--scan")
        .arg(scan)
        .args(DEVIATION_ARGS)
        .arg("--out")
        .arg(dir.join("deviation.ply"))
        .args(extra)
        .output()
        .unwrap()
}

fn register(nominal: &Path, scan: &Path, extra: &[&str]) -> Output {
    Command::new(BIN)
        .arg("scan-register")
        .arg("--scan")
        .arg(scan)
        .arg("--nominal")
        .arg(nominal)
        .args(extra)
        .output()
        .unwrap()
}

fn text(output: &Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    )
}

fn json(output: &Output) -> serde_json::Value {
    serde_json::from_slice(&output.stdout)
        .unwrap_or_else(|e| panic!("stdout is not JSON ({e}): {}", text(output)))
}

fn rotation(data: &serde_json::Value) -> [[f64; 3]; 3] {
    serde_json::from_value(data["transform"]["rotation"].clone())
        .unwrap_or_else(|e| panic!("no transform rotation ({e}): {data:#}"))
}

/// The boss part nominal and a scan of `points` in a fresh directory.
fn boss_case(name: &str, points: &[Point]) -> (PathBuf, PathBuf, PathBuf) {
    let dir = case_dir(name);
    let nominal = dir.join("nominal.stl");
    let scan = dir.join("scan.xyz");
    write_mesh(&nominal, &boss_nominal());
    write_xyz(&scan, points);
    (dir, nominal, scan)
}

// ---------------------------------------------------------------------------------------------
// F-01, F-04, F-07: coverage and rejected-point gates in scan-deviation
// ---------------------------------------------------------------------------------------------

#[test]
fn scan_deviation_complete_scan_of_conforming_part_passes_and_records_zero_rejected() {
    let (dir, nominal, scan) = boss_case("good", &good_points(SPACING));
    let output = deviation(&dir, &nominal, &scan, &[]);
    assert_eq!(output.status.code(), Some(0), "{}", text(&output));
    let output = deviation(&dir, &nominal, &scan, &["--json"]);
    assert_eq!(output.status.code(), Some(0), "{}", text(&output));
    let data = json(&output);
    assert_eq!(data["rejected_non_finite"], 0, "{data:#}");
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn scan_deviation_cropped_scan_of_short_boss_is_inconclusive_and_names_flag() {
    let cropped = points(&boss_part_patches(SPACING, SHORT_BOSS_HEIGHT, false));
    let (dir, nominal, scan) = boss_case("cropped", &cropped);
    let output = deviation(&dir, &nominal, &scan, &[]);
    let all = text(&output);
    assert_eq!(output.status.code(), Some(5), "{all}");
    let line = all
        .lines()
        .find(|line| line.contains("--max-uncovered-percent"))
        .unwrap_or_else(|| panic!("no line names --max-uncovered-percent: {all}"));
    assert!(line.contains("uncovered"), "{line}");
    assert!(line.contains('%'), "{line}");
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn scan_deviation_full_scan_of_short_boss_stays_fail_over_low_coverage() {
    let full = points(&boss_part_patches(SPACING, SHORT_BOSS_HEIGHT, true));
    let (dir, nominal, scan) = boss_case("short-full", &full);
    let output = deviation(&dir, &nominal, &scan, &[]);
    assert_eq!(output.status.code(), Some(3), "{}", text(&output));
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn scan_deviation_bottom_only_scan_is_inconclusive() {
    let bottom: Vec<Point> = good_points(SPACING)
        .into_iter()
        .filter(|p| p[2].abs() < 1e-9)
        .collect();
    let (dir, nominal, scan) = boss_case("bottom", &bottom);
    let output = deviation(&dir, &nominal, &scan, &[]);
    assert_eq!(output.status.code(), Some(5), "{}", text(&output));
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn scan_deviation_single_point_scan_is_inconclusive() {
    let (dir, nominal, scan) = boss_case("one-point", &[[20.0, 15.0, 0.0]]);
    let output = deviation(&dir, &nominal, &scan, &[]);
    assert_eq!(output.status.code(), Some(5), "{}", text(&output));
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn scan_deviation_more_than_one_percent_rejected_points_is_inconclusive_and_recorded() {
    let good = good_points(SPACING);
    let rejected = good.len() / 25;
    let (dir, nominal, scan) = boss_case("nan-many", &good);
    fs::write(&scan, xyz_text(&good, rejected)).unwrap();
    let output = deviation(&dir, &nominal, &scan, &["--json"]);
    assert_eq!(output.status.code(), Some(5), "{}", text(&output));
    let data = json(&output);
    assert_eq!(data["rejected_non_finite"], rejected, "{data:#}");
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn scan_deviation_under_one_percent_rejected_points_still_passes_and_is_recorded() {
    let good = good_points(SPACING);
    let rejected = good.len() / 200;
    assert!(rejected > 0);
    let (dir, nominal, scan) = boss_case("nan-few", &good);
    fs::write(&scan, xyz_text(&good, rejected)).unwrap();
    let output = deviation(&dir, &nominal, &scan, &["--json"]);
    assert_eq!(output.status.code(), Some(0), "{}", text(&output));
    let data = json(&output);
    assert_eq!(data["rejected_non_finite"], rejected, "{data:#}");
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn scan_deviation_complete_scan_of_part_without_thin_fin_is_inconclusive() {
    let dir = case_dir("no-fin");
    let nominal = dir.join("fin.stl");
    let scan = dir.join("no_fin.xyz");
    write_mesh(&nominal, &fin_nominal());
    write_xyz(&scan, &points(&fin_part_patches(SPACING, false)));
    let output = deviation(&dir, &nominal, &scan, &[]);
    assert_eq!(output.status.code(), Some(5), "{}", text(&output));
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn scan_deviation_complete_scan_of_part_with_fin_passes() {
    let dir = case_dir("with-fin");
    let nominal = dir.join("fin.stl");
    let scan = dir.join("fin.xyz");
    write_mesh(&nominal, &fin_nominal());
    write_xyz(&scan, &points(&fin_part_patches(SPACING, true)));
    let output = deviation(&dir, &nominal, &scan, &[]);
    assert_eq!(output.status.code(), Some(0), "{}", text(&output));
    let _ = fs::remove_dir_all(dir);
}

/// The conforming scan with a 1 mm bump on the plate top. The bump points sit at indices that
/// a 200-point stride sample (index % stride == 0) skips, as in the audit's `bump.xyz`.
fn bump_scan() -> Vec<Point> {
    let in_bump = |p: &Point| {
        (p[2] - PLATE[2]).abs() < 1e-9 && (10.0..12.0).contains(&p[0]) && (5.0..7.0).contains(&p[1])
    };
    let (mut scan, bump): (Vec<Point>, Vec<Point>) =
        good_points(SPACING).into_iter().partition(|p| !in_bump(p));
    assert_eq!(bump.len(), 4, "bump region holds 2 x 2 grid nodes");
    let stride = (scan.len() + bump.len()).div_ceil(200);
    for (k, p) in bump.into_iter().enumerate() {
        let index = (k + 1) * 3 * stride + 1;
        assert_ne!(index % stride, 0);
        scan.insert(index, [p[0], p[1], PLATE[2] + 1.0]);
    }
    scan
}

#[test]
fn scan_deviation_two_hundred_point_sample_without_the_bump_is_not_pass() {
    let (dir, nominal, scan) = boss_case("bump", &bump_scan());
    let full = deviation(&dir, &nominal, &scan, &[]);
    assert_eq!(full.status.code(), Some(3), "{}", text(&full));
    let sampled = deviation(&dir, &nominal, &scan, &["--sample-points", "200"]);
    assert_ne!(sampled.status.code(), Some(0), "{}", text(&sampled));
    assert!(
        matches!(sampled.status.code(), Some(3 | 5)),
        "{}",
        text(&sampled)
    );
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn scan_deviation_max_uncovered_percent_moves_the_limit_and_is_recorded() {
    let cropped = points(&boss_part_patches(SPACING, SHORT_BOSS_HEIGHT, false));
    let (dir, nominal, scan) = boss_case("flag", &cropped);
    let output = deviation(&dir, &nominal, &scan, &["--max-uncovered-percent", "50"]);
    assert_eq!(output.status.code(), Some(0), "{}", text(&output));

    let bottom: Vec<Point> = good_points(SPACING)
        .into_iter()
        .filter(|p| p[2].abs() < 1e-9)
        .collect();
    write_xyz(&scan, &bottom);
    let output = deviation(&dir, &nominal, &scan, &["--max-uncovered-percent", "50"]);
    assert_eq!(output.status.code(), Some(5), "{}", text(&output));

    write_xyz(&scan, &good_points(SPACING));
    let output = deviation(
        &dir,
        &nominal,
        &scan,
        &["--max-uncovered-percent", "37.5", "--json"],
    );
    assert_eq!(output.status.code(), Some(0), "{}", text(&output));
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("37.5"), "limit not recorded: {stdout}");
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn scan_deviation_max_uncovered_percent_is_in_the_cli_surface_and_the_docs() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..");
    let surface: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(root.join("schema/cli-surface.json")).unwrap())
            .unwrap();
    assert_eq!(
        surface["commands"]["scan-deviation"]["flags"]["max-uncovered-percent"], true,
        "{:#}",
        surface["commands"]["scan-deviation"]
    );
    let docs = fs::read_to_string(root.join("references/validation.md")).unwrap();
    assert!(docs.contains("--max-uncovered-percent"));
}

// ---------------------------------------------------------------------------------------------
// F-06: --transform validation and binding to the registration record
// ---------------------------------------------------------------------------------------------

fn transform_file(dir: &Path, name: &str, value: &serde_json::Value) -> PathBuf {
    let path = dir.join(name);
    fs::write(&path, value.to_string()).unwrap();
    path
}

fn identity_transform() -> serde_json::Value {
    serde_json::json!({
        "rotation": [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
        "translation_mm": [0.0, 0.0, 0.0]
    })
}

#[test]
fn scan_deviation_transform_that_is_not_a_proper_rotation_is_usage_error() {
    let full = points(&boss_part_patches(SPACING, SHORT_BOSS_HEIGHT, true));
    let (dir, nominal, scan) = boss_case("bad-transform", &full);
    // Without a transform this scan fails (control in the short-boss test); a zero matrix
    // collapsed it to one point and passed.
    let zero = transform_file(
        &dir,
        "zero.json",
        &serde_json::json!({"rotation": [[0, 0, 0], [0, 0, 0], [0, 0, 0]], "translation_mm": [20, 15, 0]}),
    );
    let output = deviation(&dir, &nominal, &scan, &["--transform", path_str(&zero)]);
    assert_eq!(output.status.code(), Some(4), "{}", text(&output));

    write_xyz(&scan, &good_points(SPACING));
    let mirror = transform_file(
        &dir,
        "mirror.json",
        &serde_json::json!({"rotation": [[1, 0, 0], [0, 1, 0], [0, 0, -1]], "translation_mm": [0, 0, 0]}),
    );
    let output = deviation(&dir, &nominal, &scan, &["--transform", path_str(&mirror)]);
    assert_eq!(output.status.code(), Some(4), "{}", text(&output));

    let scaled = transform_file(
        &dir,
        "scaled.json",
        &serde_json::json!({"rotation": [[0.99, 0, 0], [0, 0.99, 0], [0, 0, 0.99]], "translation_mm": [0, 0, 0]}),
    );
    let output = deviation(&dir, &nominal, &scan, &["--transform", path_str(&scaled)]);
    assert_eq!(output.status.code(), Some(4), "{}", text(&output));
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn scan_deviation_accepts_proper_rotation_and_notes_missing_hashes() {
    let (s, c) = 30_f64.to_radians().sin_cos();
    let r = [[c, -s, 0.0], [s, c, 0.0], [0.0, 0.0, 1.0]];
    let t = [5.0, -3.0, 2.0];
    // The scan is stored in a frame where nominal = R * scan + t, so scan = R^T (nominal - t).
    let moved: Vec<Point> = good_points(SPACING)
        .into_iter()
        .map(|p| {
            let q = [p[0] - t[0], p[1] - t[1], p[2] - t[2]];
            std::array::from_fn(|i| (0..3).map(|k| r[k][i] * q[k]).sum())
        })
        .collect();
    let (dir, nominal, scan) = boss_case("proper-rotation", &moved);
    let transform = transform_file(
        &dir,
        "rotation.json",
        &serde_json::json!({"rotation": r, "translation_mm": t}),
    );
    let output = deviation(
        &dir,
        &nominal,
        &scan,
        &["--transform", path_str(&transform)],
    );
    assert_eq!(output.status.code(), Some(0), "{}", text(&output));
    assert!(
        text(&output).contains("NOTE"),
        "a transform without hashes prints a NOTE: {}",
        text(&output)
    );
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn scan_deviation_accepts_scan_register_outputs_with_matching_hashes() {
    let (dir, nominal, scan) = boss_case("register-record", &good_points(SPACING));
    let result = dir.join("register-result.json");
    let registered = register(
        &nominal,
        &scan,
        &["--json", "--result-json", path_str(&result)],
    );
    assert_eq!(registered.status.code(), Some(0), "{}", text(&registered));
    let output = deviation(&dir, &nominal, &scan, &["--transform", path_str(&result)]);
    assert_eq!(
        output.status.code(),
        Some(0),
        "--result-json file: {}",
        text(&output)
    );
    let stdout_record = dir.join("register-stdout.json");
    fs::write(&stdout_record, &registered.stdout).unwrap();
    let output = deviation(
        &dir,
        &nominal,
        &scan,
        &["--transform", path_str(&stdout_record)],
    );
    assert_eq!(
        output.status.code(),
        Some(0),
        "--json output: {}",
        text(&output)
    );
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn scan_deviation_rejects_registration_record_for_other_scan_or_nominal() {
    let (dir, nominal, scan) = boss_case("register-hash", &good_points(SPACING));
    let result = dir.join("register-result.json");
    let registered = register(&nominal, &scan, &["--result-json", path_str(&result)]);
    assert_eq!(registered.status.code(), Some(0), "{}", text(&registered));

    // Same points, different bytes: a comment line changes the scan's sha256.
    let other_scan = dir.join("other.xyz");
    let mut bytes = fs::read(&scan).unwrap();
    bytes.extend_from_slice(b"# another export\n");
    fs::write(&other_scan, bytes).unwrap();
    let output = deviation(
        &dir,
        &nominal,
        &other_scan,
        &["--transform", path_str(&result)],
    );
    assert_eq!(output.status.code(), Some(4), "{}", text(&output));

    // Same mesh, different bytes: the binary STL header changes the nominal's sha256.
    let other_nominal = dir.join("other.stl");
    let mut bytes = fs::read(&nominal).unwrap();
    bytes[0] = b'X';
    fs::write(&other_nominal, bytes).unwrap();
    let output = deviation(
        &dir,
        &other_nominal,
        &scan,
        &["--transform", path_str(&result)],
    );
    assert_eq!(output.status.code(), Some(4), "{}", text(&output));
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn scan_deviation_transform_from_inconclusive_or_failed_registration_cannot_pass() {
    let (dir, nominal, scan) = boss_case("register-verdict", &good_points(SPACING));
    let with_verdict = |verdict: &str| {
        transform_file(
            &dir,
            &format!("{verdict}.json"),
            &serde_json::json!({"verdict": verdict, "transform": identity_transform()}),
        )
    };
    let inconclusive = with_verdict("INCONCLUSIVE");
    let output = deviation(
        &dir,
        &nominal,
        &scan,
        &["--transform", path_str(&inconclusive)],
    );
    assert_eq!(output.status.code(), Some(5), "{}", text(&output));

    let failed = with_verdict("FAIL");
    let output = deviation(&dir, &nominal, &scan, &["--transform", path_str(&failed)]);
    assert_eq!(output.status.code(), Some(5), "{}", text(&output));

    // Negative control: the same file from a PASS registration still passes.
    let passed = with_verdict("PASS");
    let output = deviation(&dir, &nominal, &scan, &["--transform", path_str(&passed)]);
    assert_eq!(output.status.code(), Some(0), "{}", text(&output));

    // FAIL still wins over INCONCLUSIVE.
    write_xyz(&scan, &bump_scan());
    let output = deviation(
        &dir,
        &nominal,
        &scan,
        &["--transform", path_str(&inconclusive)],
    );
    assert_eq!(output.status.code(), Some(3), "{}", text(&output));
    let _ = fs::remove_dir_all(dir);
}

// ---------------------------------------------------------------------------------------------
// F-08, F-12: scan-register unmatched-point gate and start poses
// ---------------------------------------------------------------------------------------------

#[test]
fn scan_register_xyz_scan_turned_180_degrees_is_inconclusive_naming_unmatched() {
    let turned: Vec<Point> = good_points(SPACING).into_iter().map(rot180).collect();
    let (dir, nominal, scan) = boss_case("reg-rot180", &turned);
    let output = register(&nominal, &scan, &["--json"]);
    assert_eq!(output.status.code(), Some(5), "{}", text(&output));
    let data = json(&output);
    assert_eq!(data["verdict"], "INCONCLUSIVE", "{data:#}");
    assert!(data["unmatched_points"].as_u64().unwrap() > 0, "{data:#}");
    let output = register(&nominal, &scan, &[]);
    let all = text(&output);
    assert_eq!(output.status.code(), Some(5), "{all}");
    assert!(
        all.lines()
            .any(|line| line.contains("INCONCLUSIVE") && line.contains("unmatched")),
        "the INCONCLUSIVE line names the unmatched share: {all}"
    );
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn scan_register_mirrored_xyz_scan_is_inconclusive() {
    let mirrored: Vec<Point> = good_points(SPACING).into_iter().map(mirror_x).collect();
    let (dir, nominal, scan) = boss_case("reg-mirror", &mirrored);
    let output = register(&nominal, &scan, &["--json"]);
    assert_eq!(output.status.code(), Some(5), "{}", text(&output));
    assert_eq!(json(&output)["verdict"], "INCONCLUSIVE");
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn scan_register_unmatched_gate_holds_under_lower_overlap_fraction() {
    let turned: Vec<Point> = good_points(SPACING).into_iter().map(rot180).collect();
    let (dir, nominal, scan) = boss_case("reg-overlap", &turned);
    let output = register(&nominal, &scan, &["--json", "--overlap-fraction", "0.5"]);
    assert_eq!(output.status.code(), Some(5), "{}", text(&output));
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn scan_register_conforming_xyz_scan_passes_with_and_without_one_outlier() {
    let mut good = good_points(SPACING);
    let (dir, nominal, scan) = boss_case("reg-good", &good);
    let output = register(&nominal, &scan, &["--json"]);
    assert_eq!(output.status.code(), Some(0), "{}", text(&output));
    let data = json(&output);
    assert_eq!(data["verdict"], "PASS", "{data:#}");
    assert_eq!(data["unmatched_points"], 0, "{data:#}");

    // One stray point 10 mm above the boss top: a small share of outliers is tolerated.
    good.push([20.0, 15.0, PLATE[2] + BOSS_HEIGHT + 10.0]);
    write_xyz(&scan, &good);
    let output = register(&nominal, &scan, &["--json"]);
    assert_eq!(output.status.code(), Some(0), "{}", text(&output));
    let data = json(&output);
    assert_eq!(data["verdict"], "PASS", "{data:#}");
    assert_eq!(data["unmatched_points"], 1, "{data:#}");
    let _ = fs::remove_dir_all(dir);
}

fn stl_register(name: &str, map: impl Fn(Point) -> Point) -> Output {
    let dir = case_dir(name);
    let nominal = dir.join("nominal.stl");
    let scan = dir.join("scan.stl");
    write_mesh(&nominal, &boss_nominal());
    write_mesh(
        &scan,
        &stl_scan(&boss_part_patches(STL_SPACING, BOSS_HEIGHT, true), map),
    );
    let output = register(&nominal, &scan, &["--json"]);
    let _ = fs::remove_dir_all(dir);
    output
}

#[test]
fn scan_register_stl_scan_already_in_nominal_pose_passes() {
    let output = stl_register("reg-stl-pose", |p| p);
    assert_eq!(output.status.code(), Some(0), "{}", text(&output));
    let data = json(&output);
    assert_eq!(data["verdict"], "PASS", "{data:#}");
    let r = rotation(&data);
    assert!(r[0][0] > 0.0 && r[1][1] > 0.0 && r[2][2] > 0.0, "{data:#}");
}

#[test]
fn scan_register_stl_scan_turned_180_degrees_finds_the_half_turn() {
    let output = stl_register("reg-stl-rot180", rot180);
    assert_eq!(output.status.code(), Some(0), "{}", text(&output));
    let data = json(&output);
    assert_eq!(data["verdict"], "PASS", "{data:#}");
    let r = rotation(&data);
    assert!(
        r[0][0] < 0.0 && r[1][1] < 0.0 && r[2][2] > 0.0,
        "expected a 180 degree turn about z: {data:#}"
    );
}

#[test]
fn scan_register_mirrored_stl_scan_does_not_pass() {
    let output = stl_register("reg-stl-mirror", mirror_x);
    assert_eq!(output.status.code(), Some(5), "{}", text(&output));
}
