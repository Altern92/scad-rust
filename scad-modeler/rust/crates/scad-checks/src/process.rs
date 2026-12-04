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

pub(crate) fn run_with_timeout(
    command: &mut Command,
    timeout: Duration,
) -> Result<RunOutput, RunError> {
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
    let out_thread = thread::spawn(move || {
        let mut r = stdout;
        let mut b = Vec::new();
        io::Read::read_to_end(&mut r, &mut b).map(|_| b)
    });
    let err_thread = thread::spawn(move || {
        let mut r = stderr;
        let mut b = Vec::new();
        io::Read::read_to_end(&mut r, &mut b).map(|_| b)
    });
    match wait_child(&mut child, timeout) {
        Ok(status) => Ok(RunOutput {
            status,
            stdout: out_thread
                .join()
                .map_err(|_| RunError::Io(io::Error::other("stdout reader panicked")))?
                .map_err(RunError::Io)?,
            stderr: err_thread
                .join()
                .map_err(|_| RunError::Io(io::Error::other("stderr reader panicked")))?
                .map_err(RunError::Io)?,
        }),
        Err(error) => {
            let _ = out_thread.join();
            let _ = err_thread.join();
            Err(error)
        }
    }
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

#[cfg(all(feature = "occt", not(test)))]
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
}
