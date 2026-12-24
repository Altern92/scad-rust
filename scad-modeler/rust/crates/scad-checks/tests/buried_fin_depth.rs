//! Job 221 (audit fable-03, finding F-04): the penetration depth of a thin feature buried in the
//! other part. A 0.4 mm fin pushed 12 mm into a block reads 0.400 mm today (the thinnest dimension
//! of the overlap) and passes a `[0, 0.4]` press-fit window. Both faces across the fin's thin
//! direction belong to the block-side overlap of one part (the fin), so that thickness says nothing
//! about the penetration. Controls: `slab04` (a real 0.4 mm face overlap) and a cylindrical press-fit
//! pin (thin ring, long along its axis), whose thin direction runs from one part's face to the
//! other's, keep today's number and stay PASS.
//!
//! These run in-process through `collisions::run`, so `cargo test -p scad-checks --features
//! manifold-rust` covers the Rust boolean backend too. Meshes are built in
//! `support/buried_fin_meshes.rs`; the contacts files are the audit's, copied byte for byte.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

#[allow(dead_code)]
#[path = "support/buried_fin_meshes.rs"]
mod buried_fin_meshes;

use buried_fin_meshes::{bored_block, cuboid, fin_part, pin};
use scad_checks::collisions;
use scad_core::{Outcome, Verdict};
use scad_mesh::Mesh;
use std::{
    fs,
    path::{Path, PathBuf},
};

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/buried_fin_depth")
        .join(name)
}

struct Scratch(PathBuf);

impl Scratch {
    fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!(
            "scad-buried-fin-{tag}-{}-{}",
            std::process::id(),
            scad_core::unique_suffix()
        ));
        fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    fn stl(&self, name: &str, mesh: &Mesh) -> PathBuf {
        let path = self.0.join(format!("{name}.stl"));
        scad_mesh::write_stl(&mut fs::File::create(&path).unwrap(), mesh).unwrap();
        path
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// `check-collisions` with the CLI defaults (min clearance 0, touch 0.05 mm, near miss 0.5 mm).
fn run(parts: &[(&str, Mesh)], contacts: &Path, tag: &str) -> Outcome {
    let scratch = Scratch::new(tag);
    let paths: Vec<PathBuf> = parts
        .iter()
        .map(|(name, mesh)| scratch.stl(name, mesh))
        .collect();
    collisions::run(&paths, 0.0, Some(contacts), false, 0.05, 0.5)
}

fn text(outcome: &Outcome) -> String {
    outcome.lines.join("\n")
}

fn block() -> Mesh {
    cuboid([0.0; 3], [20.0; 3])
}

/// Precondition for every case below: the hand-built meshes are closed solids of the audit's size.
#[test]
fn buried_fin_fixture_meshes_are_watertight_with_the_audit_volumes() {
    let fin = fin_part(9.8, 10.2);
    assert!(fin.topology().is_watertight, "fin mesh is not watertight");
    // base 10 x 20 x 20 plus fin 12 x 0.4 x 16 (the audit's overlap volume is 76.80 mm^3)
    assert!(
        (fin.metrics().volume.abs() - 4076.8).abs() < 1e-6,
        "{}",
        fin.metrics().volume
    );
    for (name, mesh) in [("bored block", bored_block(3.0)), ("pin", pin(3.1))] {
        assert!(
            mesh.topology().is_watertight,
            "{name} mesh is not watertight"
        );
        assert!(
            mesh.metrics().volume > 0.0,
            "{name}: {}",
            mesh.metrics().volume
        );
    }
}

#[test]
fn buried_fin_with_a_0_4_mm_press_fit_window_fails() {
    let outcome = run(
        &[("block", block()), ("fin", fin_part(9.8, 10.2))],
        &fixture("contacts_fin.json"),
        "fin",
    );
    let all = text(&outcome);
    assert_eq!(outcome.verdict, Verdict::Fail, "{outcome:?}");
    assert!(
        !all.contains("OK (intentional press_fit)"),
        "the buried fin must not be accepted as the declared press fit:\n{all}"
    );
}

/// The audit's thinner variant: the fin reads 0.200 mm today, inside the window.
#[test]
fn buried_0_2_mm_fin_with_a_0_4_mm_press_fit_window_fails() {
    let outcome = run(
        &[("block", block()), ("fin", fin_part(9.9, 10.1))],
        &fixture("contacts_fin.json"),
        "fin02",
    );
    assert_eq!(outcome.verdict, Verdict::Fail, "{outcome:?}");
}

/// Negative control: a real 0.4 mm face overlap. Its thin direction runs from the block's face
/// x = 20 to the slab's face x = 19.6, so it keeps today's number (0.400 mm) and passes.
#[test]
fn slab04_face_overlap_keeps_its_depth_and_passes() {
    let outcome = run(
        &[
            ("block", block()),
            ("slab04", cuboid([19.6, 0.0, 0.0], [39.6, 20.0, 20.0])),
        ],
        &fixture("contacts_slab04.json"),
        "slab04",
    );
    let all = text(&outcome);
    assert_eq!(outcome.verdict, Verdict::Pass, "{outcome:?}");
    assert!(all.contains("penetration depth 0.400 mm"), "{all}");
}

/// Positive control that already fails today: the 3 mm slab under the same window.
#[test]
fn slab_3_mm_face_overlap_still_fails_the_0_4_mm_window() {
    let outcome = run(
        &[
            ("block", block()),
            ("slab", cuboid([17.0, 0.0, 0.0], [37.0, 20.0, 20.0])),
        ],
        &fixture("contacts_slab.json"),
        "slab",
    );
    assert_eq!(outcome.verdict, Verdict::Fail, "{outcome:?}");
}

/// Negative control: a press-fit pin. The overlap is a thin ring 20 mm long along the pin axis; its
/// thin direction runs from the hole wall (block) to the pin wall (pin), so it keeps today's depth
/// and passes.
#[test]
fn cylindrical_press_fit_pin_with_a_thin_long_ring_overlap_passes() {
    let scratch = Scratch::new("pin-contacts");
    let contacts = scratch.0.join("contacts_pin.json");
    fs::write(
        &contacts,
        r#"[{"pair":["bored","pin"],"joint_type":"press_fit","expected_interference_mm":[0,0.4],"derivation":"test: 32-facet pin r 3.1 in a 32-facet hole r 3.0, in phase"}]"#,
    )
    .unwrap();
    let outcome = run(
        &[("bored", bored_block(3.0)), ("pin", pin(3.1))],
        &contacts,
        "pin",
    );
    let all = text(&outcome);
    assert_eq!(outcome.verdict, Verdict::Pass, "{outcome:?}");
    assert!(all.contains("OK (intentional press_fit)"), "{all}");
}
