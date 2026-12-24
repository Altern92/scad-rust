#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! Acceptance tests for audit 06 (task 216): F-03 and F-09 in `check-step`, F-10 and the R14 item of
//! F-13 in `pmi`.
//!
//! Exit codes come from `scad-modeler/schema/cli-surface.json`: `check-step` and `pmi` map PASS to 0,
//! FAIL to 3 and INCONCLUSIVE to 5. Every STL is built in the test (no OpenSCAD) except
//! `check_step_fails_openscad_rendered_hole_plate`, which skips when `OPENSCAD` is not set.

use std::{
    collections::{HashMap, HashSet},
    fs,
    path::{Path, PathBuf},
    process::{Command, Output},
};

struct Scratch(PathBuf);

impl Scratch {
    fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!(
            "scad-audit06-{tag}-{}-{}",
            std::process::id(),
            scad_core::unique_suffix()
        ));
        fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    fn path(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn bin() -> Command {
    Command::new(env!("CARGO_BIN_EXE_scad-check"))
}

fn text(output: &Output) -> String {
    format!(
        "stdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    )
}

fn check_step(step: &Path, stl: &Path) -> Output {
    bin()
        .args(["check-step", "--step"])
        .arg(step)
        .arg("--stl")
        .arg(stl)
        .output()
        .unwrap()
}

fn export_box_step(step: &Path, size: [&str; 3]) {
    let out = bin()
        .args(["export-step", "--output"])
        .arg(step)
        .arg("--box-mm")
        .args(size)
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(0), "{}", text(&out));
}

fn export_stl_step(stl: &Path, step: &Path) {
    let out = bin()
        .args(["export-step", "--stl"])
        .arg(stl)
        .args(["--deviation-mm", "0.01", "--output"])
        .arg(step)
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(0), "{}", text(&out));
}

fn write_stl(path: &Path, mesh: &scad_mesh::Mesh) {
    scad_mesh::write_stl(&mut fs::File::create(path).unwrap(), mesh).unwrap();
}

/// A planar triangulation in (u, v) that is extruded along w into a closed solid.
/// Cells that share an edge share every vertex on it, so the extrusion is watertight.
#[derive(Default)]
struct Plane {
    points: Vec<[f64; 2]>,
    index: HashMap<(u64, u64), usize>,
    triangles: Vec<[usize; 3]>,
}

fn key(value: f64) -> u64 {
    // `+ 0.0` maps -0.0 to +0.0 so both share a key.
    ((value * 1.0e9).round() + 0.0).to_bits()
}

fn on_segment(p: [f64; 2], a: [f64; 2], b: [f64; 2]) -> bool {
    let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
    let (px, py) = (p[0] - a[0], p[1] - a[1]);
    let length_squared = dx * dx + dy * dy;
    let cross = dx * py - dy * px;
    let dot = dx * px + dy * py;
    cross.abs() <= 1.0e-9 * length_squared.sqrt()
        && dot >= -1.0e-12
        && dot <= length_squared + 1.0e-12
}

impl Plane {
    fn point(&mut self, p: [f64; 2]) -> usize {
        let k = (key(p[0]), key(p[1]));
        if let Some(&id) = self.index.get(&k) {
            return id;
        }
        self.points.push(p);
        self.index.insert(k, self.points.len() - 1);
        self.points.len() - 1
    }

    /// Square cell (centre, half side) minus a regular n-gon whose vertices sit at k*360/n degrees,
    /// where OpenSCAD puts the vertices of `cylinder(r = radius, $fn = n)`.
    fn holed_square(&mut self, centre: [f64; 2], half: f64, radius: f64, n: usize) {
        assert_eq!(n % 8, 0, "rays must hit the square corners");
        let mut inner = Vec::new();
        let mut outer = Vec::new();
        for k in 0..n {
            let angle = std::f64::consts::TAU * k as f64 / n as f64;
            let (s, c) = angle.sin_cos();
            inner.push(self.point([centre[0] + radius * c, centre[1] + radius * s]));
            let t = half / c.abs().max(s.abs());
            let mut p = [centre[0] + t * c, centre[1] + t * s];
            if c.abs() >= s.abs() - 1.0e-12 {
                p[0] = centre[0] + half * c.signum();
            }
            if s.abs() >= c.abs() - 1.0e-12 {
                p[1] = centre[1] + half * s.signum();
            }
            outer.push(self.point(p));
        }
        for (k, (&a, &b)) in inner.iter().zip(&outer).enumerate() {
            let (next_a, next_b) = (inner[(k + 1) % n], outer[(k + 1) % n]);
            self.triangles.push([a, b, next_b]);
            self.triangles.push([a, next_b, next_a]);
        }
    }

    /// Convex cells (counter-clockwise corners), each fanned from its corner average. All corners are
    /// registered first, so a corner that lies on another cell's edge becomes a vertex of both.
    fn convex_cells(&mut self, cells: &[Vec<[f64; 2]>]) {
        for cell in cells {
            for &corner in cell {
                self.point(corner);
            }
        }
        for cell in cells {
            let count = cell.len();
            let mut ring: Vec<usize> = (0..self.points.len())
                .filter(|&id| {
                    (0..count).any(|e| on_segment(self.points[id], cell[e], cell[(e + 1) % count]))
                })
                .collect();
            let centre = [
                cell.iter().map(|p| p[0]).sum::<f64>() / count as f64,
                cell.iter().map(|p| p[1]).sum::<f64>() / count as f64,
            ];
            let angle = |id: usize, points: &[[f64; 2]]| {
                (points[id][1] - centre[1]).atan2(points[id][0] - centre[0])
            };
            ring.sort_by(|&a, &b| {
                angle(a, &self.points)
                    .partial_cmp(&angle(b, &self.points))
                    .unwrap()
            });
            let middle = self.point(centre);
            for (k, &a) in ring.iter().enumerate() {
                self.triangles.push([middle, a, ring[(k + 1) % ring.len()]]);
            }
        }
    }

    /// Extrude from w0 to w1; `map` turns (u, v, w) into (x, y, z) and must keep orientation.
    fn solid(&self, w0: f64, w1: f64, map: impl Fn([f64; 3]) -> [f64; 3]) -> scad_mesh::Mesh {
        let n = self.points.len();
        let mut vertices: Vec<[f64; 3]> =
            self.points.iter().map(|p| map([p[0], p[1], w0])).collect();
        vertices.extend(self.points.iter().map(|p| map([p[0], p[1], w1])));
        let edges: HashSet<(usize, usize)> = self
            .triangles
            .iter()
            .flat_map(|t| [(t[0], t[1]), (t[1], t[2]), (t[2], t[0])])
            .collect();
        let mut faces = Vec::new();
        for t in &self.triangles {
            faces.push([t[0], t[2], t[1]]);
            faces.push([t[0] + n, t[1] + n, t[2] + n]);
        }
        for t in &self.triangles {
            for (a, b) in [(t[0], t[1]), (t[1], t[2]), (t[2], t[0])] {
                if !edges.contains(&(b, a)) {
                    faces.push([a, b, b + n]);
                    faces.push([a, b + n, a + n]);
                }
            }
        }
        scad_mesh::Mesh {
            vertices,
            faces: faces
                .into_iter()
                .map(|f| f.map(|i| u32::try_from(i).unwrap()))
                .collect(),
        }
    }
}

fn rect(x0: f64, y0: f64, x1: f64, y1: f64) -> Vec<[f64; 2]> {
    vec![[x0, y0], [x1, y0], [x1, y1], [x0, y1]]
}

fn identity(p: [f64; 3]) -> [f64; 3] {
    p
}

/// The 100 x 100 x 1 plate of `repro/06/step.sh`, at the origin like `export-step --box-mm`.
fn plate() -> scad_mesh::Mesh {
    let mut plane = Plane::default();
    plane.convex_cells(&[rect(0.0, 0.0, 100.0, 100.0)]);
    plane.solid(0.0, 1.0, identity)
}

/// `difference(){cube([100,100,1]); translate([50,50,-1]) cylinder(d=5,h=3,$fn=64);}`
fn plate_with_centre_hole_d5() -> scad_mesh::Mesh {
    let mut plane = Plane::default();
    plane.holed_square([50.0, 50.0], 50.0, 2.5, 64);
    plane.solid(0.0, 1.0, identity)
}

/// `for(x=[20,80],y=[20,80]) translate([x,y,-1]) cylinder(d=8,h=3,$fn=64)` cut from the plate.
fn plate_with_four_holes_d8() -> scad_mesh::Mesh {
    let mut plane = Plane::default();
    for centre in [[20.0, 20.0], [80.0, 20.0], [20.0, 80.0], [80.0, 80.0]] {
        plane.holed_square(centre, 20.0, 4.0, 64);
    }
    plane.convex_cells(&[
        rect(40.0, 0.0, 60.0, 100.0),
        rect(0.0, 40.0, 40.0, 60.0),
        rect(60.0, 40.0, 100.0, 60.0),
    ]);
    plane.solid(0.0, 1.0, identity)
}

/// `translate([10,49,-1]) cube([80,2,3])` cut from the plate.
fn plate_with_slot_80x2() -> scad_mesh::Mesh {
    let mut plane = Plane::default();
    plane.convex_cells(&[
        rect(0.0, 0.0, 100.0, 49.0),
        rect(0.0, 51.0, 100.0, 100.0),
        rect(0.0, 49.0, 10.0, 51.0),
        rect(90.0, 49.0, 100.0, 51.0),
    ]);
    plane.solid(0.0, 1.0, identity)
}

/// The plate with nine blind slits 0.1 mm wide and 0.9 mm deep from the top face, running the full
/// length in y, centred at x = 30, 35, ..., 70. No through hole (genus 0, like the box), the AABB is
/// unchanged, the centroid moves well under 0.01 mm and the volume drops by 9 * 0.1 * 0.9 * 100 = 81 mm^3,
/// inside today's bound (204 mm^3 for this plate, `step.log`). The surface area grows by about
/// 9 * 2 * 0.9 * 100 = 1620 mm^2 of slit walls on a 20400 mm^2 plate, so only the area comparison sees it.
fn plate_with_blind_slits() -> scad_mesh::Mesh {
    let mut edges = vec![0.0];
    for i in 0..9 {
        let centre = 30.0 + 5.0 * f64::from(i);
        edges.push(centre - 0.05);
        edges.push(centre + 0.05);
    }
    edges.push(100.0);
    let mut cells = vec![rect(0.0, 0.0, 100.0, 0.1)];
    for tooth in edges.chunks(2) {
        cells.push(rect(tooth[0], 0.1, tooth[1], 1.0));
    }
    let mut plane = Plane::default();
    plane.convex_cells(&cells);
    // The profile lies in (x, z); w runs along -y. (u, v, w) -> (u, 100 - w, v) keeps orientation.
    plane.solid(0.0, 100.0, |p| [p[0], 100.0 - p[2], p[1]])
}

/// A regular n-gon prism with vertices on the axis extremes (n is a multiple of 4).
fn ngon_prism(radius: f64, height: f64, n: usize) -> scad_mesh::Mesh {
    assert_eq!(n % 4, 0);
    let ring: Vec<[f64; 2]> = (0..n)
        .map(|k| {
            let (s, c) = (std::f64::consts::TAU * k as f64 / n as f64).sin_cos();
            [radius * c, radius * s]
        })
        .collect();
    let mut plane = Plane::default();
    plane.convex_cells(&[ring]);
    plane.solid(0.0, height, identity)
}

/// A 20 x 20 x 10 box whose four vertical edges are rounded with r = 3, each quarter circle cut into
/// `segments` facets whose end points lie on the faces, so the AABB stays 20 x 20 x 10.
fn filleted_box(segments: usize) -> scad_mesh::Mesh {
    let (size, radius) = (20.0, 3.0);
    let corners = [
        ([size - radius, radius], -90.0_f64),
        ([size - radius, size - radius], 0.0),
        ([radius, size - radius], 90.0),
        ([radius, radius], 180.0),
    ];
    let mut ring = Vec::new();
    for (centre, start) in corners {
        for k in 0..=segments {
            let angle = (start + 90.0 * k as f64 / segments as f64).to_radians();
            let (s, c) = angle.sin_cos();
            ring.push([centre[0] + radius * c, centre[1] + radius * s]);
        }
    }
    let mut plane = Plane::default();
    plane.convex_cells(&[ring]);
    plane.solid(0.0, 10.0, identity)
}

fn plate_step(scratch: &Scratch) -> PathBuf {
    let step = scratch.path("plate.step");
    export_box_step(&step, ["100", "100", "1"]);
    step
}

fn assert_check_step(step: &Path, stl: &Path, expected: i32, label: &str) {
    let out = check_step(step, stl);
    assert_eq!(out.status.code(), Some(expected), "{label}: {}", text(&out));
}

// ---------------------------------------------------------------- F-03

#[test]
fn check_step_plate_matches_its_own_box_step() {
    let scratch = Scratch::new("same");
    let step = plate_step(&scratch);
    let stl = scratch.path("same.stl");
    write_stl(&stl, &plate());
    assert_check_step(&step, &stl, 0, "same plate");
}

#[test]
fn check_step_fails_plate_with_centre_hole_d5() {
    let scratch = Scratch::new("hole5");
    let step = plate_step(&scratch);
    let stl = scratch.path("hole5.stl");
    write_stl(&stl, &plate_with_centre_hole_d5());
    assert_check_step(&step, &stl, 3, "centre hole d=5");
}

#[test]
fn check_step_fails_plate_with_four_holes_d8() {
    let scratch = Scratch::new("holes4x8");
    let step = plate_step(&scratch);
    let stl = scratch.path("holes4x8.stl");
    write_stl(&stl, &plate_with_four_holes_d8());
    assert_check_step(&step, &stl, 3, "four holes d=8");
}

#[test]
fn check_step_fails_plate_with_through_slot_80x2() {
    let scratch = Scratch::new("slot");
    let step = plate_step(&scratch);
    let stl = scratch.path("slot.stl");
    write_stl(&stl, &plate_with_slot_80x2());
    assert_check_step(&step, &stl, 3, "slot 80x2");
}

#[test]
fn check_step_fails_plate_whose_surface_area_alone_differs() {
    let scratch = Scratch::new("slits");
    let step = plate_step(&scratch);
    let stl = scratch.path("slits.stl");
    write_stl(&stl, &plate_with_blind_slits());
    assert_check_step(&step, &stl, 3, "blind slits, same genus");
}

#[test]
fn check_step_passes_analytic_cylinder_with_coarse_and_fine_tessellation() {
    let scratch = Scratch::new("cylinder");
    // r = 3, h = 8, axis z from the origin (fixture of `truck_imports_analytic_cylinder_...`).
    let step = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../scad-checks/tests/fixtures/step/analytic-cylinder.step");
    for n in [32, 256] {
        let stl = scratch.path(&format!("cylinder-{n}.stl"));
        write_stl(&stl, &ngon_prism(3.0, 8.0, n));
        assert_check_step(&step, &stl, 0, &format!("cylinder $fn={n}"));
    }
}

#[test]
fn check_step_passes_filleted_box_with_coarse_and_fine_tessellation() {
    let scratch = Scratch::new("fillet");
    let source = scratch.path("fillet-16.stl");
    write_stl(&source, &filleted_box(16));
    let step = scratch.path("fillet.step");
    export_stl_step(&source, &step);
    for segments in [4, 48] {
        let stl = scratch.path(&format!("fillet-{segments}.stl"));
        write_stl(&stl, &filleted_box(segments));
        assert_check_step(
            &step,
            &stl,
            0,
            &format!("fillet with {segments} facets per quarter"),
        );
    }
}

#[test]
fn check_step_fails_openscad_rendered_hole_plate() {
    let Some(openscad) = std::env::var_os("OPENSCAD") else {
        assert_ne!(
            std::env::var("SCAD_TEST_REQUIRE_TOOLS").as_deref(),
            Ok("1"),
            "check_step_fails_openscad_rendered_hole_plate: OPENSCAD is required"
        );
        eprintln!("SKIP check_step_fails_openscad_rendered_hole_plate: OPENSCAD is not set");
        return;
    };
    let scratch = Scratch::new("openscad");
    let step = plate_step(&scratch);
    for (name, source, expected) in [
        ("same", "cube([100,100,1]);\n", 0),
        (
            "hole5",
            "$fn=64; difference(){cube([100,100,1]); translate([50,50,-1]) cylinder(d=5,h=3);}\n",
            3,
        ),
    ] {
        let scad = scratch.path(&format!("{name}.scad"));
        let stl = scratch.path(&format!("{name}.stl"));
        fs::write(&scad, source).unwrap();
        let rendered = Command::new(&openscad)
            .arg("-o")
            .arg(&stl)
            .arg(&scad)
            .output()
            .unwrap();
        assert!(rendered.status.success(), "{}", text(&rendered));
        assert_check_step(&step, &stl, expected, name);
    }
}

// ---------------------------------------------------------------- F-09

fn cube_with_gvp(scratch: &Scratch) -> (PathBuf, PathBuf) {
    let mut plane = Plane::default();
    plane.convex_cells(&[rect(0.0, 0.0, 10.0, 10.0)]);
    let stl = scratch.path("cube.stl");
    write_stl(&stl, &plane.solid(0.0, 10.0, identity));
    let step = scratch.path("cube.step");
    export_stl_step(&stl, &step);
    (step, stl)
}

/// Adds a second `PRODUCT_DEFINITION_SHAPE` with the same arguments as the one already in the file,
/// before the last `ENDSEC;` (as `repro/06/gvp.sh` does).
fn with_second_product_definition_shape(step: &str) -> String {
    let marker = "PRODUCT_DEFINITION_SHAPE(";
    assert_eq!(step.matches(marker).count(), 1, "{step}");
    let start = step.find(marker).unwrap();
    let end = start + step[start..].find(';').unwrap();
    let mut changed = step.to_owned();
    let data_end = changed.rfind("ENDSEC;").unwrap();
    changed.insert_str(data_end, &format!("#999001={};\n", &step[start..end]));
    changed
}

fn with_wrong_declared_volume(step: &str) -> String {
    let start =
        step.find("VOLUME_MEASURE(").expect("exported GVP volume") + "VOLUME_MEASURE(".len();
    let end = start + step[start..].find(')').unwrap();
    let volume: f64 = step[start..end].parse().unwrap();
    let mut changed = step.to_owned();
    changed.replace_range(start..end, &format!("{:.12}", volume * 1.5));
    changed
}

#[test]
fn check_step_declared_gvp_not_compared_is_inconclusive() {
    let scratch = Scratch::new("gvp");
    let (step, stl) = cube_with_gvp(&scratch);
    let source = fs::read_to_string(&step).unwrap();
    for (label, changed) in [
        ("correct GVP", with_second_product_definition_shape(&source)),
        (
            "wrong declared volume",
            with_second_product_definition_shape(&with_wrong_declared_volume(&source)),
        ),
    ] {
        let path = scratch.path("two-shapes.step");
        fs::write(&path, changed).unwrap();
        let out = check_step(&path, &stl);
        let all = text(&out);
        assert_eq!(out.status.code(), Some(5), "{label}: {all}");
        assert!(all.contains("NOT CHECKED gvp:"), "{label}: {all}");
        assert!(all.contains("multi-product file"), "{label}: {all}");
    }
}

#[test]
fn check_step_gvp_controls_keep_today_results() {
    let scratch = Scratch::new("gvp-controls");
    let (step, stl) = cube_with_gvp(&scratch);
    assert_check_step(&step, &stl, 0, "untouched GVP");
    let source = fs::read_to_string(&step).unwrap();
    let wrong = scratch.path("wrong.step");
    fs::write(&wrong, with_wrong_declared_volume(&source)).unwrap();
    let out = check_step(&wrong, &stl);
    assert_eq!(out.status.code(), Some(3), "wrong volume: {}", text(&out));
    assert!(text(&out).contains("FAIL gvp volume"), "{}", text(&out));
    // A file without any GVP keeps today's PASS, even with a second product shape.
    let plate_step = plate_step(&scratch);
    let plate_stl = scratch.path("plate.stl");
    write_stl(&plate_stl, &plate());
    let no_gvp = scratch.path("no-gvp-two-shapes.step");
    fs::write(
        &no_gvp,
        with_second_product_definition_shape(&fs::read_to_string(&plate_step).unwrap()),
    )
    .unwrap();
    assert_check_step(&no_gvp, &plate_stl, 0, "no GVP, two product shapes");
}

// ---------------------------------------------------------------- F-10

// Text of `repro/06/pmi/ok.stp`.
const OK_STP: &str = "ISO-10303-21;
HEADER;
FILE_DESCRIPTION(('ascii'),'2;1');
ENDSEC;
DATA;
#1=PRODUCT_DEFINITION_SHAPE('','',#2);
#2=PRODUCT_DEFINITION('','',#3,#4);
#10=SHAPE_ASPECT('face','',#1,.T.);
#11=LENGTH_MEASURE_WITH_UNIT(LENGTH_MEASURE(0.05),#12);
#12=(LENGTH_UNIT()NAMED_UNIT(*)SI_UNIT(.MILLI.,.METRE.));
#20=FLATNESS_TOLERANCE('flat','',#11,#10);
ENDSEC;
END-ISO-10303-21;
";

// Text of `repro/06/pmi/perp.stp`: a perpendicularity without a datum system (FAIL).
const PERP_STP: &str = "ISO-10303-21;
HEADER;
FILE_DESCRIPTION(('ascii'),'2;1');
ENDSEC;
DATA;
#1=PRODUCT_DEFINITION_SHAPE('','',#2);
#2=PRODUCT_DEFINITION('','',#3,#4);
#10=SHAPE_ASPECT('face','',#1,.T.);
#11=LENGTH_MEASURE_WITH_UNIT(LENGTH_MEASURE(0.05),#12);
#12=(LENGTH_UNIT()NAMED_UNIT(*)SI_UNIT(.MILLI.,.METRE.));
#20=PERPENDICULARITY_TOLERANCE('perp','',#11,#10);
ENDSEC;
END-ISO-10303-21;
";

// Text of `repro/06/pmi/desc_ØØØØØ.stp`: crashed with exit 1.
const CRASH_STP: &str = "ISO-10303-21;
HEADER;
ENDSEC;
DATA;
#1=PRODUCT('p1','p1','ØØØØØ');
ENDSEC;
END-ISO-10303-21;
";

fn pmi(scratch: &Scratch, name: &str, content: &str) -> Output {
    let path = scratch.path(name);
    fs::write(&path, content).unwrap();
    bin().arg("pmi").arg(&path).output().unwrap()
}

#[test]
fn pmi_non_ascii_string_does_not_crash() {
    let scratch = Scratch::new("pmi-crash");
    let out = pmi(&scratch, "desc.stp", CRASH_STP);
    let all = text(&out);
    // No semantic PMI in the file: INCONCLUSIVE, like the `ØØØØØØ` case in `pmi.log`.
    assert_eq!(out.status.code(), Some(5), "{all}");
    assert!(!all.contains("CRASH"), "{all}");
}

#[test]
fn pmi_non_ascii_or_doubled_apostrophe_before_tolerance_passes() {
    let scratch = Scratch::new("pmi-strings");
    let ascii = "FILE_DESCRIPTION(('ascii'),'2;1');";
    assert!(OK_STP.contains(ascii));
    let cases = [
        ("ok.stp", OK_STP.to_owned()),
        // `repro/06/pmi/utf8.stp`
        (
            "utf8.stp",
            OK_STP.replace(ascii, "FILE_DESCRIPTION(('Ø10 plate é'),'2;1');"),
        ),
        // `repro/06/pmi/quote.stp`
        (
            "quote.stp",
            OK_STP.replace(ascii, "FILE_DESCRIPTION(('O''Brien''s part'),'2;1');"),
        ),
        (
            "cjk-and-quote.stp",
            OK_STP.replace(ascii, "FILE_DESCRIPTION(('部品 ''A'' Varžtas'),'2;1');"),
        ),
    ];
    for (name, content) in cases {
        let out = pmi(&scratch, name, &content);
        assert_eq!(out.status.code(), Some(0), "{name}: {}", text(&out));
    }
}

#[test]
fn pmi_findings_after_non_ascii_header_still_fail() {
    let scratch = Scratch::new("pmi-perp");
    let ascii = "FILE_DESCRIPTION(('ascii'),'2;1');";
    assert!(PERP_STP.contains(ascii));
    for (name, content) in [
        ("perp.stp", PERP_STP.to_owned()),
        (
            "perp-utf8.stp",
            PERP_STP.replace(ascii, "FILE_DESCRIPTION(('Ø10 O''Brien é'),'2;1');"),
        ),
    ] {
        let out = pmi(&scratch, name, &content);
        let all = text(&out);
        assert_eq!(out.status.code(), Some(3), "{name}: {all}");
        assert!(
            all.contains("#20 PERPENDICULARITY has 0 datum references"),
            "{name}: {all}"
        );
    }
}

// ---------------------------------------------------------------- F-13 R14

fn nist_ctc_01() -> String {
    fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/fixtures/pmi/nist_ctc_01_asme1_ap242-e1.stp"
    ))
    .unwrap()
}

/// NIST CTC 01 `#84`-`#86` (`#108`, `#116` -> `#124` DIMENSIONAL_SIZE): nominal 35, upper 35.2,
/// lower 34.8. The first `34.8` / `35.2` in the file are `#86` / `#85`.
fn nist_with(old: &str, new: &str) -> String {
    let source = nist_ctc_01();
    let changed = source.replacen(old, new, 1);
    assert_ne!(changed, source, "fixture pattern {old} missing");
    changed
}

#[test]
fn pmi_r14_rejects_lower_limit_above_nominal() {
    let scratch = Scratch::new("pmi-r14");
    let out = pmi(
        &scratch,
        "lower-above-nominal.stp",
        &nist_with("LENGTH_MEASURE(34.8),#4361)", "LENGTH_MEASURE(35.1),#4361)"),
    );
    let all = text(&out);
    assert_eq!(out.status.code(), Some(3), "{all}");
    assert!(all.contains("R14 #124"), "{all}");
}

#[test]
fn pmi_r14_controls_upper_below_nominal_fails_and_one_sided_limit_passes() {
    let scratch = Scratch::new("pmi-r14-controls");
    // Today's rule reaches this representation: upper below nominal fails.
    let out = pmi(
        &scratch,
        "upper-below-nominal.stp",
        &nist_with("LENGTH_MEASURE(35.2),#4361)", "LENGTH_MEASURE(34.9),#4361)"),
    );
    assert_eq!(out.status.code(), Some(3), "{}", text(&out));
    assert!(text(&out).contains("R14 #124"), "{}", text(&out));
    // Lower limit equal to the nominal (35 +0.2/-0) is a valid one-sided range.
    let out = pmi(
        &scratch,
        "lower-equals-nominal.stp",
        &nist_with("LENGTH_MEASURE(34.8),#4361)", "LENGTH_MEASURE(35.),#4361)"),
    );
    assert_eq!(out.status.code(), Some(0), "{}", text(&out));
    assert!(!text(&out).contains("R14"), "{}", text(&out));
}
