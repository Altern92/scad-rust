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
fn nist_ap242_gvp_are_checked_against_occt_mesh() -> Result<(), Box<dyn std::error::Error>> {
    let _occt = OCCT
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let temp = std::env::temp_dir().join(format!("scad-step-nist-gvp-{}", std::process::id()));
    fs::create_dir_all(&temp)?;
    let source = include_str!("fixtures/pmi/nist_ctc_01_asme1_ap242-e1.stp");
    let step = temp.join("nist.step");
    fs::write(&step, source)?;
    let output = cli()
        .args(["import-step", "--step"])
        .arg(&step)
        .arg("--output")
        .arg(temp.join("nist.stl"))
        .output()?;
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(0), "{stdout}\n{stderr}");
    for metric in ["volume", "area", "centroid"] {
        let line = stdout
            .lines()
            .find(|line| line.contains(&format!("gvp {metric}")))
            .unwrap_or_else(|| panic!("missing gvp {metric} line:\n{stdout}"));
        assert!(line.contains("PASS") || line.contains("FAIL"), "{line}");
        assert!(
            line.contains("declared") && line.contains("computed"),
            "{line}"
        );
        eprintln!("NIST {line}");
    }

    let _ = fs::remove_dir_all(temp);
    Ok(())
}

#[test]
fn nist_ap242_gvp_volume_five_percent_high_fails() -> Result<(), Box<dyn std::error::Error>> {
    let _occt = OCCT
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let temp =
        std::env::temp_dir().join(format!("scad-step-nist-gvp-wrong-{}", std::process::id()));
    fs::create_dir_all(&temp)?;
    let source = include_str!("fixtures/pmi/nist_ctc_01_asme1_ap242-e1.stp");
    let wrong = temp.join("nist-wrong.step");
    fs::write(
        &wrong,
        source.replace(
            "VOLUME_MEASURE(14644822.6361138)",
            "VOLUME_MEASURE(15377063.76791949)",
        ),
    )?;
    let rejected = cli()
        .args(["import-step", "--step"])
        .arg(&wrong)
        .arg("--output")
        .arg(temp.join("nist-wrong.stl"))
        .output()?;
    let rejected_output = format!(
        "{}\n{}",
        String::from_utf8_lossy(&rejected.stdout),
        String::from_utf8_lossy(&rejected.stderr)
    );
    assert_eq!(rejected.status.code(), Some(3), "{rejected_output}");
    assert!(
        rejected_output.contains("FAIL gvp volume"),
        "{rejected_output}"
    );
    let _ = fs::remove_dir_all(temp);
    Ok(())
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

#[cfg(unix)]
#[test]
fn occt_crashed_child_is_inconclusive_and_reaped() -> Result<(), Box<dyn std::error::Error>> {
    use std::process::Stdio;
    use std::time::{Duration, Instant};

    let temp = std::env::temp_dir().join(format!(
        "scad-check-occt-crash-{}-{}",
        std::process::id(),
        scad_core::unique_suffix()
    ));
    fs::create_dir_all(&temp)?;
    let step = temp.join("blocked.step");
    let status = Command::new("mkfifo")
        .arg(&step)
        .status()
        .map_err(|error| format!("mkfifo spawn: {error}"))?;
    assert!(status.success(), "mkfifo failed: {status}");

    // Keep the FIFO open without writing. Once the OCCT child opens it, SIGKILL
    // deterministically exercises the abnormal-exit path while STEP parsing waits.
    let mut writer = Command::new("sh")
        .arg("-c")
        .arg("exec 3>\"$1\"; sleep 30")
        .arg("scad-occt-fifo-writer")
        .arg(&step)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|error| format!("FIFO writer spawn: {error}"))?;
    let mut import = cli()
        .env("SCAD_OCCT_TIMEOUT_S", "20")
        .args(["import-step", "--step"])
        .arg(&step)
        .arg("--output")
        .arg(temp.join("blocked.stl"))
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|error| format!("import-step spawn: {error}"))?;
    let import_pid = import.id();
    let deadline = Instant::now() + Duration::from_secs(5);

    let child_pid = loop {
        match child_process(import_pid) {
            Ok(Some(pid)) => break pid,
            Ok(None) => {}
            Err(error) => {
                let _ = writer.kill();
                let _ = writer.wait();
                let _ = import.wait_with_output();
                return Err(format!("OCCT child lookup: {error}").into());
            }
        }
        if Instant::now() >= deadline {
            let _ = writer.kill();
            let _ = writer.wait();
            let _ = import.wait_with_output();
            return Err("OCCT child did not start".into());
        }
        if import
            .try_wait()
            .map_err(|error| format!("import try_wait: {error}"))?
            .is_some()
        {
            return Err("import-step exited before starting the OCCT child".into());
        }
        std::thread::sleep(Duration::from_millis(20));
    };
    let killed = Command::new("kill")
        .args(["-KILL", &child_pid.to_string()])
        .status()
        .map_err(|error| format!("OCCT child signal: {error}"))?;
    assert!(killed.success(), "could not SIGKILL OCCT child {child_pid}");
    let output = import
        .wait_with_output()
        .map_err(|error| format!("import wait: {error}"))?;
    writer
        .kill()
        .map_err(|error| format!("FIFO writer kill: {error}"))?;
    writer
        .wait()
        .map_err(|error| format!("FIFO writer wait: {error}"))?;
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(5), "{stderr}");
    assert!(
        stderr.contains("INCONCLUSIVE") && stderr.contains("signal"),
        "{stderr}"
    );
    assert!(
        child_process(import_pid)
            .map_err(|error| format!("OCCT child postcondition: {error}"))?
            .is_none(),
        "OCCT child remained after import-step exited"
    );

    let _ = fs::remove_dir_all(temp);
    Ok(())
}

#[cfg(unix)]
fn child_process(parent: u32) -> Result<Option<u32>, Box<dyn std::error::Error>> {
    let output = Command::new("ps")
        .args(["-axo", "pid=,ppid=,command="])
        .output()
        .map_err(|error| format!("ps spawn: {error}"))?;
    let listing = String::from_utf8_lossy(&output.stdout);
    Ok(listing.lines().find_map(|line| {
        let mut fields = line.split_whitespace();
        let pid = fields.next()?.parse::<u32>().ok()?;
        let ppid = fields.next()?.parse::<u32>().ok()?;
        let command = fields.collect::<Vec<_>>().join(" ");
        (ppid == parent && command.contains("__occt-tessellate")).then_some(pid)
    }))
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

#[test]
fn export_step_round_trips_an_exact_sphere_and_checks_its_gvp()
-> Result<(), Box<dyn std::error::Error>> {
    let _occt = OCCT
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let temp = std::env::temp_dir().join(format!("scad-step-brep-sphere-{}", std::process::id()));
    fs::create_dir_all(&temp)?;
    let source = temp.join("sphere.step");
    let output = temp.join("sphere-exported.step");
    let stl = temp.join("sphere.stl");
    Shape::sphere(10.0).build().write_step(&source)?;
    let exported = cli()
        .args(["export-step", "--step"])
        .arg(&source)
        .arg("--output")
        .arg(&output)
        .output()?;
    assert_eq!(
        exported.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&exported.stderr)
    );
    let text = fs::read_to_string(&output)?;
    assert!(text.contains("SPHERICAL_SURFACE"), "analytic B-rep lost");
    assert!(
        !text.contains("TRIANGULATED_FACE") && !text.contains("FACETED_BREP"),
        "faceted export emitted"
    );
    assert!(
        !text.to_ascii_lowercase().contains("faceted approximation"),
        "faceted GVP emitted"
    );
    let volume_text = text
        .split("VOLUME_MEASURE(")
        .nth(1)
        .and_then(|value| value.split(')').next())
        .expect("volume GVP");
    let volume: f64 = volume_text.parse()?;
    let exact = 4.0 / 3.0 * std::f64::consts::PI * 1000.0;
    assert!(
        (volume - exact).abs() / exact <= 1.0e-6,
        "volume {volume} != {exact}"
    );

    let imported = cli()
        .args(["import-step", "--step"])
        .arg(&output)
        .arg("--output")
        .arg(&stl)
        .output()?;
    assert_eq!(
        imported.status.code(),
        Some(0),
        "{}\n{}",
        String::from_utf8_lossy(&imported.stdout),
        String::from_utf8_lossy(&imported.stderr)
    );
    let checked = cli()
        .args(["check-step", "--step"])
        .arg(&output)
        .arg("--stl")
        .arg(&stl)
        .output()?;
    assert_eq!(
        checked.status.code(),
        Some(0),
        "{}\n{}",
        String::from_utf8_lossy(&checked.stdout),
        String::from_utf8_lossy(&checked.stderr)
    );

    let wrong = temp.join("sphere-wrong-gvp.step");
    fs::write(
        &wrong,
        text.replace(
            &format!("VOLUME_MEASURE({volume_text})"),
            &format!("VOLUME_MEASURE({:.12})", volume * 1.05),
        ),
    )?;
    let rejected = cli()
        .args(["check-step", "--step"])
        .arg(&wrong)
        .arg("--stl")
        .arg(&stl)
        .output()?;
    assert_eq!(
        rejected.status.code(),
        Some(3),
        "{}\n{}",
        String::from_utf8_lossy(&rejected.stdout),
        String::from_utf8_lossy(&rejected.stderr)
    );
    let _ = fs::remove_dir_all(temp);
    Ok(())
}

#[test]
fn export_step_preserves_nist_solid_count_and_rejects_garbage()
-> Result<(), Box<dyn std::error::Error>> {
    let _occt = OCCT
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let temp = std::env::temp_dir().join(format!("scad-step-brep-nist-{}", std::process::id()));
    fs::create_dir_all(&temp)?;
    let source = temp.join("nist.step");
    let output = temp.join("nist-exported.step");
    fs::write(
        &source,
        include_str!("fixtures/pmi/nist_ctc_01_asme1_ap242-e1.stp"),
    )?;
    let source_stl = temp.join("source.stl");
    let source_parts = cli()
        .args(["import-step", "--step"])
        .arg(&source)
        .arg("--output")
        .arg(&source_stl)
        .output()?;
    assert_eq!(
        source_parts.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&source_parts.stderr)
    );
    let exported = cli()
        .args(["export-step", "--step"])
        .arg(&source)
        .arg("--output")
        .arg(&output)
        .output()?;
    assert_eq!(
        exported.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&exported.stderr)
    );
    let output_stl = temp.join("output.stl");
    let output_parts = cli()
        .args(["import-step", "--step"])
        .arg(&output)
        .arg("--output")
        .arg(&output_stl)
        .output()?;
    assert_eq!(
        output_parts.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&output_parts.stderr)
    );
    let solid_count = |step: &std::path::Path,
                       stl: &std::path::Path|
     -> Result<usize, Box<dyn std::error::Error>> {
        let checked = cli()
            .args(["check-step", "--step"])
            .arg(step)
            .arg("--stl")
            .arg(stl)
            .output()?;
        assert_eq!(
            checked.status.code(),
            Some(0),
            "{}\n{}",
            String::from_utf8_lossy(&checked.stdout),
            String::from_utf8_lossy(&checked.stderr)
        );
        let line = String::from_utf8_lossy(&checked.stdout);
        let value = line
            .split(" solid(s)")
            .next()
            .and_then(|prefix| prefix.rsplit_once(' ').map(|(_, count)| count))
            .ok_or("solid count missing")?;
        Ok(value.parse()?)
    };
    assert_eq!(
        solid_count(&output, &output_stl)?,
        solid_count(&source, &source_stl)?
    );

    let garbage = temp.join("garbage.step");
    let absent = temp.join("must-not-exist.step");
    fs::write(&garbage, "not a STEP document")?;
    let rejected = cli()
        .args(["export-step", "--step"])
        .arg(&garbage)
        .arg("--output")
        .arg(&absent)
        .output()?;
    assert!(
        matches!(rejected.status.code(), Some(4 | 5)),
        "{}",
        String::from_utf8_lossy(&rejected.stderr)
    );
    assert!(!absent.exists());
    let _ = fs::remove_dir_all(temp);
    Ok(())
}
