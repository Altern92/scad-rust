//! H5 metamorphic relations on real fixtures: properties that must hold without a known exact
//! answer. Each relation states its tolerance next to the assertion.
//!
//! Fixtures: STLs captured from OpenSCAD renders in `scad-modeler/tests/fixtures` and
//! `tests/data/metamorphic` (hole plate rendered at five `$fn` values, see `hole_plate.scad`).
//! Linear FEA relations live in `fea/solve.rs` (in-process) and `scad-check/tests/fea_gmsh.rs`
//! (real Gmsh mesh of the `fea_real` cantilever).
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::cast_possible_truncation
)]

use regex::Regex;
use scad_checks::{check_features, collisions};
use scad_core::{Outcome, Verdict};
use scad_mesh::{
    Mesh,
    query::{QueryMesh, QueryPose, distance},
};
use std::{
    fs,
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
};

/// STL vertices are f32: a coordinate near 150 mm rounds by ~1e-5 mm, and checker lines print
/// three decimals. One unit in the last printed place plus rounding covers both.
const PRINTED_MM_TOL: f64 = 2.0e-3;

fn fixture(relative: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../../tests/fixtures")
        .join(relative)
}

fn data(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/data/metamorphic")
        .join(name)
}

fn temp_dir(tag: &str) -> PathBuf {
    static SEQ: AtomicU64 = AtomicU64::new(0);
    let dir = std::env::temp_dir().join(format!(
        "scad-metamorphic-{tag}-{}-{}",
        std::process::id(),
        SEQ.fetch_add(1, Ordering::Relaxed)
    ));
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn load(path: &Path) -> Mesh {
    scad_mesh::load(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

/// Rigid motion x -> R x + t with R a rotation of `degrees` about `axis`.
fn rigid(mesh: &Mesh, axis: [f64; 3], degrees: f64, t: [f64; 3]) -> Mesh {
    let n = (axis[0] * axis[0] + axis[1] * axis[1] + axis[2] * axis[2]).sqrt();
    let [x, y, z] = axis.map(|v| v / n);
    let (s, c) = degrees.to_radians().sin_cos();
    let k = 1.0 - c;
    let r = [
        [c + x * x * k, x * y * k - z * s, x * z * k + y * s],
        [y * x * k + z * s, c + y * y * k, y * z * k - x * s],
        [z * x * k - y * s, z * y * k + x * s, c + z * z * k],
    ];
    let vertices = mesh
        .vertices
        .iter()
        .map(|p| std::array::from_fn(|i| r[i][0] * p[0] + r[i][1] * p[1] + r[i][2] * p[2] + t[i]))
        .collect();
    Mesh {
        vertices,
        faces: mesh.faces.clone(),
    }
}

/// Write each mesh under its original file name into a fresh directory.
fn write_all(tag: &str, meshes: &[(&str, Mesh)]) -> (PathBuf, Vec<PathBuf>) {
    let dir = temp_dir(tag);
    let paths = meshes
        .iter()
        .map(|(name, mesh)| {
            let path = dir.join(name);
            scad_mesh::write_stl(&mut fs::File::create(&path).unwrap(), mesh).unwrap();
            path
        })
        .collect();
    (dir, paths)
}

/// The per-pair findings (interference, depth, clearance, near miss): every line naming a pair,
/// with the pair label in name order (the label follows argument order; the finding must not).
fn pair_lines(outcome: &Outcome) -> Vec<String> {
    let label = Regex::new(r"(\S+\.stl) <-> (\S+\.stl)").unwrap();
    let mut lines: Vec<String> = outcome
        .lines
        .iter()
        .filter(|line| line.contains("<->"))
        .map(|line| {
            label
                .replace(line, |c: &regex::Captures<'_>| {
                    let (a, b) = (&c[1], &c[2]);
                    if a <= b {
                        format!("{a} <-> {b}")
                    } else {
                        format!("{b} <-> {a}")
                    }
                })
                .into_owned()
        })
        .collect();
    lines.sort();
    lines
}

/// The pair labels named by the findings.
fn pairs_named(lines: &[String]) -> Vec<String> {
    let label = Regex::new(r"\S+\.stl <-> \S+\.stl").unwrap();
    lines
        .iter()
        .filter_map(|l| label.find(l).map(|m| m.as_str().to_owned()))
        .collect()
}

/// Equal text with every decimal number replaced, and the numbers equal within `tol`.
fn assert_same_report(context: &str, left: &[String], right: &[String], tol: f64) {
    let number = Regex::new(r"-?\d+\.\d+").unwrap();
    let skeleton = |lines: &[String]| -> Vec<String> {
        lines
            .iter()
            .map(|l| number.replace_all(l, "#").into_owned())
            .collect()
    };
    let numbers = |lines: &[String]| -> Vec<f64> {
        lines
            .iter()
            .flat_map(|l| {
                number
                    .find_iter(l)
                    .map(|m| m.as_str().parse::<f64>().unwrap())
                    .collect::<Vec<_>>()
            })
            .collect()
    };
    assert_eq!(skeleton(left), skeleton(right), "{context}");
    for (a, b) in numbers(left).into_iter().zip(numbers(right)) {
        assert!(
            (a - b).abs() <= tol,
            "{context}: {a} vs {b} (tol {tol})\n{left:#?}\n{right:#?}"
        );
    }
}

#[test]
fn metamorphic_relation_rejects_a_mutated_expected_value() {
    let expected = vec!["clearance 0.200 mm".to_owned()];
    let mut mutant = expected.clone();
    mutant[0] = "clearance 0.250 mm".to_owned();
    let result = std::panic::catch_unwind(|| {
        assert_same_report("mutant relation", &expected, &mutant, 1.0e-9)
    });
    assert!(result.is_err(), "a broken metamorphic relation must fail");
}

struct Case {
    names: &'static [&'static str],
    dir: &'static str,
    contacts: Option<&'static str>,
    expect: Verdict,
    /// A part is swallowed whole. Its depth is the exit distance along the world axes, an upper
    /// bound that grows under an off-axis rotation, so the finding may move from "implausible
    /// overlap" to "out of range"; the verdict and the failing pairs must not change.
    swallowed: bool,
}

/// Real assemblies with a known verdict each: solid containment (FAIL), a cavity control (PASS),
/// a near miss (PASS with a NEAR MISS line), a three-part overlap and a swallowed press fit (FAIL).
const CASES: &[Case] = &[
    Case {
        names: &["large.stl", "small.stl"],
        dir: "containment_full",
        contacts: None,
        expect: Verdict::Fail,
        swallowed: true,
    },
    Case {
        names: &["hollow.stl", "small.stl"],
        dir: "containment_full",
        contacts: None,
        expect: match scad_core::Checked::new(1) {
            Some(count) => Verdict::Passed(count),
            None => Verdict::Done,
        },
        swallowed: false,
    },
    Case {
        names: &["blk_a.stl", "blk_b.stl"],
        dir: "fits/reference/near",
        contacts: None,
        expect: match scad_core::Checked::new(1) {
            Some(count) => Verdict::Passed(count),
            None => Verdict::Done,
        },
        swallowed: false,
    },
    Case {
        names: &["block.stl", "cap.stl", "plate.stl"],
        dir: "press_fit_swallowed",
        contacts: None,
        expect: Verdict::Fail,
        swallowed: true,
    },
    Case {
        names: &["plate.stl", "block.stl"],
        dir: "press_fit_swallowed",
        contacts: Some("joints.json"),
        expect: Verdict::Fail,
        swallowed: true,
    },
    Case {
        names: &["cap.stl", "block.stl"],
        dir: "press_fit_swallowed",
        contacts: Some("joints.json"),
        expect: match scad_core::Checked::new(1) {
            Some(count) => Verdict::Passed(count),
            None => Verdict::Done,
        },
        swallowed: false,
    },
];

fn run_collisions(paths: &[PathBuf], contacts: Option<&Path>) -> Outcome {
    // near-miss band 0.5 mm keeps the 0.2 mm fixture gap away from the band edge
    collisions::run(paths, 0.0, contacts, false, 0.05, 0.5)
}

fn case_meshes(case: &Case) -> Vec<(&'static str, Mesh)> {
    case.names
        .iter()
        .map(|name| (*name, load(&fixture(&format!("{}/{name}", case.dir)))))
        .collect()
}

const MOTIONS: &[([f64; 3], f64, [f64; 3])] = &[
    ([0.0, 0.0, 1.0], 0.0, [123.4, -56.7, 8.9]),
    ([0.0, 0.0, 1.0], 90.0, [0.0, 0.0, 0.0]),
    ([1.0, 2.0, 3.0], 37.0, [-15.0, 40.0, 7.5]),
];

/// Moving or rotating the whole assembly changes neither the verdict, nor any pair finding,
/// nor a reported depth or gap (tolerance `PRINTED_MM_TOL`).
#[test]
fn rigid_motion_of_the_whole_assembly_keeps_collisions_and_pair_distances() {
    for case in CASES {
        let meshes = case_meshes(case);
        let contacts = case.contacts.map(|c| fixture(&format!("{}/{c}", case.dir)));
        let (dir, paths) = write_all("base", &meshes);
        let base = run_collisions(&paths, contacts.as_deref());
        assert_eq!(
            std::mem::discriminant(&base.verdict),
            std::mem::discriminant(&case.expect),
            "{}: {base:?}",
            case.dir
        );
        for &(axis, degrees, t) in MOTIONS {
            let moved: Vec<_> = meshes
                .iter()
                .map(|(n, m)| (*n, rigid(m, axis, degrees, t)))
                .collect();
            let (moved_dir, moved_paths) = write_all("moved", &moved);
            let out = run_collisions(&moved_paths, contacts.as_deref());
            let context = format!(
                "{} {:?} rotated {degrees} about {axis:?}",
                case.dir, case.names
            );
            assert_eq!(
                std::mem::discriminant(&out.verdict),
                std::mem::discriminant(&base.verdict),
                "{context}: {out:?}"
            );
            if case.swallowed && degrees % 90.0 != 0.0 {
                assert_eq!(
                    pairs_named(&pair_lines(&base)),
                    pairs_named(&pair_lines(&out)),
                    "{context}"
                );
            } else {
                assert_same_report(
                    &context,
                    &pair_lines(&base),
                    &pair_lines(&out),
                    PRINTED_MM_TOL,
                );
            }
            let _ = fs::remove_dir_all(moved_dir);
        }
        let _ = fs::remove_dir_all(dir);
    }
}

/// The exact pair distance is invariant under a common rigid motion (in-memory f64 meshes,
/// tolerance 1e-6 mm) and symmetric in its arguments (tolerance 1e-9 mm).
#[test]
fn pair_distance_is_invariant_under_rigid_motion_and_symmetric() {
    let a = load(&fixture("fits/reference/near/blk_a.stl"));
    let b = load(&fixture("fits/reference/near/blk_b.stl"));
    let id = QueryPose::translation(0.0, 0.0, 0.0);
    let dist = |a: &Mesh, b: &Mesh| {
        distance(
            &QueryMesh::new(a).unwrap(),
            &id,
            &QueryMesh::new(b).unwrap(),
            &id,
        )
        .unwrap()
    };
    let base = dist(&a, &b);
    assert!((base - 0.2).abs() < 1e-4, "fixture gap {base}");
    assert!((dist(&b, &a) - base).abs() <= 1e-9, "swap");
    for &(axis, degrees, t) in MOTIONS {
        let got = dist(&rigid(&a, axis, degrees, t), &rigid(&b, axis, degrees, t));
        assert!(
            (got - base).abs() <= 1e-6,
            "{axis:?} {degrees}: {got} vs {base}"
        );
    }
}

/// Swapping bodies A and B (argument order) does not change the verdict or any pair line.
#[test]
fn swapping_bodies_keeps_the_collision_verdict() {
    for case in CASES {
        let meshes = case_meshes(case);
        let contacts = case.contacts.map(|c| fixture(&format!("{}/{c}", case.dir)));
        let (dir, paths) = write_all("swap", &meshes);
        let forward = run_collisions(&paths, contacts.as_deref());
        let reversed: Vec<_> = paths.iter().rev().cloned().collect();
        let back = run_collisions(&reversed, contacts.as_deref());
        assert_eq!(
            std::mem::discriminant(&forward.verdict),
            std::mem::discriminant(&back.verdict),
            "{} {:?}",
            case.dir,
            case.names
        );
        assert_eq!(pair_lines(&forward), pair_lines(&back), "{}", case.dir);
        let _ = fs::remove_dir_all(dir);
    }
}

/// An unrelated body far from the others leaves every existing pair finding (gap, depth) and the
/// verdict unchanged. Tolerance: identical text (same meshes, same arithmetic).
#[test]
fn unrelated_extra_body_keeps_existing_pair_findings() {
    let far = rigid(
        &load(&fixture("containment_full/small.stl")),
        [0.0, 0.0, 1.0],
        0.0,
        [500.0, 500.0, 500.0],
    );
    for case in CASES {
        let mut meshes = case_meshes(case);
        let contacts = case.contacts.map(|c| fixture(&format!("{}/{c}", case.dir)));
        let (dir, paths) = write_all("pair", &meshes);
        let base = run_collisions(&paths, contacts.as_deref());
        meshes.push(("zz_far.stl", far.clone()));
        let (extra_dir, extra_paths) = write_all("extra", &meshes);
        let out = run_collisions(&extra_paths, contacts.as_deref());
        assert_eq!(
            std::mem::discriminant(&out.verdict),
            std::mem::discriminant(&base.verdict),
            "{} {:?}: {out:?}",
            case.dir,
            case.names
        );
        let old: Vec<_> = pair_lines(&out)
            .into_iter()
            .filter(|l| !l.contains("zz_far"))
            .collect();
        assert_eq!(old, pair_lines(&base), "{}", case.dir);
        let _ = fs::remove_dir_all(dir);
        let _ = fs::remove_dir_all(extra_dir);
    }
}

/// Reordering triangles (face order, cyclic vertex order inside each face, vertex numbering)
/// keeps volume and area (relative 1e-12) and topology (exactly).
#[test]
fn reordering_triangles_keeps_volume_and_topology() {
    for file in [
        fixture("containment_full/hollow.stl"),
        fixture("press_fit_swallowed/plate.stl"),
        data("hole_fn8.stl"),
    ] {
        let mesh = load(&file);
        let path = file.display();
        let nv = mesh.vertices.len();
        let nf = mesh.faces.len();
        // a fixed permutation moving every index: i -> (i * step + offset) mod n, step coprime with n
        let step = |n: usize| {
            (1..n)
                .rev()
                .find(|s| gcd(*s, n) == 1 && *s > n / 3)
                .unwrap_or(1)
        };
        let (sv, sf) = (step(nv), step(nf));
        let new_index: Vec<u32> = (0..nv).map(|i| ((i * sv + 1) % nv) as u32).collect();
        let mut vertices = vec![[0.0; 3]; nv];
        for (old, &new) in new_index.iter().enumerate() {
            vertices[new as usize] = mesh.vertices[old];
        }
        let faces = (0..nf)
            .map(|k| {
                let f = mesh.faces[(k * sf + nf / 2) % nf].map(|i| new_index[i as usize]);
                match k % 3 {
                    0 => f,
                    1 => [f[1], f[2], f[0]],
                    _ => [f[2], f[0], f[1]],
                }
            })
            .collect();
        let shuffled = Mesh { vertices, faces };
        assert_ne!(shuffled, mesh, "{path}: permutation is not the identity");
        let (a, b) = (mesh.metrics(), shuffled.metrics());
        assert!(
            rel(a.volume, b.volume) <= 1e-12,
            "{path}: {} vs {}",
            a.volume,
            b.volume
        );
        assert!(rel(a.area, b.area) <= 1e-12, "{path}");
        assert_eq!(mesh.topology(), shuffled.topology(), "{path}");
    }
}

/// Scaling by k scales volume by k^3 and area by k^2 (relative 1e-9; f64 in memory).
#[test]
fn scaling_by_k_scales_volume_by_k_cubed() {
    for file in [fixture("containment_full/hollow.stl"), data("hole_fn8.stl")] {
        let mesh = load(&file);
        let path = file.display();
        let base = mesh.metrics();
        assert!(base.volume > 0.0, "{path}");
        for k in [0.5, 2.0, 3.0] {
            let scaled = Mesh {
                vertices: mesh.vertices.iter().map(|p| p.map(|v| v * k)).collect(),
                faces: mesh.faces.clone(),
            };
            let m = scaled.metrics();
            assert!(
                rel(m.volume, base.volume * k.powi(3)) <= 1e-9,
                "{path} k={k}: {}",
                m.volume
            );
            assert!(
                rel(m.area, base.area * k.powi(2)) <= 1e-9,
                "{path} k={k}: {}",
                m.area
            );
        }
    }
}

/// Raising `$fn` on a cylinder moves the measured across-flats diameter toward the analytic
/// 10 mm: the error falls strictly with every doubling, by at least 3x (the chord error
/// d(1 - cos(pi/n)) falls ~4x), and at $fn 128 it is under 5 um. The printed value matches the
/// analytic inscribed polygon d*cos(pi/n) within 0.002 mm (three printed decimals).
#[test]
fn raising_fn_moves_the_measured_diameter_toward_the_analytic_value() {
    let across = Regex::new(r"across-flats (\d+\.\d+) mm").unwrap();
    let scad = data("hole_plate.scad");
    let mut last_error = f64::INFINITY;
    for n in [8_u32, 16, 32, 64, 128] {
        let stl = data(&format!("hole_fn{n}.stl"));
        let out = check_features::run(&stl, &scad, 1.0);
        assert!(out.verdict.is_pass(), "$fn {n}: {out:?}");
        let text = out.lines.join("\n");
        let flats: f64 = across.captures(&text).unwrap()[1].parse().unwrap();
        let analytic = 10.0 * (std::f64::consts::PI / f64::from(n)).cos();
        assert!(
            (flats - analytic).abs() <= 2.0e-3,
            "$fn {n}: {flats} vs {analytic}"
        );
        let error = (flats - 10.0).abs();
        assert!(
            error * 3.0 < last_error,
            "$fn {n}: error {error} after {last_error}"
        );
        last_error = error;
    }
    assert!(last_error < 5.0e-3, "$fn 128 error {last_error}");
}

fn rel(a: f64, b: f64) -> f64 {
    (a - b).abs() / b.abs().max(f64::MIN_POSITIVE)
}

fn gcd(a: usize, b: usize) -> usize {
    if b == 0 { a } else { gcd(b, a % b) }
}
