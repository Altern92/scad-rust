#![allow(clippy::unwrap_used)]
#![cfg(unix)] // the only test wraps OpenSCAD in a shell script
//! `timings.render_total_s` must account for every OpenSCAD process, including parallel pre-renders,
//! the CSG budget export and behavior renders. An independent wrapper logs each call's duration.
use serde_json::Value;
use std::{fs, path::PathBuf, process::Command};

fn real_openscad() -> Option<PathBuf> {
    if let Some(exe) = std::env::var_os("OPENSCAD").filter(|exe| !exe.is_empty()) {
        return Some(exe.into());
    }
    std::env::split_paths(&std::env::var_os("PATH")?)
        .map(|dir| dir.join("openscad"))
        .find(|candidate| candidate.is_file())
}

fn copy_dir(from: &std::path::Path, to: &std::path::Path) {
    fs::create_dir_all(to).unwrap();
    for entry in fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        if entry.file_name() == "build" {
            continue;
        }
        let target = to.join(entry.file_name());
        if entry.path().is_dir() {
            copy_dir(&entry.path(), &target);
        } else {
            fs::copy(entry.path(), &target).unwrap();
        }
    }
}

#[test]
fn render_total_matches_an_independent_openscad_wrapper() {
    let Some(openscad) = real_openscad() else {
        assert_ne!(
            std::env::var("SCAD_TEST_REQUIRE_TOOLS").as_deref(),
            Ok("1"),
            "OpenSCAD required"
        );
        eprintln!("SKIP: no OpenSCAD");
        return;
    };
    let dir = std::env::temp_dir().join(format!("scad-timings-cli-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    let project = dir.join("project");
    copy_dir(
        &PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../examples/gear_reduction"),
        &project,
    );
    let log = dir.join("calls.txt");
    let wrapper = dir.join("openscad-wrapper.sh");
    fs::write(
        &wrapper,
        format!(
            "#!/bin/sh\ns=$(perl -MTime::HiRes=time -e 'printf \"%.6f\",time')\n\"{}\" \"$@\"\nrc=$?\ne=$(perl -MTime::HiRes=time -e 'printf \"%.6f\",time')\necho \"$s $e\" >> \"{}\"\nexit $rc\n",
            openscad.display(),
            log.display()
        ),
    )
    .unwrap();
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(&wrapper, fs::Permissions::from_mode(0o755)).unwrap();
    let result = dir.join("result.json");
    let run = Command::new(env!("CARGO_BIN_EXE_scad-check"))
        .args(["validate", "--project-dir"])
        .arg(&project)
        .arg("--result-json")
        .arg(&result)
        .env("OPENSCAD", &wrapper)
        .env("SCAD_NO_CACHE", "1")
        .output()
        .unwrap();
    assert!(result.is_file(), "{}", String::from_utf8_lossy(&run.stdout));
    let measured: f64 = fs::read_to_string(&log)
        .unwrap()
        .lines()
        .filter_map(|line| {
            let (s, e) = line.split_once(' ')?;
            Some(e.parse::<f64>().ok()? - s.parse::<f64>().ok()?)
        })
        .sum();
    let doc: Value = serde_json::from_slice(&fs::read(&result).unwrap()).unwrap();
    let reported = doc["timings"]["render_total_s"].as_f64().unwrap();
    // The wrapper sees only OpenSCAD itself; scad-check adds process start-up and pipe handling.
    assert!(
        reported >= 0.9 * measured && reported <= 1.5 * measured + 0.5,
        "render_total_s {reported:.3} vs wrapper {measured:.3}"
    );
    let _ = fs::remove_dir_all(dir);
}
