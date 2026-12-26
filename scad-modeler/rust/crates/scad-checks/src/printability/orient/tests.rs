use super::super::{Measures, PrintProcess, PrintabilityOptions};
use super::{Candidate, EXIT_MAP, axis_arg, candidates, rank};
use scad_core::{Outcome, Verdict};
use scad_mesh::Mesh;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

/// Watertight, outward-wound boundary of a set of `size` mm grid cells (no edge-only contacts).
fn blocks(cells: &[[i64; 3]], size: f64) -> Mesh {
    const CORNERS: [[i64; 3]; 8] = [
        [0, 0, 0],
        [1, 0, 0],
        [1, 1, 0],
        [0, 1, 0],
        [0, 0, 1],
        [1, 0, 1],
        [1, 1, 1],
        [0, 1, 1],
    ];
    // Same outward quads as printability/tests.rs cube(): (neighbour offset, corners).
    const SIDES: [([i64; 3], [usize; 4]); 6] = [
        ([0, 0, -1], [0, 3, 2, 1]),
        ([0, 0, 1], [4, 5, 6, 7]),
        ([0, -1, 0], [0, 1, 5, 4]),
        ([1, 0, 0], [1, 2, 6, 5]),
        ([0, 1, 0], [2, 3, 7, 6]),
        ([-1, 0, 0], [3, 0, 4, 7]),
    ];
    let mut index = BTreeMap::<[i64; 3], u32>::new();
    let mut mesh = Mesh::default();
    for cell in cells {
        for (offset, quad) in SIDES {
            if cells.contains(&std::array::from_fn(|i| cell[i] + offset[i])) {
                continue;
            }
            let [a, b, c, d] = quad.map(|corner| {
                let p: [i64; 3] = std::array::from_fn(|i| cell[i] + CORNERS[corner][i]);
                let next = u32::try_from(index.len()).unwrap_or(u32::MAX);
                *index.entry(p).or_insert_with(|| {
                    mesh.vertices.push(p.map(|v| v as f64 * size));
                    next
                })
            });
            mesh.faces.push([a, b, c]);
            mesh.faces.push([a, c, d]);
        }
    }
    mesh
}

fn cuboid(n: [i64; 3]) -> Vec<[i64; 3]> {
    let mut cells = Vec::new();
    for x in 0..n[0] {
        for y in 0..n[1] {
            for z in 0..n[2] {
                cells.push([x, y, z]);
            }
        }
    }
    cells
}

/// A 6x6x1 plate on top of a centred 2x2x4 stem: only plate-down (-z) prints without support.
fn tee() -> Mesh {
    let mut cells = cuboid([2, 2, 4])
        .into_iter()
        .map(|[x, y, z]| [x + 2, y + 2, z])
        .collect::<Vec<_>>();
    cells.extend(cuboid([6, 6, 1]).into_iter().map(|[x, y, _]| [x, y, 4]));
    blocks(&cells, 5.0)
}

/// A centre block with an arm on each of the six sides: four arms overhang on every axis.
fn jack() -> Mesh {
    let mut cells = vec![[0, 0, 0]];
    for axis in 0..3 {
        for side in [-1, 1] {
            for step in 1..=2 {
                let mut cell = [0; 3];
                cell[axis] = side * step;
                cells.push(cell);
            }
        }
    }
    blocks(&cells, 5.0)
}

fn write(mesh: &Mesh) -> PathBuf {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let path = std::env::temp_dir().join(format!(
        "orient-print-{}-{}.stl",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    let written =
        std::fs::File::create(&path).and_then(|mut file| scad_mesh::write_stl(&mut file, mesh));
    assert!(written.is_ok());
    path
}

fn options(bed: Option<[f64; 3]>) -> PrintabilityOptions {
    let profiles = scad_core::manufacturing_profiles::builtin_manufacturing_profiles();
    let profile = profiles
        .ok()
        .and_then(|p| p.into_iter().find(|p| p.id == "fdm_generic"));
    assert!(profile.is_some());
    PrintabilityOptions {
        process: PrintProcess::Fdm,
        bed,
        layer: Some(0.2),
        profile,
        ..Default::default()
    }
}

/// orient-print as the CLI runs it with the fdm_generic profile.
fn orient(path: &Path, bed: Option<[f64; 3]>) -> Outcome {
    super::run(path, 26, 5, 45.0, 0.4, Some(0.8), 1500, 0.05, options(bed))
}

/// check-printability as the CLI runs it on one axis with the same profile.
fn check(path: &Path, axis: [f64; 3], bed: Option<[f64; 3]>) -> Outcome {
    super::super::run_with_options(path, axis, 45.0, 0.4, Some(0.8), 1500, 0.05, options(bed))
}

fn best_axis(outcome: &Outcome) -> [f64; 3] {
    let best = outcome
        .json
        .as_ref()
        .and_then(|j| serde_json::from_value(j["data"]["orient_print"]["best_axis"].clone()).ok());
    assert!(best.is_some(), "{:?}", outcome.lines);
    best.unwrap_or_default()
}

fn exit(outcome: &Outcome) -> i32 {
    EXIT_MAP.code_for(&outcome.verdict)
}

#[test]
fn cube_axes_are_the_six_directions_in_order() {
    let axes = candidates(&blocks(&[[0, 0, 0]], 10.0), 26);
    assert_eq!(
        axes,
        [
            [1., 0., 0.],
            [-1., 0., 0.],
            [0., 1., 0.],
            [0., -1., 0.],
            [0., 0., 1.],
            [0., 0., -1.]
        ]
    );
    // Lowering one top corner tilts two triangles: each adds its normal once; the cap holds.
    let mut wedge = blocks(&[[0, 0, 0]], 10.0);
    wedge.vertices[6] = [10.0, 10.0, 5.0];
    let axes = candidates(&wedge, 26);
    assert_eq!(axes.len(), 8, "{axes:?}");
    assert!(axes[6..].iter().all(|a| a[2] > 0.8), "{axes:?}");
    assert_eq!(candidates(&wedge, 3).len(), 3);
}

#[test]
fn tee_picks_the_only_support_free_axis_and_upright_needs_support() {
    // AC-1: the known support-free orientation is plate-down (-z).
    let path = write(&tee());
    let result = orient(&path, None);
    assert_eq!(best_axis(&result), [0.0, 0.0, -1.0], "{:?}", result.lines);
    assert!(result.verdict.is_pass(), "{:?}", result.lines);
    assert_eq!(exit(&result), 0);
    assert!(result.lines[0].starts_with("BEST --build-axis=0,0,-1 (PASS"));
    // Negative: stem-down (+z) is not support-free, so the choice above is not vacuous.
    let upright = check(&path, [0.0, 0.0, 1.0], None);
    assert_eq!(upright.verdict, Verdict::Fail, "{:?}", upright.lines);
    let _ = std::fs::remove_file(path);
}

#[test]
fn orient_print_output_is_identical_across_runs_and_the_cube_choice_is_stable() {
    // AC-4: determinism, on a shape with a clear winner and on a fully symmetric cube.
    // Every face of the cube ties, so the first generated candidate (+x) must win.
    for (index, (mesh, expected)) in [
        (tee(), [0.0, 0.0, -1.0]),
        (blocks(&cuboid([2, 2, 2]), 5.0), [1.0, 0.0, 0.0]),
    ]
    .into_iter()
    .enumerate()
    {
        let path = write(&mesh);
        let first = orient(&path, None);
        let second = orient(&path, None);
        assert_eq!(first, second);
        assert_eq!(best_axis(&first), expected);
        assert!(first.verdict.is_pass());
        if index == 1 {
            let count = match first.verdict {
                Verdict::Pass(count) => count.get(),
                ref other => panic!("expected a counted pass, got {other:?}"),
            };
            // Six candidates, each comparing every face for overhang and wall thickness.
            assert_eq!(count, 6 * (mesh.faces.len() + mesh.faces.len()));
        }
        let _ = std::fs::remove_file(path);
    }
}

#[test]
fn bed_fit_picks_the_laid_down_axis() {
    // AC-2: a 10 x 10 x 60 bar does not fit a 30 mm tall bed upright; laid down it does.
    let bar = write(&blocks(&cuboid([2, 2, 12]), 5.0));
    let result = orient(&bar, Some([100.0, 100.0, 30.0]));
    let axis = best_axis(&result);
    assert_eq!(axis[2], 0.0, "{:?}", result.lines);
    assert_eq!(exit(&result), 0);
    let upright = check(&bar, [0.0, 0.0, 1.0], Some([100.0, 100.0, 30.0]));
    assert_eq!(upright.verdict, Verdict::Fail);
    // Bed fit overrides the other measures: a 60 x 40 x 10 plate prefers lying flat (+-z),
    // but on a 50 mm wide bed only standing on its 60 mm edge (x up) fits.
    let plate = write(&blocks(&cuboid([12, 8, 2]), 5.0));
    assert_eq!(best_axis(&orient(&plate, None))[2].abs(), 1.0);
    let narrow = orient(&plate, Some([50.0, 100.0, 100.0]));
    assert_eq!(best_axis(&narrow)[0].abs(), 1.0, "{:?}", narrow.lines);
    assert_eq!(exit(&narrow), 0);
    let _ = std::fs::remove_file(bar);
    let _ = std::fs::remove_file(plate);
}

#[test]
fn support_in_every_orientation_is_exit_3_with_the_least_bad_axis() {
    // AC-3: the jack overhangs on every candidate, so orient-print fails.
    let path = write(&jack());
    let result = orient(&path, None);
    assert_eq!(result.verdict, Verdict::Fail, "{:?}", result.lines);
    assert_eq!(exit(&result), 3);
    assert!(
        result
            .lines
            .iter()
            .any(|l| l.contains("UNSUPPORTED OVERHANG"))
    );
    let _ = std::fs::remove_file(path);
}

#[test]
fn best_axis_fed_back_to_check_printability_gives_the_same_verdict() {
    // AC-5, for a PASS (tee), a FAIL (jack) and a bed-limited choice (bar).
    for (mesh, bed) in [
        (tee(), None),
        (jack(), None),
        (blocks(&cuboid([2, 2, 12]), 5.0), Some([100.0, 100.0, 30.0])),
    ] {
        let path = write(&mesh);
        let result = orient(&path, bed);
        let text = result.lines[0]
            .strip_prefix("BEST --build-axis=")
            .and_then(|rest| rest.split_whitespace().next())
            .unwrap_or_default();
        let axis: Vec<f64> = text.split(',').filter_map(|v| v.parse().ok()).collect();
        assert_eq!(axis.len(), 3, "{text}");
        let again = check(&path, [axis[0], axis[1], axis[2]], bed);
        assert_eq!(
            std::mem::discriminant(&again.verdict),
            std::mem::discriminant(&result.verdict),
            "{:?}",
            again.lines
        );
        let _ = std::fs::remove_file(path);
    }
}

#[test]
fn non_watertight_mesh_is_degraded_never_pass() {
    // A cube with one triangle missing: every candidate is DEGRADED, so exit 2.
    let mut mesh = blocks(&cuboid([2, 2, 2]), 5.0);
    mesh.faces.pop();
    let path = write(&mesh);
    let result = orient(&path, None);
    assert!(
        matches!(result.verdict, Verdict::Degraded(_)),
        "{:?}",
        result.lines
    );
    assert_eq!(exit(&result), 2);
    let _ = std::fs::remove_file(path);
    let missing = orient(Path::new("/nonexistent/orient-print.stl"), None);
    assert_eq!(exit(&missing), 2);
}

type Tweak = fn(&mut Measures);

fn candidate(axis: [f64; 3], verdict: Verdict, support: f64) -> Candidate {
    Candidate {
        axis,
        outcome: Outcome::new(verdict, vec![]),
        measures: Some(Measures {
            support_area_mm2: support,
            height_mm: 10.0,
            bed_fit: true,
            ..Default::default()
        }),
    }
}

#[test]
fn a_degraded_or_inconclusive_best_candidate_cannot_exit_0() {
    assert_eq!(
        EXIT_MAP.code_for(&Verdict::Inconclusive("printability-untraceable".into())),
        3
    );
    let stl = Path::new("unused.stl");
    for v in [
        Verdict::Degraded("x".into()),
        Verdict::Inconclusive("printability-untraceable".into()),
        Verdict::NotApplicable("x".into()),
    ] {
        // Only non-PASS, non-FAIL candidates: the best of them must give exit 2.
        let result = rank(
            stl,
            vec![
                candidate([1.0, 0.0, 0.0], Verdict::Fail, 0.0),
                candidate([0.0, 1.0, 0.0], v, 5.0),
            ],
            5,
            None,
        );
        assert_eq!(best_axis(&result), [0.0, 1.0, 0.0]);
        assert_eq!(exit(&result), 2, "{:?}", result.verdict);
    }
    // Negative: a PASS candidate outranks a better-measured unverified one and gives exit 0.
    let result = rank(
        stl,
        vec![
            candidate([1.0, 0.0, 0.0], Verdict::Degraded("x".into()), 0.0),
            candidate(
                [0.0, 1.0, 0.0],
                Verdict::Pass(scad_core::Checked::new(1).unwrap()),
                5.0,
            ),
        ],
        5,
        None,
    );
    assert_eq!(best_axis(&result), [0.0, 1.0, 0.0]);
    assert_eq!(exit(&result), 0);
}

#[test]
fn rank_keeps_unmeasured_candidates_degraded_and_preserves_fail_as_fail() {
    let stl = Path::new("unused.stl");
    let mut unmeasured = candidate(
        [1.0, 0.0, 0.0],
        Verdict::Pass(scad_core::Checked::new(4).unwrap()),
        0.0,
    );
    unmeasured.measures = None;
    let none_judged = rank(stl, vec![unmeasured], 5, None);
    assert!(matches!(none_judged.verdict, Verdict::Degraded(_)));
    assert!(
        none_judged
            .lines
            .iter()
            .any(|line| line.contains("not a verified pass")),
        "{:?}",
        none_judged.lines
    );

    let failed = rank(
        stl,
        vec![candidate([0.0, 1.0, 0.0], Verdict::Fail, 0.0)],
        5,
        None,
    );
    assert_eq!(failed.verdict, Verdict::Fail);
}

#[test]
fn ranking_uses_every_measure_and_records_each_candidate() {
    let stl = write(&blocks(&[[0, 0, 0]], 5.0));
    let with = |axis, f: fn(&mut Measures)| {
        let mut c = candidate(
            axis,
            Verdict::Pass(scad_core::Checked::new(1).unwrap()),
            0.0,
        );
        if let Some(m) = c.measures.as_mut() {
            f(m);
        }
        c
    };
    // Each pair differs in one measure only; the second candidate is better on it.
    let pairs: [(Tweak, Tweak); 5] = [
        (|m| m.support_area_mm2 = 2.0, |m| m.support_area_mm2 = 1.0),
        (
            |m| m.bridge_over_limit_mm = 2.0,
            |m| m.bridge_over_limit_mm = 1.0,
        ),
        (
            |m| m.unsupported_layer_mm2 = 2.0,
            |m| m.unsupported_layer_mm2 = 1.0,
        ),
        (|m| m.height_mm = 20.0, |m| m.height_mm = 5.0),
        (|m| m.plate_contact_mm2 = 1.0, |m| m.plate_contact_mm2 = 9.0),
    ];
    for (worse, better) in pairs {
        let result = rank(
            &stl,
            vec![with([1.0, 0.0, 0.0], worse), with([0.0, 1.0, 0.0], better)],
            5,
            None,
        );
        assert_eq!(best_axis(&result), [0.0, 1.0, 0.0], "{:?}", result.lines);
    }
    // A candidate off the bed loses to a worse-measured one that fits.
    let result = rank(
        &stl,
        vec![
            with([1.0, 0.0, 0.0], |m| m.bed_fit = false),
            with([0.0, 1.0, 0.0], |m| m.support_area_mm2 = 50.0),
        ],
        5,
        None,
    );
    assert_eq!(best_axis(&result), [0.0, 1.0, 0.0]);
    let records = result
        .json
        .as_ref()
        .and_then(|j| j["records"].as_array().cloned())
        .unwrap_or_default();
    let ids = records
        .iter()
        .filter_map(|r| r["id"].as_str())
        .collect::<Vec<_>>();
    assert_eq!(
        ids,
        [
            "orient-print candidate 1,0,0",
            "orient-print candidate 0,1,0"
        ]
    );
    assert_eq!(records[1]["measured"]["value"], 50.0);
    assert_eq!(records[1]["verdict"], "ADVISORY");
    let _ = std::fs::remove_file(stl);
}

#[test]
fn axis_text_round_trips() {
    let axis = [0.6, -0.0, -0.8];
    assert_eq!(axis_arg(axis), "0.6,0,-0.8");
}
