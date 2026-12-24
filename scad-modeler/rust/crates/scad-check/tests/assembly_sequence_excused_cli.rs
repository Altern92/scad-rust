#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! 3.0: a part listed under `inserted_before` or `flex` is excused only from its own removal. It still blocks
//! every other part, so a sealed pin that can never leave makes the housing around it FAIL (exit 3) and is named.
//! Before 3.0 the excused part was dropped from the search and the same project exited 0.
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

/// Housing with a sealed pin inside. Without a declaration both parts are trapped: exit 3.
/// With the pin under `inserted_before` (or `flex`) the pin is excused from its own removal but the housing
/// still cannot leave around it: exit 3, and the output names the pin as the part that blocks. 2.x exited 0.
#[test]
fn an_excused_sealed_pin_still_blocks_the_housing_exit_3() {
    for kind in ["inserted_before", "flex"] {
        let project = sealed_pin_project(&format!("sealed-{kind}"));
        declare(&project.0, kind, "pin");
        let output = project.run();
        let all = text(&output);
        assert_eq!(output.status.code(), Some(3), "{kind}: {all}");
        assert!(
            all.contains(&format!(
                "FAIL: part pin ({kind}) is excused from its own removal"
            )) && all.contains("blocks housing"),
            "{kind}: {all}"
        );
        assert!(
            all.contains("FAIL: part housing is trapped"),
            "{kind}: {all}"
        );
        assert!(!all.contains("PASS: assembly_sequence"), "{all}");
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
