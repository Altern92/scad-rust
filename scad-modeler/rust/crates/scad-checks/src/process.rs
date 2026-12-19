//! Shared OpenSCAD process discovery and bounded execution.
//! Resolution order: nonempty OPENSCAD, PATH, system macOS app, user macOS app.
use std::{
    env, io,
    path::PathBuf,
    process::{Child, Command, ExitStatus, Stdio},
    thread,
    time::{Duration, Instant},
};

#[derive(Debug)]
pub(crate) enum RunError {
    Io(io::Error),
    TimedOut,
}

pub(crate) struct RunOutput {
    pub status: ExitStatus,
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
    pub truncated: bool,
}

pub(crate) const MAX_PROCESS_OUTPUT: usize = 64 * 1024 * 1024;

fn read_capped(mut reader: impl io::Read, cap: usize) -> io::Result<(Vec<u8>, bool)> {
    let mut bytes = Vec::new();
    {
        let mut limited = io::Read::take(&mut reader, cap as u64 + 1);
        io::Read::read_to_end(&mut limited, &mut bytes)?;
    }
    let truncated = bytes.len() > cap;
    bytes.truncate(cap);
    io::copy(&mut reader, &mut io::sink())?;
    Ok((bytes, truncated))
}

pub(crate) fn openscad() -> PathBuf {
    if let Some(exe) = env::var_os("OPENSCAD").filter(|exe| !exe.is_empty()) {
        return exe.into();
    }
    if let Some(path) = env::var_os("PATH") {
        for dir in env::split_paths(&path) {
            let candidate = dir.join("openscad");
            if candidate.is_file() {
                return candidate;
            }
        }
    }
    for candidate in [
        PathBuf::from("/Applications/OpenSCAD.app/Contents/MacOS/OpenSCAD"),
        env::var_os("HOME")
            .map(PathBuf::from)
            .unwrap_or_default()
            .join("Applications/OpenSCAD.app/Contents/MacOS/OpenSCAD"),
    ] {
        if candidate.is_file() {
            return candidate;
        }
    }
    PathBuf::from("openscad")
}

/// OpenSCAD 2026.10 on macOS sometimes segfaults during startup (a `setlocale` race with Qt's
/// sandbox-check thread) before printing anything; such a silent crash is retried.
const STARTUP_CRASH_ATTEMPTS: usize = 3;

static OPENSCAD_PROCESS_NANOS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// Summed wall time of every OpenSCAD process run through `run_with_timeout` in this process
/// (validate timings); parallel runs add up, so it can exceed elapsed wall time.
pub(crate) fn openscad_process_nanos() -> u64 {
    OPENSCAD_PROCESS_NANOS.load(std::sync::atomic::Ordering::Relaxed)
}

pub(crate) fn run_with_timeout(
    command: &mut Command,
    timeout: Duration,
) -> Result<RunOutput, RunError> {
    run_with_timeout_cap(command, timeout, MAX_PROCESS_OUTPUT)
}

#[cfg(all(test, unix))]
pub(crate) fn run_with_timeout_test_cap(
    command: &mut Command,
    timeout: Duration,
    cap: usize,
) -> Result<RunOutput, RunError> {
    run_with_timeout_cap(command, timeout, cap)
}

fn run_with_timeout_cap(
    command: &mut Command,
    timeout: Duration,
    cap: usize,
) -> Result<RunOutput, RunError> {
    let started = std::time::Instant::now();
    let result = run_with_retries(command, timeout, cap);
    if command.get_program() == openscad().as_os_str() {
        let nanos = u64::try_from(started.elapsed().as_nanos()).unwrap_or(u64::MAX);
        OPENSCAD_PROCESS_NANOS.fetch_add(nanos, std::sync::atomic::Ordering::Relaxed);
    }
    result
}

fn run_with_retries(
    command: &mut Command,
    timeout: Duration,
    cap: usize,
) -> Result<RunOutput, RunError> {
    let mut attempt = 1;
    loop {
        let output = run_once(command, timeout, cap)?;
        if attempt >= STARTUP_CRASH_ATTEMPTS || !silent_crash(&output) {
            return Ok(output);
        }
        attempt += 1;
    }
}

#[cfg(unix)]
fn silent_crash(output: &RunOutput) -> bool {
    use std::os::unix::process::ExitStatusExt;
    // SIGSEGV = 11, SIGBUS = 10 on macOS and 7 on Linux.
    matches!(output.status.signal(), Some(7 | 10 | 11))
        && !output.truncated
        && output.stdout.is_empty()
        && output.stderr.is_empty()
}

#[cfg(not(unix))]
fn silent_crash(_: &RunOutput) -> bool {
    false
}

fn run_once(command: &mut Command, timeout: Duration, cap: usize) -> Result<RunOutput, RunError> {
    command.stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut child = command.spawn().map_err(RunError::Io)?;
    let stdout = child
        .stdout
        .take()
        .ok_or_else(|| RunError::Io(io::Error::other("stdout pipe missing")))?;
    let stderr = child
        .stderr
        .take()
        .ok_or_else(|| RunError::Io(io::Error::other("stderr pipe missing")))?;
    let out_thread = thread::spawn(move || read_capped(stdout, cap));
    let err_thread = thread::spawn(move || read_capped(stderr, cap));
    match wait_child(&mut child, timeout) {
        Ok(status) => {
            let (mut stdout, stdout_truncated) = out_thread
                .join()
                .map_err(|_| RunError::Io(io::Error::other("stdout reader panicked")))?
                .map_err(RunError::Io)?;
            let (mut stderr, stderr_truncated) = err_thread
                .join()
                .map_err(|_| RunError::Io(io::Error::other("stderr reader panicked")))?
                .map_err(RunError::Io)?;
            let marker = format!("\n[scad-check: output truncated at {cap} bytes]\n");
            if stdout_truncated {
                append_truncation_marker(&mut stdout, &marker, cap);
            }
            if stderr_truncated {
                append_truncation_marker(&mut stderr, &marker, cap);
            }
            Ok(RunOutput {
                status,
                stdout,
                stderr,
                truncated: stdout_truncated || stderr_truncated,
            })
        }
        Err(error) => {
            let _ = out_thread.join();
            let _ = err_thread.join();
            Err(error)
        }
    }
}

fn append_truncation_marker(bytes: &mut Vec<u8>, marker: &str, cap: usize) {
    let marker = marker.as_bytes();
    bytes.truncate(cap.saturating_sub(marker.len()));
    bytes.extend_from_slice(&marker[..marker.len().min(cap)]);
}

fn wait_child(child: &mut Child, timeout: Duration) -> Result<ExitStatus, RunError> {
    let start = Instant::now();
    loop {
        if let Some(status) = child.try_wait().map_err(RunError::Io)? {
            return Ok(status);
        }
        if start.elapsed() >= timeout {
            let _ = child.kill();
            let _ = child.wait();
            return Err(RunError::TimedOut);
        }
        thread::sleep(Duration::from_millis(20));
    }
}

pub(crate) fn render_jobs() -> usize {
    if let Ok(value) = env::var("SCAD_RENDER_JOBS")
        && let Ok(n) = value.parse::<usize>()
        && n > 0
    {
        return n;
    }
    thread::available_parallelism()
        .map_or(1, usize::from)
        .min(4)
}

pub(crate) fn render_timeout() -> Duration {
    env::var("SCAD_RENDER_TIMEOUT_S")
        .ok()
        .and_then(|value| value.parse::<u64>().ok())
        .filter(|value| *value > 0)
        .map_or(Duration::from_secs(600), Duration::from_secs)
}

#[cfg(feature = "occt")]
pub(crate) fn occt_timeout() -> Duration {
    env::var("SCAD_OCCT_TIMEOUT_S")
        .ok()
        .and_then(|value| value.parse::<u64>().ok())
        .map_or(Duration::from_secs(120), Duration::from_secs)
}

pub(crate) fn timeout_message() -> String {
    format!(
        "OpenSCAD timed out after {} seconds",
        render_timeout().as_secs()
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn capped_reader_marks_excess_and_drains_remaining_pipe() {
        let data = vec![b'x'; 1024 + 17];
        let (bytes, truncated) = read_capped(std::io::Cursor::new(data), 1024).unwrap();
        assert_eq!(bytes.len(), 1024);
        assert!(truncated);
    }

    #[cfg(unix)]
    #[test]
    fn capped_child_output_is_drained_and_marked_truncated() {
        let mut command = Command::new("/bin/sh");
        command.args(["-c", "head -c 1048576 /dev/zero"]);
        let output = run_with_timeout_test_cap(&mut command, Duration::from_secs(5), 1024).unwrap();
        assert!(output.status.success());
        assert!(output.truncated);
        assert!(
            output
                .stdout
                .ends_with(b"[scad-check: output truncated at 1024 bytes]\n")
        );
        assert_eq!(output.stdout.len(), 1024);
    }

    #[cfg(unix)]
    #[test]
    fn timeout_kills_and_reaps_slow_process() {
        use std::{fs, os::unix::fs::PermissionsExt};
        let path = env::temp_dir().join(format!("scad-slow-{}", std::process::id()));
        fs::write(&path, "#!/bin/sh\nexec sleep 30\n").unwrap();
        let mut permissions = fs::metadata(&path).unwrap().permissions();
        permissions.set_mode(0o700);
        fs::set_permissions(&path, permissions).unwrap();
        let result = run_with_timeout(&mut Command::new(&path), Duration::from_millis(100));
        let _ = fs::remove_file(path);
        assert!(matches!(result, Err(RunError::TimedOut)));
    }

    #[cfg(unix)]
    #[test]
    fn silent_startup_crash_is_retried_but_a_persistent_one_is_reported() {
        use std::{fs, os::unix::fs::PermissionsExt, os::unix::process::ExitStatusExt};
        let dir = env::temp_dir().join(format!("scad-crash-{}", scad_core::unique_suffix()));
        fs::create_dir_all(&dir).unwrap();
        let count = dir.join("count");
        let script = dir.join("flaky");
        // Crashes silently twice, then prints and succeeds.
        fs::write(&script, format!("#!/bin/sh\necho x >> '{}'\n[ $(wc -l < '{}') -ge 3 ] && {{ echo ok; exit 0; }}\nkill -SEGV $$\n", count.display(), count.display())).unwrap();
        fs::set_permissions(&script, fs::Permissions::from_mode(0o700)).unwrap();
        let out = run_with_timeout(&mut Command::new(&script), Duration::from_secs(10)).unwrap();
        assert!(out.status.success(), "third attempt should succeed");
        assert_eq!(out.stdout, b"ok\n");
        let always = dir.join("always");
        fs::write(&always, "#!/bin/sh\nkill -SEGV $$\n").unwrap();
        fs::set_permissions(&always, fs::Permissions::from_mode(0o700)).unwrap();
        let out = run_with_timeout(&mut Command::new(&always), Duration::from_secs(10)).unwrap();
        assert_eq!(
            out.status.signal(),
            Some(11),
            "persistent crash is reported, not hidden"
        );
        let noisy = dir.join("noisy");
        let noisy_count = dir.join("noisy_count");
        fs::write(
            &noisy,
            format!(
                "#!/bin/sh\necho x >> '{}'\necho boom >&2\nkill -SEGV $$\n",
                noisy_count.display()
            ),
        )
        .unwrap();
        fs::set_permissions(&noisy, fs::Permissions::from_mode(0o700)).unwrap();
        let _ = run_with_timeout(&mut Command::new(&noisy), Duration::from_secs(10)).unwrap();
        assert_eq!(
            fs::read_to_string(&noisy_count).unwrap().lines().count(),
            1,
            "a crash with output is not retried"
        );
        let _ = fs::remove_dir_all(dir);
    }
}
