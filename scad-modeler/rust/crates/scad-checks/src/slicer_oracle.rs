//! Optional comparison against a Bambu Studio compatible slicer CLI.
use crate::printability;
use scad_core::{ExitMap, Outcome, Verdict};
use serde_json::Value;
use std::{
    env, fs,
    path::{Path, PathBuf},
    process::Command,
    sync::atomic::{AtomicU64, Ordering},
    time::Duration,
};

pub const EXIT_MAP: ExitMap = ExitMap {
    pass: 0,
    fail: 3,
    degraded: Some(2),
    usage: 4,
    extra: &[],
};
static NEXT: AtomicU64 = AtomicU64::new(0);
const APP: &str = "/Applications/BambuStudio.app/Contents";

fn executable(path: &Path) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::metadata(path)
            .is_ok_and(|metadata| metadata.is_file() && metadata.permissions().mode() & 0o111 != 0)
    }
    #[cfg(not(unix))]
    {
        path.is_file()
    }
}

fn usage(message: String) -> Outcome {
    Outcome::new(Verdict::Usage(message.clone()), vec![])
        .with_stderr(vec![format!("ERROR: {message}")])
}

fn flatten(root: &Path, kind: &str, name: &str, seen: &mut Vec<String>) -> Result<Value, String> {
    if seen.iter().any(|value| value == name) {
        return Err(format!("cyclic {kind} profile inheritance at {name:?}"));
    }
    seen.push(name.to_owned());
    let path = root.join(kind).join(format!("{name}.json"));
    let bytes =
        fs::read(&path).map_err(|_| format!("no {kind} profile {name:?} in {}", root.display()))?;
    let mut profile: Value =
        serde_json::from_slice(&bytes).map_err(|e| format!("invalid {}: {e}", path.display()))?;
    let base = profile
        .get("inherits")
        .and_then(Value::as_str)
        .map(str::to_owned);
    if let Some(base) = base {
        let mut inherited = flatten(root, kind, &base, seen)?;
        if let (Some(dst), Some(src)) = (inherited.as_object_mut(), profile.as_object()) {
            for (key, value) in src {
                if key != "inherits" {
                    dst.insert(key.clone(), value.clone());
                }
            }
        }
        profile = inherited;
    }
    seen.pop();
    Ok(profile)
}

fn support_seconds(result: &Value) -> Option<f64> {
    let times = result
        .get("sliced_plates")?
        .as_array()?
        .first()?
        .get("feature_type_times")?;
    Some(
        times
            .get("Support")
            .and_then(|v| scad_core::num::finite(v, "feature_type_times").ok())
            .unwrap_or(0.0)
            + times
                .get("Support interface")
                .and_then(|v| scad_core::num::finite(v, "feature_type_times").ok())
                .unwrap_or(0.0),
    )
}

/// Compare each STL's Rust overhang verdict with slicer generated support.
pub fn run(stls: &[PathBuf], machine: &str, process: &str, filament: &str) -> Outcome {
    let binary = env::var_os("SLICER_BIN")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(format!("{APP}/MacOS/BambuStudio")));
    let root = env::var_os("SLICER_PROFILES")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(format!("{APP}/Resources/profiles/BBL")));
    run_with_config(stls, machine, process, filament, &binary, &root)
}

fn run_with_config(
    stls: &[PathBuf],
    machine: &str,
    process: &str,
    filament: &str,
    binary: &Path,
    root: &Path,
) -> Outcome {
    if stls.is_empty() {
        return usage("at least one STL is required".into());
    }
    if !executable(binary) {
        return Outcome::new(
            Verdict::Degraded("slicer unavailable".into()),
            vec![format!(
                "SKIP slicer_oracle: no slicer at {} (set SLICER_BIN)",
                binary.display()
            )],
        );
    }
    let id = NEXT.fetch_add(1, Ordering::Relaxed);
    let work = env::temp_dir().join(format!("slicer_oracle_{}_{}", std::process::id(), id));
    if let Err(e) = fs::create_dir_all(&work) {
        return usage(format!("could not create slicer work directory: {e}"));
    }
    let settings = (|| -> Result<[PathBuf; 3], String> {
        let mut paths = [PathBuf::new(), PathBuf::new(), PathBuf::new()];
        for (index, (kind, name)) in [
            ("machine", machine),
            ("process", process),
            ("filament", filament),
        ]
        .into_iter()
        .enumerate()
        {
            let mut profile = flatten(root, kind, name, &mut Vec::new())?;
            if kind == "process" {
                profile["enable_support"] = Value::String("1".into());
            }
            paths[index] = work.join(format!("{index}.json"));
            fs::write(
                &paths[index],
                serde_json::to_vec(&profile).map_err(|e| e.to_string())?,
            )
            .map_err(|e| e.to_string())?;
        }
        Ok(paths)
    })();
    let paths = match settings {
        Ok(v) => v,
        Err(e) => {
            let _ = fs::remove_dir_all(&work);
            return usage(e);
        }
    };
    let mut lines = Vec::new();
    let mut missed = 0usize;
    for stl in stls {
        let out_dir = work
            .join(stl.file_name().unwrap_or_default())
            .with_extension("out");
        if let Err(e) = fs::create_dir_all(&out_dir) {
            let _ = fs::remove_dir_all(&work);
            return usage(e.to_string());
        }
        let loaded = format!("{};{}", paths[0].display(), paths[1].display());
        let mut command = Command::new(binary);
        command
            .args(["--load-settings", &loaded, "--load-filaments"])
            .arg(&paths[2])
            .args(["--slice", "0", "--outputdir"])
            .arg(&out_dir)
            .arg(stl);
        let result = crate::process::run_with_timeout(&mut command, Duration::from_secs(600));
        let output = match result {
            Ok(output) => output,
            Err(crate::process::RunError::Io(error)) => {
                let _ = fs::remove_dir_all(&work);
                return usage(format!(
                    "slicer failed on {} (exit error): {error}",
                    stl.display()
                ));
            }
            Err(crate::process::RunError::TimedOut) => {
                let _ = fs::remove_dir_all(&work);
                return usage(format!(
                    "slicer failed on {} (exit timeout): timed out after 600 seconds",
                    stl.display()
                ));
            }
        };
        let result = output
            .status
            .success()
            .then(|| fs::read(out_dir.join("result.json")).ok())
            .flatten()
            .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok());
        let Some(seconds) = result.as_ref().and_then(support_seconds) else {
            let _ = fs::remove_dir_all(&work);
            let detail = if output.stderr.is_empty() {
                &output.stdout
            } else {
                &output.stderr
            };
            let tail = String::from_utf8_lossy(detail);
            let tail = tail
                .chars()
                .rev()
                .take(300)
                .collect::<String>()
                .chars()
                .rev()
                .collect::<String>();
            return usage(format!(
                "slicer failed on {} (exit {}): {}",
                stl.display(),
                output.status.code().unwrap_or(-1),
                tail
            ));
        };
        let ours = printability::run(stl, [0.0, 0.0, 1.0], 45.0, 0.4, None, 1500, 0.05);
        let overhang = ours
            .lines
            .iter()
            .chain(ours.stderr_lines.iter())
            .any(|line| line.contains("UNSUPPORTED OVERHANG"));
        let slicer_support = seconds >= 1.0;
        let verdict = if overhang == slicer_support {
            "AGREE"
        } else if slicer_support {
            missed += 1;
            "MISSED"
        } else {
            "STRICTER"
        };
        let name = stl.file_name().unwrap_or_default().to_string_lossy();
        lines.push(format!("{verdict:8} {name}: slicer support {seconds:.1} s, check_printability {}{}", if overhang { "FAILs an overhang" } else { "no overhang FAIL" }, if verdict == "MISSED" { " -- Hint: look at the region the slicer supports; check_printability may have a false PASS" } else { "" }));
    }
    let _ = fs::remove_dir_all(&work);
    lines.push(format!(
        "SLICER_ORACLE: {} part(s), {missed} missed",
        stls.len()
    ));
    Outcome::new(
        if missed > 0 {
            Verdict::Fail
        } else {
            scad_core::Checked::new(stls.len()).map_or(Verdict::Done, Verdict::Passed)
        },
        lines,
    )
}

#[cfg(test)]
mod tests {
    use super::{flatten, support_seconds};
    use serde_json::json;
    use std::fs;
    #[test]
    fn profile_inheritance_is_merged_and_support_time_sums_interface()
    -> Result<(), Box<dyn std::error::Error>> {
        let root = std::env::temp_dir().join(format!("oracle-profile-{}", std::process::id()));
        fs::create_dir_all(root.join("process"))?;
        fs::write(
            root.join("process/base.json"),
            r#"{"inherited":"yes","enable_support":"0"}"#,
        )?;
        fs::write(
            root.join("process/leaf.json"),
            r#"{"inherits":"base","leaf":"yes"}"#,
        )?;
        let got =
            flatten(&root, "process", "leaf", &mut Vec::new()).map_err(std::io::Error::other)?;
        assert_eq!(got["inherited"], "yes");
        assert_eq!(got["leaf"], "yes");
        assert_eq!(
            support_seconds(
                &json!({"sliced_plates":[{"feature_type_times":{"Support":2.0,"Support interface":3.0}}]})
            ),
            Some(5.0)
        );
        let _ = fs::remove_dir_all(root);
        Ok(())
    }
}

#[cfg(all(test, unix))]
mod verdict_count_tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    #[test]
    fn two_stls_compared_by_the_slicer_produce_a_counted_pass() {
        let root = env::temp_dir().join(format!("slicer-count-{}", scad_core::unique_suffix()));
        let profiles = root.join("profiles");
        assert!(fs::create_dir_all(&profiles).is_ok());
        for kind in ["machine", "process", "filament"] {
            assert!(fs::create_dir_all(profiles.join(kind)).is_ok());
            assert!(fs::write(profiles.join(kind).join("test.json"), "{}").is_ok());
        }
        let slicer = root.join("fake-slicer");
        let fixture =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/metamorphic/hole_fn8.stl");
        let has_overhang =
            printability::run(&fixture, [0.0, 0.0, 1.0], 45.0, 0.4, None, 1500, 0.05)
                .lines
                .iter()
                .any(|line| line.contains("UNSUPPORTED OVERHANG"));
        let support = if has_overhang { "1" } else { "0" };
        let script = format!(
            "#!/bin/sh\nout=''\nwhile [ $# -gt 0 ]; do\n  if [ \"$1\" = --outputdir ]; then shift; out=$1; fi\n  shift\ndone\nprintf '%s' '{{\"sliced_plates\":[{{\"feature_type_times\":{{\"Support\":{support}}}}}]}}' > \"$out/result.json\"\n"
        );
        assert!(fs::write(&slicer, script).is_ok());
        assert!(fs::metadata(&slicer).is_ok_and(|metadata| {
            let mut permissions = metadata.permissions();
            permissions.set_mode(0o755);
            fs::set_permissions(&slicer, permissions).is_ok()
        }));
        let outcome = run_with_config(
            &[fixture.clone(), fixture],
            "test",
            "test",
            "test",
            &slicer,
            &profiles,
        );
        let _ = fs::remove_dir_all(root);
        assert_eq!(
            outcome.verdict,
            scad_core::Checked::new(2).map_or(Verdict::Done, Verdict::Passed)
        );
    }
}
