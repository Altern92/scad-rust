#![cfg(feature = "occt")]

use opencascade::primitives::Shape;
use std::{fs, process::Command};

fn cli() -> Command {
    Command::new(env!("CARGO_BIN_EXE_scad-check"))
}

#[test]
fn occt_step_commands_handle_foreign_shapes_and_failures() -> Result<(), Box<dyn std::error::Error>>
{
    let temp = std::env::temp_dir().join(format!("scad-check-occt-cli-{}", std::process::id()));
    fs::create_dir_all(&temp)?;

    let sphere_step = temp.join("sphere.step");
    let sphere_stl = temp.join("sphere.stl");
    Shape::sphere(10.0).build().write_step(&sphere_step)?;
    assert_eq!(
        cli()
            .args(["import-step", "--step"])
            .arg(&sphere_step)
            .arg("--output")
            .arg(&sphere_stl)
            .status()?
            .code(),
        Some(0)
    );
    assert_eq!(
        cli()
            .args(["check-step", "--step"])
            .arg(&sphere_step)
            .arg("--stl")
            .arg(&sphere_stl)
            .status()?
            .code(),
        Some(0)
    );

    let cone_step = temp.join("cone.step");
    let cone_stl = temp.join("cone.stl");
    Shape::cone()
        .bottom_radius(10.0)
        .top_radius(0.0)
        .height(20.0)
        .build()
        .write_step(&cone_step)?;
    assert_eq!(
        cli()
            .args(["import-step", "--step"])
            .arg(&cone_step)
            .arg("--output")
            .arg(&cone_stl)
            .status()?
            .code(),
        Some(0)
    );
    assert_eq!(
        cli()
            .args(["check-step", "--step"])
            .arg(&cone_step)
            .arg("--stl")
            .arg(&cone_stl)
            .status()?
            .code(),
        Some(0)
    );

    let mismatched_stl = temp.join("different.stl");
    Shape::sphere(2.0).build().write_stl(&mismatched_stl)?;
    assert_eq!(
        cli()
            .args(["check-step", "--step"])
            .arg(&sphere_step)
            .arg("--stl")
            .arg(&mismatched_stl)
            .status()?
            .code(),
        Some(3)
    );

    let garbage = temp.join("garbage.step");
    fs::write(&garbage, "not a STEP document")?;
    assert_eq!(
        cli()
            .args(["import-step", "--step"])
            .arg(&garbage)
            .arg("--output")
            .arg(temp.join("garbage.stl"))
            .status()?
            .code(),
        Some(3)
    );
    assert_eq!(
        cli()
            .args(["check-step", "--step"])
            .arg(&garbage)
            .arg("--stl")
            .arg(&sphere_stl)
            .status()?
            .code(),
        Some(3)
    );

    let _ = fs::remove_dir_all(temp);
    Ok(())
}
