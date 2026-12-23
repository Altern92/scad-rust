//! F-07: `scripts/validator/run.sh` signs only a run that exited 0, and bounds the run with
//! `VALIDATOR_TIMEOUT`. F-08: CI workflows default to `contents: read`; the README tells users to
//! verify the release attestation. Docker is never run: a fake `docker` records each call.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::{fs, path::PathBuf};

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../..")
}

#[cfg(unix)]
mod run_sh {
    use super::repo_root;
    use std::{
        fs,
        os::unix::fs::PermissionsExt,
        path::PathBuf,
        process::{Command, ExitStatus},
        thread,
        time::{Duration, Instant},
    };

    /// call 1 is the validation run: it stages a state file and a result, then behaves as
    /// `FAKE_MODE` says. Every later call (the signing step) succeeds.
    const FAKE_DOCKER: &str = r#"#!/usr/bin/env bash
set -eu
printf '%s\n' "$*" >> "$DOCKER_LOG"
count=$(wc -l < "$DOCKER_LOG" | tr -d ' ')
if [[ "$count" == 1 ]]; then
  private=$(printf '%s\n' "$*" | sed -n 's/.*src=\([^,]*\),dst=\/private.*/\1/p')
  printf '{"mode":"--all"}\n' > "$private/.validation_state.json"
  printf '{"ok":true}\n' > "$private/result.json"
  case "$FAKE_MODE" in
    pass) exit 0 ;;
    fail) exit 3 ;;
    hang)
      # A time limit inside the container shows up in the logged command; emulate what
      # coreutils timeout returns there. Otherwise hang until the host-side limit stops us.
      if [[ "$*" == *timeout* ]]; then exit 124; fi
      echo $$ > "$FAKE_PID"
      exec sleep 30 ;;
  esac
fi
exit 0
"#;

    struct Case {
        dir: PathBuf,
    }

    impl Case {
        fn new(prefix: &str) -> Self {
            let dir = std::env::temp_dir().join(format!(
                "{prefix}-{}-{}",
                std::process::id(),
                scad_core::unique_suffix()
            ));
            fs::create_dir_all(dir.join("project")).unwrap();
            fs::create_dir_all(dir.join("out")).unwrap();
            fs::create_dir_all(dir.join("tmp")).unwrap();
            let dir = dir.canonicalize().unwrap();
            let docker = dir.join("docker");
            fs::write(&docker, FAKE_DOCKER).unwrap();
            fs::set_permissions(&docker, fs::Permissions::from_mode(0o700)).unwrap();
            let key = dir.join("key");
            fs::write(&key, "").unwrap();
            fs::set_permissions(&key, fs::Permissions::from_mode(0o400)).unwrap();
            fs::write(dir.join("docker.log"), "").unwrap();
            Self { dir }
        }

        fn log(&self) -> Vec<String> {
            fs::read_to_string(self.dir.join("docker.log"))
                .unwrap()
                .lines()
                .map(str::to_owned)
                .collect()
        }

        /// Runs run.sh with the fake docker; returns None when it did not finish within `limit`.
        fn run(&self, mode: &str, env: &[(&str, &str)], limit: Duration) -> Option<ExitStatus> {
            let mut command = Command::new("bash");
            command
                .arg(repo_root().join("scripts/validator/run.sh"))
                .arg(self.dir.join("project"))
                .arg("--key")
                .arg(self.dir.join("key"))
                .arg("--out")
                .arg(self.dir.join("out"))
                .env("DOCKER", self.dir.join("docker"))
                .env("DOCKER_LOG", self.dir.join("docker.log"))
                .env("FAKE_PID", self.dir.join("fake.pid"))
                .env("FAKE_MODE", mode)
                .env("TMPDIR", self.dir.join("tmp"))
                .env_remove("VALIDATOR_TIMEOUT")
                .stdout(fs::File::create(self.dir.join("stdout")).unwrap())
                .stderr(fs::File::create(self.dir.join("stderr")).unwrap());
            for (key, value) in env {
                command.env(key, value);
            }
            let mut child = command.spawn().unwrap();
            let start = Instant::now();
            let status = loop {
                if let Some(status) = child.try_wait().unwrap() {
                    break Some(status);
                }
                if start.elapsed() >= limit {
                    let _ = child.kill();
                    let _ = child.wait();
                    break None;
                }
                thread::sleep(Duration::from_millis(20));
            };
            if let Ok(pid) = fs::read_to_string(self.dir.join("fake.pid")) {
                let _ = Command::new("/bin/kill")
                    .args(["-s", "KILL", pid.trim()])
                    .stderr(std::process::Stdio::null())
                    .status();
            }
            status
        }

        fn stderr(&self) -> String {
            fs::read_to_string(self.dir.join("stderr")).unwrap_or_default()
        }
    }

    impl Drop for Case {
        fn drop(&mut self) {
            let key = self.dir.join("key");
            let _ = fs::set_permissions(&key, fs::Permissions::from_mode(0o600));
            let _ = fs::remove_dir_all(&self.dir);
        }
    }

    /// run.sh refuses to run as root, so there is nothing to check there.
    fn running_as_root() -> bool {
        Command::new("id")
            .arg("-u")
            .output()
            .is_ok_and(|out| String::from_utf8_lossy(&out.stdout).trim() == "0")
    }

    fn signed(log: &[String]) -> bool {
        log.iter().any(|line| line.contains("receipt-sign sign"))
    }

    #[test]
    fn validator_does_not_sign_a_run_that_failed() {
        if running_as_root() {
            return;
        }
        let case = Case::new("scad-validator-fail");
        let status = case.run("fail", &[], Duration::from_secs(8));
        let log = case.log();
        let status = status.unwrap_or_else(|| panic!("run.sh did not finish: {}", case.stderr()));
        assert_eq!(
            log.len(),
            1,
            "a failed validation run was followed by a signing call: {log:#?}"
        );
        assert!(!signed(&log), "{log:#?}");
        assert_eq!(status.code(), Some(3), "{}", case.stderr());
    }

    /// Negative control: a run that exits 0 is still signed, exactly as before.
    #[test]
    fn validator_still_signs_a_run_that_passed() {
        if running_as_root() {
            return;
        }
        let case = Case::new("scad-validator-pass");
        let status = case.run("pass", &[], Duration::from_secs(8));
        let log = case.log();
        let status = status.unwrap_or_else(|| panic!("run.sh did not finish: {}", case.stderr()));
        assert_eq!(status.code(), Some(0), "{}", case.stderr());
        assert_eq!(log.len(), 2, "{log:#?}");
        assert!(
            signed(&log[1..]),
            "the passing run was not signed: {log:#?}"
        );
        assert!(case.dir.join("out/.validation_state.json").is_file());
        assert!(case.dir.join("out/result.json").is_file());
    }

    /// A run that hangs is stopped after VALIDATOR_TIMEOUT seconds, is not signed, and maps the
    /// timeout to an existing code (2 not checked or 5 inconclusive), never `timeout`'s 124.
    #[test]
    fn validator_run_is_bounded_by_validator_timeout_and_a_timed_out_run_is_not_signed() {
        if running_as_root() {
            return;
        }
        let case = Case::new("scad-validator-hang");
        let started = Instant::now();
        let status = case.run(
            "hang",
            &[("VALIDATOR_TIMEOUT", "1")],
            Duration::from_secs(8),
        );
        let elapsed = started.elapsed();
        let log = case.log();
        let status = status.unwrap_or_else(|| {
            panic!(
                "run.sh was not stopped by VALIDATOR_TIMEOUT=1 within 8 s ({elapsed:?}): {}",
                case.stderr()
            )
        });
        assert!(!signed(&log), "a timed-out run was signed: {log:#?}");
        assert_eq!(log.len(), 1, "{log:#?}");
        assert!(
            matches!(status.code(), Some(2 | 5)),
            "timeout must map to an existing exit code, got {:?}: {}",
            status.code(),
            case.stderr()
        );
    }

    #[test]
    fn validator_timeout_has_a_default() {
        let script = fs::read_to_string(repo_root().join("scripts/validator/run.sh")).unwrap();
        let has_default = script.contains("${VALIDATOR_TIMEOUT:-");
        assert!(has_default, "run.sh must default VALIDATOR_TIMEOUT");
    }
}

const READ_ONLY_WORKFLOWS: [&str; 6] = [
    "ci-fast.yml",
    "ci-full.yml",
    "ci-deps.yml",
    "ci-nightly.yml",
    "ci-weekly.yml",
    "mutant-campaign.yml",
];

/// A top-level (column 0) `permissions:` block before `jobs:` that sets `contents: read`, and no
/// `contents: write` anywhere in the file.
fn defaults_to_read_only(workflow: &str) -> bool {
    let header: Vec<&str> = workflow
        .lines()
        .take_while(|l| !l.starts_with("jobs:"))
        .collect();
    let block_reads = header
        .iter()
        .position(|line| line.trim_end() == "permissions:")
        .is_some_and(|at| {
            header[at + 1..]
                .iter()
                .take_while(|line| line.starts_with(' ') || line.trim().is_empty())
                .any(|line| line.trim() == "contents: read")
        });
    let read_all = header
        .iter()
        .any(|l| l.trim_end() == "permissions: read-all");
    (block_reads || read_all) && !workflow.contains("contents: write")
}

#[test]
fn ci_workflows_default_to_read_only_contents() {
    let dir = repo_root().join(".github/workflows");
    for name in READ_ONLY_WORKFLOWS {
        let workflow = fs::read_to_string(dir.join(name)).unwrap();
        assert!(
            defaults_to_read_only(&workflow),
            "{name} lacks a top-level `permissions: contents: read`"
        );
    }
    // The checker can fail: no block, a job-only block, or a write grant are all rejected.
    let base = "name: x\non: push\njobs:\n  a:\n    runs-on: ubuntu-latest\n";
    let job_read = "    permissions:\n      contents: read\n    runs-on";
    let job_write = "    permissions:\n      contents: write\n    runs-on";
    assert!(!defaults_to_read_only(base));
    assert!(!defaults_to_read_only(
        &base.replace("    runs-on", job_read)
    ));
    let good = base.replace("jobs:", "permissions:\n  contents: read\n\njobs:");
    assert!(defaults_to_read_only(&good));
    assert!(!defaults_to_read_only(
        &good.replace("    runs-on", job_write)
    ));
}

#[test]
fn readme_install_block_mentions_attestation_verification() {
    let readme = fs::read_to_string(repo_root().join("README.md")).unwrap();
    let lines: Vec<&str> = readme.lines().collect();
    let shasum = lines
        .iter()
        .position(|line| line.contains("shasum -a 256 -c"))
        .expect("README install block with the shasum line");
    let near = &lines[shasum.saturating_sub(8)..(shasum + 8).min(lines.len())];
    let mentioned = near
        .iter()
        .any(|line| line.contains("gh attestation verify") && line.contains("--repo"));
    assert!(
        mentioned,
        "the install block must mention `gh attestation verify <archive> --repo <owner>/<repo>`"
    );
}
