#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::path::{Path, PathBuf};
use std::process::Command;

struct Temp(PathBuf);

impl Temp {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!(
            "scad-connectivity-import-{}-{}",
            std::process::id(),
            scad_core::unique_suffix()
        ));
        std::fs::create_dir_all(&path).unwrap();
        Self(path)
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn tetrahedron(path: &Path, origin: f32, edge: f32, reversed: bool, append: bool) {
    let mut vertices = [[origin; 3]; 4];
    for axis in 0..3 {
        vertices[axis + 1][axis] += edge;
    }
    let mut bytes = if append {
        std::fs::read(path).unwrap()
    } else {
        let mut bytes = vec![0; 80];
        bytes.extend(0_u32.to_le_bytes());
        bytes
    };
    for mut face in [[0, 2, 1], [3, 0, 1], [3, 1, 2], [3, 2, 0]] {
        if reversed {
            face.swap(1, 2);
        }
        bytes.extend([0; 12]);
        for index in face {
            for coordinate in vertices[index] {
                bytes.extend(coordinate.to_le_bytes());
            }
        }
        bytes.extend([0; 2]);
    }
    let count = u32::try_from((bytes.len() - 84) / 50).unwrap();
    bytes[80..84].copy_from_slice(&count.to_le_bytes());
    std::fs::write(path, bytes).unwrap();
}

fn check(stl: &Path, scad: Option<&Path>) -> std::process::Output {
    let mut command = Command::new(env!("CARGO_BIN_EXE_scad-check"));
    command.arg("check-connectivity").arg("--stl").arg(stl);
    if let Some(scad) = scad {
        command.arg("--scad").arg(scad);
    }
    command.output().unwrap()
}

#[test]
fn imported_stl_without_scad_passes_solid_and_fails_on_enclosed_void() {
    let temp = Temp::new();
    let solid = temp.0.join("solid.stl");
    tetrahedron(&solid, 0.0, 10.0, false, false);
    let solid_output = check(&solid, None);
    assert_eq!(solid_output.status.code(), Some(0));

    let cavity = temp.0.join("cavity.stl");
    // Outward winding for the solid, inward for the void inside it.
    tetrahedron(&cavity, 0.0, 10.0, false, false);
    tetrahedron(&cavity, 1.0, 1.0, true, true);
    let imported = check(&cavity, None);
    let source = temp.0.join("model.scad");
    std::fs::write(&source, "cube(1);\n").unwrap();
    let with_source = check(&cavity, Some(&source));
    let imported_stdout = String::from_utf8_lossy(&imported.stdout);
    assert_eq!(imported.status.code(), Some(3), "{imported_stdout}");
    assert_eq!(with_source.status.code(), Some(3));
    assert!(imported_stdout.contains("has 1 enclosed internal cavity"));
    assert!(imported_stdout.contains("mesh has no source file"));
    assert!(!imported_stdout.contains("declare // EXPECTED_CAVITIES"));
    assert!(
        String::from_utf8_lossy(&with_source.stdout)
            .contains("Hint: declare // EXPECTED_CAVITIES: 1.")
    );
}

#[test]
fn imported_stl_with_two_bodies_does_not_ask_for_a_source_declaration() {
    let temp = Temp::new();
    let two = temp.0.join("two.stl");
    tetrahedron(&two, 0.0, 1.0, false, false);
    tetrahedron(&two, 5.0, 1.0, false, true);
    let output = check(&two, None);
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert_eq!(output.status.code(), Some(3), "{stdout}");
    assert!(stdout.contains("has 2 disconnected bodies"), "{stdout}");
    assert!(stdout.contains("no source file in which to declare expected bodies"));
    assert!(!stdout.contains("// EXPECTED_BODIES"));
}
