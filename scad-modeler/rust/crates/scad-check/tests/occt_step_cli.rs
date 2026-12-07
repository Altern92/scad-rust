#![cfg(feature = "occt")]

use opencascade::primitives::Shape;
use std::{fs, process::Command};

// OpenCASCADE is not thread-safe: tests that build shapes in this process take this lock
// (two at once crashed the test binary with SIGSEGV on macOS CI).
static OCCT: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn cli() -> Command {
    Command::new(env!("CARGO_BIN_EXE_scad-check"))
}

#[test]
fn hidden_occt_command_is_not_in_help() -> Result<(), Box<dyn std::error::Error>> {
    let output = cli().arg("--help").output()?;
    let help = String::from_utf8_lossy(&output.stdout);
    assert!(!help.contains("__occt-tessellate"));
    Ok(())
}

#[test]
fn occt_timeout_is_inconclusive_and_reaps_child() -> Result<(), Box<dyn std::error::Error>> {
    let _occt = OCCT
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let temp = std::env::temp_dir().join(format!("scad-check-occt-timeout-{}", std::process::id()));
    fs::create_dir_all(&temp)?;
    let step = temp.join("sphere.step");
    Shape::sphere(10.0).build().write_step(&step)?;
    let output = cli()
        .env("SCAD_OCCT_TIMEOUT_S", "0")
        .args(["import-step", "--step"])
        .arg(&step)
        .arg("--output")
        .arg(temp.join("sphere.stl"))
        .output()?;
    assert_eq!(output.status.code(), Some(5));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("INCONCLUSIVE")
            && stderr.contains("sphere.step")
            && stderr.contains("0 seconds"),
        "{stderr}"
    );
    let _ = fs::remove_dir_all(temp);
    Ok(())
}

#[test]
fn occt_step_commands_handle_foreign_shapes_and_failures() -> Result<(), Box<dyn std::error::Error>>
{
    let _occt = OCCT
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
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

#[test]
fn occt_check_step_rejects_a_sphere_with_wrong_analytic_volume()
-> Result<(), Box<dyn std::error::Error>> {
    let _occt = OCCT
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let temp = std::env::temp_dir().join(format!(
        "scad-check-occt-sphere-volume-{}",
        std::process::id()
    ));
    fs::create_dir_all(&temp)?;
    let sphere_step = temp.join("sphere.step");
    let wrong_sphere_stl = temp.join("wrong-sphere.stl");
    Shape::sphere(10.0).build().write_step(&sphere_step)?;
    Shape::sphere(2.0).build().write_stl(&wrong_sphere_stl)?;
    let checked = cli()
        .args(["check-step", "--step"])
        .arg(&sphere_step)
        .arg("--stl")
        .arg(&wrong_sphere_stl)
        .output()?;
    assert_eq!(
        checked.status.code(),
        Some(3),
        "{}",
        String::from_utf8_lossy(&checked.stderr)
    );
    let _ = fs::remove_dir_all(temp);
    Ok(())
}
