use scad_mesh::Mesh;
use std::{fs, process::Command};

fn box_mesh(min: [f64; 3], max: [f64; 3]) -> Mesh {
    let v = [
        [min[0], min[1], min[2]],
        [max[0], min[1], min[2]],
        [max[0], max[1], min[2]],
        [min[0], max[1], min[2]],
        [min[0], min[1], max[2]],
        [max[0], min[1], max[2]],
        [max[0], max[1], max[2]],
        [min[0], max[1], max[2]],
    ];
    Mesh {
        vertices: v.to_vec(),
        faces: vec![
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
        ],
    }
}

fn cylinder(radius: f64, z0: f64, z1: f64) -> Mesh {
    const SIDES: u32 = 96;
    let mut vertices = Vec::with_capacity(194);
    for z in [z0, z1] {
        for i in 0..SIDES {
            let angle = std::f64::consts::TAU * f64::from(i) / f64::from(SIDES);
            vertices.push([radius * angle.cos(), radius * angle.sin(), z]);
        }
    }
    let bottom_center = 2 * SIDES;
    vertices.push([0.0, 0.0, z0]);
    let top_center = bottom_center + 1;
    vertices.push([0.0, 0.0, z1]);
    let mut faces = Vec::with_capacity(384);
    for i in 0..SIDES {
        let next = (i + 1) % SIDES;
        let (bottom, bottom_next) = (i, next);
        let (top, top_next) = (bottom + SIDES, bottom_next + SIDES);
        faces.extend([
            [bottom, bottom_next, top_next],
            [bottom, top_next, top],
            [bottom_center, bottom_next, bottom],
            [top_center, top, top_next],
        ]);
    }
    Mesh { vertices, faces }
}

#[test]
fn declared_press_fit_does_not_make_a_blocked_cli_path_pass() {
    let root = std::env::temp_dir().join(format!("press-fit-cli-{}", scad_core::unique_suffix()));
    let positioned = root.join("build/positioned");
    fs::create_dir_all(&positioned).unwrap();
    for (name, min, max) in [
        ("plate", [0.0, 0.0, 0.0], [10.0, 10.0, 10.0]),
        ("rivet", [2.0, 2.0, 2.0], [8.0, 8.0, 8.0]),
    ] {
        scad_mesh::write_stl(
            &mut fs::File::create(positioned.join(format!("{name}.stl"))).unwrap(),
            &box_mesh(min, max),
        )
        .unwrap();
    }
    fs::write(
        root.join("assembly.json"),
        r#"{"press_fit":[{"pair":["rivet","plate"],"direction":[0,0,1]}]}"#,
    )
    .unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_scad-check"))
        .args(["check-assembly-sequence", "--project-dir"])
        .arg(&root)
        .output()
        .unwrap();
    let _ = fs::remove_dir_all(&root);
    assert_eq!(
        output.status.code(),
        Some(3),
        "{}",
        String::from_utf8_lossy(&output.stdout)
    );
}

#[test]
fn declared_six_point_one_mm_pin_keeps_a_free_press_fit_path() {
    let root =
        std::env::temp_dir().join(format!("press-fit-control-{}", scad_core::unique_suffix()));
    let positioned = root.join("build/positioned");
    fs::create_dir_all(&positioned).unwrap();
    let plate = scad_mesh::boolean::difference(
        &box_mesh([-15.0, -15.0, 0.0], [15.0, 15.0, 4.0]),
        &cylinder(3.0, -1.0, 5.0),
    )
    .unwrap();
    let pin = cylinder(3.05, -3.0, 7.0);
    for (name, mesh) in [("plate", plate), ("pin", pin)] {
        scad_mesh::write_stl(
            &mut fs::File::create(positioned.join(format!("{name}.stl"))).unwrap(),
            &mesh,
        )
        .unwrap();
    }
    fs::write(
        root.join("assembly.json"),
        r#"{"press_fit":[{"pair":["pin","plate"],"direction":[0,0,1]}]}"#,
    )
    .unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_scad-check"))
        .args(["check-assembly-sequence", "--project-dir"])
        .arg(&root)
        .output()
        .unwrap();
    let _ = fs::remove_dir_all(&root);
    assert_eq!(
        output.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&output.stdout)
    );
}

#[test]
fn r68_1_two_headed_press_fit_rivet_fails_insertion() {
    let root = std::env::temp_dir().join(format!("ac-r68-1-{}", scad_core::unique_suffix()));
    let positioned = root.join("build/positioned");
    std::fs::create_dir_all(&positioned).unwrap();
    let plate = scad_mesh::boolean::difference(
        &box_mesh([0.0, 0.0, 0.0], [20.0, 20.0, 10.0]),
        &cylinder(2.0, -1.0, 11.0),
    )
    .unwrap();
    let shaft = cylinder(1.5, 0.0, 10.0);
    let lower_head = cylinder(4.0, 0.0, 1.0);
    let upper_head = cylinder(4.0, 9.0, 10.0);
    let rivet = scad_mesh::boolean::union(&shaft, &lower_head)
        .and_then(|mesh| scad_mesh::boolean::union(&mesh, &upper_head))
        .unwrap();
    for (name, mesh) in [("plate", plate), ("rivet", rivet)] {
        scad_mesh::write_stl(
            &mut std::fs::File::create(positioned.join(format!("{name}.stl"))).unwrap(),
            &mesh,
        )
        .unwrap();
    }
    std::fs::write(
        root.join("assembly.json"),
        r#"{"press_fit":[{"pair":["rivet","plate"],"direction":[0,0,1]}]}"#,
    )
    .unwrap();
    let blocked = std::process::Command::new(env!("CARGO_BIN_EXE_scad-check"))
        .args(["check-assembly-sequence", "--project-dir"])
        .arg(&root)
        .output()
        .unwrap();
    let text = format!(
        "exit={:?}\nstdout:\n{}\nstderr:\n{}",
        blocked.status.code(),
        String::from_utf8_lossy(&blocked.stdout),
        String::from_utf8_lossy(&blocked.stderr)
    );
    assert_eq!(blocked.status.code(), Some(3), "{text}");
    assert!(text.contains("rivet"), "{text}");

    let _ = std::fs::remove_dir_all(root);
}
