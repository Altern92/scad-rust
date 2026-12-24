#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! 3.0: a part listed under `inserted_before` or `flex` is excused from its own removal, not dropped: unless a single
//! other part holds it on every side, it still blocks the others.
//!
//! Every run gets its own throwaway SCAD_RECEIPT_KEY and SCAD_MODELER_LOG_DIR.

use scad_mesh::Mesh;
use std::{
    fs,
    path::{Path, PathBuf},
    process::{Command, Output},
};

struct Scratch(PathBuf);

impl Scratch {
    fn new(prefix: &str) -> Self {
        let dir = std::env::temp_dir().join(format!(
            "excused-{prefix}-{}-{}",
            std::process::id(),
            scad_core::unique_suffix()
        ));
        fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    fn run(&self) -> Output {
        Command::new(env!("CARGO_BIN_EXE_scad-check"))
            .args(["check-assembly-sequence", "--project-dir"])
            .arg(&self.0)
            .current_dir(&self.0)
            .env("SCAD_RECEIPT_KEY", self.0.join("receipt.key"))
            .env("SCAD_MODELER_LOG_DIR", self.0.join("log"))
            .output()
            .expect("run scad-check")
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn text(output: &Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    )
}

/// Outward-facing box faces; `inward` flips them (a cavity wall).
fn add_box(mesh: &mut Mesh, min: [f64; 3], max: [f64; 3], inward: bool) {
    let base = u32::try_from(mesh.vertices.len()).unwrap();
    mesh.vertices.extend([
        [min[0], min[1], min[2]],
        [max[0], min[1], min[2]],
        [max[0], max[1], min[2]],
        [min[0], max[1], min[2]],
        [min[0], min[1], max[2]],
        [max[0], min[1], max[2]],
        [max[0], max[1], max[2]],
        [min[0], max[1], max[2]],
    ]);
    for mut face in [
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
    ] {
        if inward {
            face.reverse();
        }
        mesh.faces.push(face.map(|index| index + base));
    }
}

fn solid(min: [f64; 3], max: [f64; 3]) -> Mesh {
    let mut mesh = Mesh {
        vertices: Vec::new(),
        faces: Vec::new(),
    };
    add_box(&mut mesh, min, max, false);
    mesh
}

/// A 10 mm cube with a sealed 4 mm cavity in the middle.
fn sealed_housing() -> Mesh {
    let mut mesh = solid([0.0; 3], [10.0; 3]);
    add_box(&mut mesh, [3.0; 3], [7.0; 3], true);
    mesh
}

fn write_positioned(project: &Path, parts: &[(&str, Mesh)]) {
    let positioned = project.join("build/positioned");
    fs::create_dir_all(&positioned).unwrap();
    for (name, mesh) in parts {
        scad_mesh::write_stl(
            &mut fs::File::create(positioned.join(format!("{name}.stl"))).unwrap(),
            mesh,
        )
        .unwrap();
    }
}

fn declare(project: &Path, kind: &str, part: &str) {
    fs::write(
        project.join("assembly.json"),
        format!(
            r#"{{"{kind}":[{{"part":"{part}","reason":"moulded in before the shell closed"}}]}}"#
        ),
    )
    .unwrap();
}

fn sealed_pin_project(label: &str) -> Scratch {
    let project = Scratch::new(label);
    write_positioned(
        &project.0,
        &[
            ("housing", sealed_housing()),
            ("pin", solid([4.0; 3], [6.0; 3])),
        ],
    );
    project
}

/// A pin sealed in a housing and declared `inserted_before` or `flex` moves with the housing: exit 0, and it is named.
/// Printing a magnet or nut into a part is common, so this must stay a PASS.
#[test]
fn an_excused_pin_held_inside_one_part_moves_with_it_exit_0() {
    for kind in ["inserted_before", "flex"] {
        let project = sealed_pin_project(&format!("sealed-{kind}"));
        declare(&project.0, kind, "pin");
        let output = project.run();
        let all = text(&output);
        assert_eq!(output.status.code(), Some(0), "{kind}: {all}");
        assert!(
            all.contains("pin is held inside housing on every side"),
            "{kind}: {all}"
        );
    }
}

/// Excusing the pin does not excuse a second, undeclared part sealed in beside it: exit 3, the ball is named.
#[test]
fn an_excused_pin_does_not_excuse_the_part_sealed_in_beside_it() {
    let project = Scratch::new("sealed-ball");
    write_positioned(
        &project.0,
        &[
            ("housing", sealed_housing()),
            ("pin", solid([3.5; 3], [4.5; 3])),
            ("ball", solid([5.5; 3], [6.5; 3])),
        ],
    );
    declare(&project.0, "inserted_before", "pin");
    let output = project.run();
    let all = text(&output);
    assert_eq!(output.status.code(), Some(3), "{all}");
    assert!(all.contains("FAIL: part ball is trapped"), "{all}");
}

/// A block in a box under a plate that the box's lip holds in. Placed before the box closed, the plate traps the block
/// (exit 3; 2.x dropped the plate and exited 0). A plate that bends out (`flex`) does not (exit 0).
#[test]
fn a_held_plate_still_traps_the_block_under_it_unless_it_bends_out() {
    let mut base = solid([0.0; 3], [10.0, 10.0, 1.0]);
    for (min, max) in [
        ([0.0, 0.0, 1.0], [2.0, 10.0, 8.0]),
        ([8.0, 0.0, 1.0], [10.0, 10.0, 8.0]),
        ([2.0, 0.0, 1.0], [8.0, 2.0, 8.0]),
        ([2.0, 8.0, 1.0], [8.0, 10.0, 8.0]),
        ([0.0, 0.0, 8.0], [3.0, 10.0, 9.0]),
        ([7.0, 0.0, 8.0], [10.0, 10.0, 9.0]),
        ([3.0, 0.0, 8.0], [7.0, 3.0, 9.0]),
        ([3.0, 7.0, 8.0], [7.0, 10.0, 9.0]),
    ] {
        add_box(&mut base, min, max, false);
    }
    let project = Scratch::new("plate");
    write_positioned(
        &project.0,
        &[
            ("base", base),
            ("block", solid([3.5, 3.5, 1.2], [6.5, 6.5, 5.0])),
            ("plate", solid([2.2, 2.2, 6.8], [7.8, 7.8, 7.8])),
        ],
    );
    for (kind, exit) in [("inserted_before", 3), ("flex", 0)] {
        declare(&project.0, kind, "plate");
        let output = project.run();
        let all = text(&output);
        assert_eq!(output.status.code(), Some(exit), "{kind}: {all}");
        assert!(all.contains("plate is held inside base"), "{kind}: {all}");
        assert_eq!(
            all.contains("FAIL: part block is trapped"),
            exit == 3,
            "{kind}: {all}"
        );
    }
}

/// Negative control: the same project without any declaration is trapped too (exit 3, pin named as trapped).
#[test]
fn the_sealed_pin_without_a_declaration_stays_exit_3() {
    let project = sealed_pin_project("sealed-undeclared");
    let output = project.run();
    let all = text(&output);
    assert_eq!(output.status.code(), Some(3), "{all}");
    assert!(all.contains("FAIL: part pin is trapped"), "{all}");
}

/// Control that stays PASS (exit 0): a cover on a block, the cover excused. The block can slide out sideways
/// past the cover, so the excused cover blocks nobody; excusing it changes nothing.
#[test]
fn an_excused_cover_that_can_leave_keeps_exit_0() {
    let project = Scratch::new("cover");
    write_positioned(
        &project.0,
        &[
            ("block", solid([0.0; 3], [10.0, 10.0, 5.0])),
            ("cover", solid([0.0, 0.0, 5.0], [10.0, 10.0, 7.0])),
        ],
    );
    declare(&project.0, "inserted_before", "cover");
    let output = project.run();
    let all = text(&output);
    assert_eq!(output.status.code(), Some(0), "{all}");
    // The block slides out sideways past the cover; the cover blocks nobody and stays.
    assert!(
        all.contains("PASS: assembly_sequence, 1 part(s) can be removed one by one, 1 excepted"),
        "{all}"
    );
    assert!(all.contains("cover excused from its own removal"), "{all}");
    assert!(all.contains("cover stays in place"), "{all}");
}

/// Control: excusing a part that blocks nobody (a free rivet beside the block) stays exit 0.
#[test]
fn an_excused_part_beside_the_others_keeps_exit_0() {
    let project = Scratch::new("rivet");
    write_positioned(
        &project.0,
        &[
            ("block", solid([0.0; 3], [10.0; 3])),
            ("rivet", solid([30.0, 0.0, 0.0], [32.0, 2.0, 2.0])),
        ],
    );
    declare(&project.0, "flex", "rivet");
    let output = project.run();
    assert_eq!(output.status.code(), Some(0), "{}", text(&output));
}
