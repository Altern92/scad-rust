//! Job 221 (audit fable-03, finding F-04), CLI exit codes: `scad-check check-collisions
//! --expected-contacts contacts_fin.json block.stl fin.stl` exits 0 today because a 0.4 mm fin
//! buried 12 mm in the block reads as 0.400 mm deep; it must exit 3 (check-collisions exit_map:
//! pass 0, fail 3). `slab04` (a real 0.4 mm face overlap) and a cylindrical press-fit pin (a thin
//! ring, long along the axis) must stay exit 0; the 3 mm slab stays exit 3.
//!
//! Meshes are built in `scad-checks/tests/support/buried_fin_meshes.rs` (no OpenSCAD needed); the
//! contacts files are the audit's, copied byte for byte into
//! `scad-checks/tests/fixtures/buried_fin_depth/`. Runs on the default boolean backend; the
//! `manifold-rust` backend is covered by `scad-checks/tests/buried_fin_depth.rs`.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

#[allow(dead_code)]
#[path = "../../scad-checks/tests/support/buried_fin_meshes.rs"]
mod buried_fin_meshes;

use buried_fin_meshes::{bored_block, cuboid, fin_part, pin};
use scad_mesh::Mesh;
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
};

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../scad-checks/tests/fixtures/buried_fin_depth")
        .join(name)
}

struct Scratch(PathBuf);

impl Scratch {
    fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!(
            "scad-buried-fin-cli-{tag}-{}-{}",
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

/// `scad-check check-collisions --expected-contacts <contacts> <a>.stl <b>.stl` -> (exit, output).
fn check_collisions(contacts: &Path, parts: [(&str, Mesh); 2], tag: &str) -> (i32, String) {
    let scratch = Scratch::new(tag);
    let paths: Vec<PathBuf> = parts
        .iter()
        .map(|(name, mesh)| scratch.stl(name, mesh))
        .collect();
    let out = Command::new(env!("CARGO_BIN_EXE_scad-check"))
        .arg("check-collisions")
        .arg("--expected-contacts")
        .arg(contacts)
        .args(&paths)
        .output()
        .unwrap();
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    (out.status.code().unwrap_or(-1), text)
}

fn block() -> Mesh {
    cuboid([0.0; 3], [20.0; 3])
}

#[test]
fn check_collisions_buried_fin_with_0_4_mm_press_fit_window_exits_3() {
    let (code, text) = check_collisions(
        &fixture("contacts_fin.json"),
        [("block", block()), ("fin", fin_part(9.8, 10.2))],
        "fin",
    );
    assert_eq!(code, 3, "{text}");
    assert!(!text.contains("OK (intentional press_fit)"), "{text}");
}

#[test]
fn check_collisions_slab04_face_overlap_still_exits_0() {
    let (code, text) = check_collisions(
        &fixture("contacts_slab04.json"),
        [
            ("block", block()),
            ("slab04", cuboid([19.6, 0.0, 0.0], [39.6, 20.0, 20.0])),
        ],
        "slab04",
    );
    assert_eq!(code, 0, "{text}");
    assert!(text.contains("penetration depth 0.400 mm"), "{text}");
}

#[test]
fn check_collisions_slab_3_mm_overlap_still_exits_3() {
    let (code, text) = check_collisions(
        &fixture("contacts_slab.json"),
        [
            ("block", block()),
            ("slab", cuboid([17.0, 0.0, 0.0], [37.0, 20.0, 20.0])),
        ],
        "slab",
    );
    assert_eq!(code, 3, "{text}");
}

#[test]
fn check_collisions_cylindrical_press_fit_pin_still_exits_0() {
    let scratch = Scratch::new("pin-contacts");
    let contacts = scratch.0.join("contacts_pin.json");
    fs::write(
        &contacts,
        r#"[{"pair":["bored","pin"],"joint_type":"press_fit","expected_interference_mm":[0,0.4],"derivation":"test: 32-facet pin r 3.1 in a 32-facet hole r 3.0, in phase"}]"#,
    )
    .unwrap();
    let (code, text) = check_collisions(
        &contacts,
        [("bored", bored_block(3.0)), ("pin", pin(3.1))],
        "pin",
    );
    assert_eq!(code, 0, "{text}");
}
