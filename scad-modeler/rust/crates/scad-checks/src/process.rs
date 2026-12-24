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
            // A descendant that could not be stopped may still hold the pipes open: wait for
            // the readers only for a short, bounded time and then let them go.
            join_bounded(out_thread);
            join_bounded(err_thread);
            Err(error)
        }
    }
}

fn join_bounded<T>(handle: thread::JoinHandle<T>) {
    let deadline = Instant::now() + Duration::from_secs(2);
    while !handle.is_finished() && Instant::now() < deadline {
        thread::sleep(Duration::from_millis(10));
    }
    if handle.is_finished() {
        let _ = handle.join();
    }
}

/// Set when a timed-out render's descendants could not be listed (no usable `ps`).
static CHILDREN_MAY_RUN: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

#[cfg(unix)]
fn signal(signal: &str, pid: u32) {
    let _ = Command::new("/bin/kill")
        .args(["-s", signal, &pid.to_string()])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
}

/// `(pid, ppid)` of every process, or None when `ps` is missing or fails.
#[cfg(unix)]
fn process_table() -> Option<Vec<(u32, u32)>> {
    let output = Command::new("ps")
        .args(["-A", "-o", "pid=,ppid="])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()
        .filter(|output| output.status.success())?;
    let text = String::from_utf8_lossy(&output.stdout);
    let rows: Vec<(u32, u32)> = text
        .lines()
        .filter_map(|line| {
            let mut fields = line.split_whitespace();
            Some((fields.next()?.parse().ok()?, fields.next()?.parse().ok()?))
        })
        .collect();
    (!rows.is_empty()).then_some(rows)
}

/// Every pid whose parent chain reaches `root` (not `root` itself).
#[cfg(unix)]
fn descendants_of(root: u32, table: &[(u32, u32)]) -> Vec<u32> {
    let mut found: Vec<u32> = Vec::new();
    let mut frontier = vec![root];
    while let Some(parent) = frontier.pop() {
        for &(pid, ppid) in table {
            if ppid == parent && pid != root && !found.contains(&pid) {
                found.push(pid);
                frontier.push(pid);
            }
        }
    }
    found
}

/// Kills the render's descendants, listing again until no new one appears, and then the render
/// itself. Only pids found below the render's own pid are signalled. Without a usable `ps` only
/// the direct child is killed and `CHILDREN_MAY_RUN` is set.
/// No SIGSTOP first: on macOS, stopping a process that is still being started froze the machine.
/// shortcut: a child forked between the listing and its parent's kill survives, use a cgroup or
/// job object if that is ever seen.
#[cfg(unix)]
fn kill_tree(child: &mut Child) {
    kill_tree_and_record(child, process_table, &CHILDREN_MAY_RUN);
}

/// Kills the tree and records whether `timeout_message` must warn about surviving children.
/// Reset on every timeout, so an old `ps` failure does not mark later timeouts.
#[cfg(unix)]
fn kill_tree_and_record(
    child: &mut Child,
    list: impl Fn() -> Option<Vec<(u32, u32)>>,
    may_run: &std::sync::atomic::AtomicBool,
) {
    let listed = kill_tree_with(child, list);
    may_run.store(!listed, std::sync::atomic::Ordering::Relaxed);
}

/// Returns false when the process table could not be listed.
#[cfg(unix)]
fn kill_tree_with(child: &mut Child, list: impl Fn() -> Option<Vec<(u32, u32)>>) -> bool {
    let root = child.id();
    let mut known: Vec<u32> = Vec::new();
    let mut listed = true;
    for _ in 0..64 {
        let Some(table) = list() else {
            listed = false;
            break;
        };
        let fresh: Vec<u32> = descendants_of(root, &table)
            .into_iter()
            .filter(|pid| !known.contains(pid))
            .collect();
        if fresh.is_empty() {
            break;
        }
        for &pid in &fresh {
            signal("KILL", pid);
        }
        known.extend(fresh);
    }
    let _ = child.kill();
    let _ = child.wait();
    listed
}

#[cfg(not(unix))]
fn kill_tree(child: &mut Child) {
    let _ = child.kill();
    let _ = child.wait();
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
            kill_tree(child);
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

fn children_note(children_may_run: bool) -> &'static str {
    if children_may_run {
        " (ps unavailable: child processes of the render may still be running)"
    } else {
        ""
    }
}

pub(crate) fn timeout_message() -> String {
    timeout_message_for(&CHILDREN_MAY_RUN)
}

fn timeout_message_for(may_run: &std::sync::atomic::AtomicBool) -> String {
    let note = children_note(may_run.load(std::sync::atomic::Ordering::Relaxed));
    format!(
        "OpenSCAD timed out after {} seconds{note}",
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
    fn descendants_are_found_through_the_parent_chain_only() {
        // 10 -> 11 -> 12, 10 -> 13; 20 -> 21 is unrelated; 30 is an orphan under pid 1.
        let table = [
            (10, 1),
            (11, 10),
            (12, 11),
            (13, 10),
            (20, 1),
            (21, 20),
            (30, 1),
        ];
        let mut found = descendants_of(10, &table);
        found.sort_unstable();
        assert_eq!(found, vec![11, 12, 13]);
        assert!(descendants_of(99, &table).is_empty());
    }

    #[cfg(unix)]
    #[test]
    fn timeout_stops_a_background_sleep_that_holds_the_pipes_open() {
        use std::{fs, os::unix::fs::PermissionsExt};
        let dir = env::temp_dir().join(format!("scad-tree-{}", scad_core::unique_suffix()));
        fs::create_dir_all(&dir).unwrap();
        let pid_file = dir.join("pid");
        let script = dir.join("tree");
        fs::write(
            &script,
            format!(
                "#!/bin/sh\nsleep 30 &\necho $! > '{}'\nwait\n",
                pid_file.display()
            ),
        )
        .unwrap();
        fs::set_permissions(&script, fs::Permissions::from_mode(0o700)).unwrap();
        let started = Instant::now();
        let result = run_with_timeout(&mut Command::new(&script), Duration::from_secs(1));
        let elapsed = started.elapsed();
        let pid = fs::read_to_string(&pid_file).unwrap_or_default();
        let pid = pid.trim().to_owned();
        let deadline = Instant::now() + Duration::from_secs(3);
        let alive = loop {
            let up = !pid.is_empty()
                && Command::new("ps")
                    .args(["-o", "stat=", "-p", &pid])
                    .output()
                    .is_ok_and(|out| {
                        let state = String::from_utf8_lossy(&out.stdout);
                        !state.trim().is_empty() && !state.trim().starts_with('Z')
                    });
            if !up || Instant::now() >= deadline {
                break up;
            }
            thread::sleep(Duration::from_millis(50));
        };
        if alive {
            signal("KILL", pid.parse().unwrap());
        }
        let _ = fs::remove_dir_all(&dir);
        assert!(matches!(result, Err(RunError::TimedOut)));
        assert!(elapsed < Duration::from_secs(10), "took {elapsed:?}");
        assert!(!pid.is_empty(), "script did not record the sleep pid");
        assert!(!alive, "background sleep {pid} survived the timeout");
    }

    #[cfg(unix)]
    #[test]
    fn without_a_process_listing_only_the_direct_child_is_killed_and_the_note_is_set() {
        let mut child = Command::new("/bin/sh")
            .args(["-c", "exec sleep 30"])
            .spawn()
            .unwrap();
        let listed = kill_tree_with(&mut child, || None);
        assert!(!listed, "a missing ps must be reported");
        assert!(
            child.try_wait().unwrap().is_some(),
            "direct child must be dead and reaped"
        );
        assert!(children_note(!listed).contains("may still be running"));
    }

    // Its own flag: other tests that time out in the same process set the shared one.
    #[cfg(unix)]
    #[test]
    fn timeout_message_carries_the_children_note_only_after_a_failed_listing() {
        let spawn = || {
            Command::new("/bin/sh")
                .args(["-c", "exec sleep 30"])
                .spawn()
                .unwrap()
        };
        let flag = std::sync::atomic::AtomicBool::new(false);
        let mut child = spawn();
        kill_tree_and_record(&mut child, || None, &flag);
        assert!(child.try_wait().unwrap().is_some());
        assert!(
            timeout_message_for(&flag).contains("may still be running"),
            "{}",
            timeout_message_for(&flag)
        );
        // Negative control: a successful listing on the next timeout clears the note.
        let mut child = spawn();
        let pid = child.id();
        kill_tree_and_record(&mut child, || Some(vec![(pid, 1)]), &flag);
        assert!(child.try_wait().unwrap().is_some());
        assert!(
            !timeout_message_for(&flag).contains("may still be running"),
            "{}",
            timeout_message_for(&flag)
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_process_that_finishes_in_time_is_not_a_timeout() {
        let mut command = Command::new("/bin/sh");
        command.args(["-c", "sleep 0.1 & wait; echo done"]);
        let output = run_with_timeout(&mut command, Duration::from_secs(5)).unwrap();
        assert!(output.status.success());
        assert_eq!(output.stdout, b"done\n");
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
