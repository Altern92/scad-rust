//! F-03: a render that times out is stopped with its whole process tree, and only that tree.
//! The render stays in scad-check's process group, so Ctrl-C (SIGINT to the terminal's group)
//! and the MCP per-call group kill still reach it.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
// The stubs are shell scripts and the checks signal Unix processes; Windows keeps today's behaviour.
#![cfg(unix)]

use serde_json::{Value, json};
use std::{
    fs,
    io::Write,
    os::unix::{fs::PermissionsExt, process::CommandExt},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    thread,
    time::{Duration, Instant},
};

struct Dir(PathBuf);

impl Dir {
    fn new(prefix: &str) -> Self {
        let dir = std::env::temp_dir().join(format!(
            "{prefix}-{}-{}",
            std::process::id(),
            scad_core::unique_suffix()
        ));
        fs::create_dir_all(dir.join("project/parts")).unwrap();
        Self(dir.canonicalize().unwrap())
    }

    fn project(&self) -> PathBuf {
        self.0.join("project")
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn write_exec(path: &Path, body: &str) {
    fs::write(path, body).unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(0o700)).unwrap();
}

/// True while `pid` exists and is not a zombie.
fn alive(pid: &str) -> bool {
    let ps = Command::new("ps")
        .args(["-o", "stat=", "-p", pid])
        .output()
        .unwrap();
    let state = String::from_utf8_lossy(&ps.stdout);
    let state = state.trim();
    !state.is_empty() && !state.starts_with('Z')
}

/// SIGKILL is not instant: poll for up to three seconds and return the pids still running.
fn still_running(pids: &[String]) -> Vec<String> {
    let deadline = Instant::now() + Duration::from_secs(3);
    loop {
        let left: Vec<String> = pids.iter().filter(|pid| alive(pid)).cloned().collect();
        if left.is_empty() || Instant::now() >= deadline {
            return left;
        }
        thread::sleep(Duration::from_millis(50));
    }
}

fn kill_all(pids: &[String]) {
    for pid in pids {
        let _ = Command::new("/bin/kill")
            .args(["-s", "KILL", pid])
            .stderr(Stdio::null())
            .status();
    }
}

fn read_pids(path: &Path) -> Vec<String> {
    let text = fs::read_to_string(path).unwrap_or_default();
    text.split_whitespace().map(str::to_owned).collect()
}

fn wait_bounded(child: &mut Child, limit: Duration) -> Option<std::process::ExitStatus> {
    let start = Instant::now();
    loop {
        if let Some(status) = child.try_wait().unwrap() {
            return Some(status);
        }
        if start.elapsed() >= limit {
            return None;
        }
        thread::sleep(Duration::from_millis(20));
    }
}

fn scad_check(dir: &Dir) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_scad-check"));
    command
        .current_dir(dir.project())
        .env("SCAD_RECEIPT_KEY", dir.0.join("receipt.key"))
        .env("SCAD_MODELER_LOG_DIR", dir.0.join("log"))
        .env("SCAD_PYTHON", dir.0.join("missing-python"))
        .env("SCAD_NO_CACHE", "1")
        .env("TMPDIR", &dir.0)
        .env_remove("BUILD_DIR")
        .env_remove("SCAD_GEOMETRY_STATS")
        .env_remove("BACKEND");
    command
}

/// A stub OpenSCAD that does not `exec`: it starts a background sleep and a background shell
/// that ignores SIGTERM and has a sleeping child of its own (a grandchild of the render), records
/// every pid in `$PIDS`, then waits for them.
const TREE_STUB: &str = r#"#!/bin/sh
if [ "$1" = "--version" ]; then echo 'OpenSCAD version 2021.01'; exit 0; fi
sleep 30 &
echo $! >> "$PIDS"
sh -c 'trap "" TERM; echo $$ >> "$PIDS"; sleep 30 & echo $! >> "$PIDS"; wait' &
wait
"#;

#[test]
fn render_timeout_stops_background_children_and_grandchildren_but_not_unrelated_processes() {
    let dir = Dir::new("scad-render-tree");
    let stub = dir.0.join("openscad-tree");
    let pids = dir.0.join("pids");
    write_exec(&stub, TREE_STUB);
    fs::write(dir.project().join("parts/slow.scad"), "cube(10);\n").unwrap();
    // Started by the test itself, outside the render tree: it must survive.
    let mut unrelated = Command::new("sleep").arg("30").spawn().unwrap();
    let unrelated_pid = unrelated.id().to_string();

    let stdout_path = dir.0.join("stdout");
    let stderr_path = dir.0.join("stderr");
    let started = Instant::now();
    let mut child = scad_check(&dir)
        .env("OPENSCAD", &stub)
        .env("PIDS", &pids)
        .env("SCAD_RENDER_TIMEOUT_S", "1")
        .args(["validate", "--all"])
        .stdout(fs::File::create(&stdout_path).unwrap())
        .stderr(fs::File::create(&stderr_path).unwrap())
        .spawn()
        .unwrap();
    // Old code: the child shell is killed, but its background sleeps keep the output pipes open
    // and scad-check waits for them for the full 30 s.
    let status = wait_bounded(&mut child, Duration::from_secs(8));
    let elapsed = started.elapsed();
    let recorded = read_pids(&pids);
    if status.is_none() {
        let _ = child.kill();
        let _ = child.wait();
    }
    let left = still_running(&recorded);
    let unrelated_alive = unrelated.try_wait().unwrap().is_none();
    kill_all(&left);
    let _ = unrelated.kill();
    let _ = unrelated.wait();
    let stdout = fs::read_to_string(&stdout_path).unwrap_or_default();
    let stderr = fs::read_to_string(&stderr_path).unwrap_or_default();

    let status = status.unwrap_or_else(|| {
        panic!("validate did not return within 8 s of a 1 s render limit ({elapsed:?})\n{stdout}\n{stderr}")
    });
    assert!(
        recorded.len() >= 3,
        "the stub did not start its children: {recorded:?}\n{stdout}\n{stderr}"
    );
    assert!(
        left.is_empty(),
        "descendants of the timed-out render still run: {left:?} of {recorded:?}"
    );
    assert!(
        unrelated_alive,
        "an unrelated process {unrelated_pid} outside the render tree was signalled"
    );
    assert_eq!(status.code(), Some(1), "{stdout}\n{stderr}");
    assert!(
        stdout.contains("CHECK_RESULT render=FAIL"),
        "{stdout}\n{stderr}"
    );
    assert!(
        stdout.contains("timed out after 1 seconds")
            || stderr.contains("timed out after 1 seconds"),
        "{stdout}\n{stderr}"
    );
}

fn openscad_available() -> bool {
    let exe = std::env::var_os("OPENSCAD").unwrap_or_else(|| "openscad".into());
    let banner = Command::new(exe)
        .arg("--version")
        .output()
        .is_ok_and(|output| {
            format!(
                "{}{}",
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr)
            )
            .contains("OpenSCAD")
        });
    assert!(
        banner || std::env::var("SCAD_TEST_REQUIRE_TOOLS").as_deref() != Ok("1"),
        "SCAD_TEST_REQUIRE_TOOLS=1 but OpenSCAD version banner was not found"
    );
    banner
}

fn copy_dir(from: &Path, to: &Path) {
    fs::create_dir_all(to).unwrap();
    for entry in fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let target = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy_dir(&entry.path(), &target);
        } else {
            fs::copy(entry.path(), target).unwrap();
        }
    }
}

/// Negative control: a normal render through a wrapper that runs OpenSCAD as a child (so the
/// render has a descendant) still passes on the clean `minimal_fit` example.
#[test]
fn normal_render_through_a_non_exec_wrapper_is_unaffected() {
    if !openscad_available() {
        return;
    }
    let real = std::env::var_os("OPENSCAD").unwrap_or_else(|| "openscad".into());
    let dir = Dir::new("scad-render-normal");
    let example = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../examples/minimal_fit");
    let _ = fs::remove_dir_all(dir.project());
    copy_dir(&example, &dir.project());
    let wrapper = dir.0.join("openscad-wrapper");
    write_exec(&wrapper, "#!/bin/sh\n\"$REAL_OPENSCAD\" \"$@\"\nexit $?\n");
    let output = scad_check(&dir)
        .env("OPENSCAD", &wrapper)
        .env("REAL_OPENSCAD", &real)
        .env("SCAD_RENDER_TIMEOUT_S", "120")
        .args(["validate", "--all"])
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(0), "{stdout}\n{stderr}");
    assert!(
        stdout.contains("CHECK_RESULT render=PASS"),
        "{stdout}\n{stderr}"
    );
    let timed_out = stdout.contains("timed out") || stderr.contains("timed out");
    assert!(!timed_out, "{stdout}\n{stderr}");
}

/// Ctrl-C: the terminal sends SIGINT to scad-check's process group. The render must still be in
/// that group (no `process_group` of its own), so it stops together with scad-check.
#[test]
fn sigint_to_scad_checks_process_group_stops_a_running_render() {
    let dir = Dir::new("scad-render-sigint");
    let stub = dir.0.join("openscad-sleeps");
    let pids = dir.0.join("pids");
    write_exec(
        &stub,
        "#!/bin/sh\nif [ \"$1\" = \"--version\" ]; then echo 'OpenSCAD version 2021.01'; exit 0; fi\necho $$ >> \"$PIDS\"\nexec sleep 30\n",
    );
    fs::write(dir.project().join("parts/slow.scad"), "cube(10);\n").unwrap();
    let mut child = scad_check(&dir)
        .env("OPENSCAD", &stub)
        .env("PIDS", &pids)
        .env("SCAD_RENDER_TIMEOUT_S", "60")
        .args(["validate", "--all"])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        // Stands in for the terminal's foreground group: scad-check leads a group of its own.
        .process_group(0)
        .spawn()
        .unwrap();
    let group = child.id().to_string();
    let deadline = Instant::now() + Duration::from_secs(8);
    while read_pids(&pids).is_empty() && Instant::now() < deadline {
        thread::sleep(Duration::from_millis(20));
    }
    let recorded = read_pids(&pids);
    let target = format!("-{group}");
    let _ = Command::new("/bin/kill")
        .args(["-s", "INT", "--", &target])
        .status();
    let status = wait_bounded(&mut child, Duration::from_secs(5));
    if status.is_none() {
        let _ = Command::new("/bin/kill")
            .args(["-s", "KILL", "--", &target])
            .status();
        let _ = child.wait();
    }
    let left = still_running(&recorded);
    kill_all(&left);
    assert!(!recorded.is_empty(), "the stub OpenSCAD never ran");
    assert!(status.is_some(), "scad-check did not stop on SIGINT");
    let why = "the render survived SIGINT to scad-check's process group";
    assert!(left.is_empty(), "{why}: {left:?}");
}

/// Regression guard: the MCP per-call limit kills the call's process group; a render started by
/// that call through a non-`exec` wrapper must not leave a grandchild behind.
#[test]
fn mcp_timeout_leaves_no_grandchild_of_a_render_behind() {
    let dir = Dir::new("scad-render-mcp");
    let stub = dir.0.join("openscad-tree");
    write_exec(&stub, TREE_STUB);
    fs::write(dir.project().join("parts/slow.scad"), "cube(1);\n").unwrap();
    // TREE_STUB's sleeps live for 30 s, longer than the largest MCP timeout below.
    for timeout_s in [1, 4, 16] {
        let pids = dir.0.join(format!("pids-{timeout_s}"));
        let mut child = Command::new(env!("CARGO_BIN_EXE_scad-check"))
            .args(["mcp", "--root"])
            .arg(dir.project())
            .env("OPENSCAD", &stub)
            .env("PIDS", &pids)
            .env("SCAD_MCP_TIMEOUT_S", timeout_s.to_string())
            .env("SCAD_NO_CACHE", "1")
            .env("SCAD_RECEIPT_KEY", "/nonexistent/receipt.key")
            .env("SCAD_PYTHON", "/nonexistent/python")
            .env("SCAD_MODELER_LOG_DIR", &dir.0)
            .env("TMPDIR", &dir.0)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        {
            let mut stdin = child.stdin.take().unwrap();
            let request = json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call",
                "params": {"name": "validate", "arguments": {"all": true}}});
            writeln!(stdin, "{request}").unwrap();
        }
        let mut stdout = child.stdout.take().unwrap();
        let reader = thread::spawn(move || {
            let mut text = String::new();
            let _ = std::io::Read::read_to_string(&mut stdout, &mut text);
            text
        });
        // MCP startup and shutdown can be delayed by a loaded host; the configured timeout
        // controls the call, while this bound leaves ample time for the server to report it.
        let status = wait_bounded(&mut child, Duration::from_secs(timeout_s + 30));
        if status.is_none() {
            let _ = child.kill();
            let _ = child.wait();
        }
        let recorded = read_pids(&pids);
        let left = still_running(&recorded);
        kill_all(&left);
        let text = if status.is_some() {
            reader.join().unwrap()
        } else {
            String::new()
        };
        assert!(
            status.is_some(),
            "scad-check mcp did not finish at {timeout_s}s"
        );
        if recorded.is_empty() {
            continue;
        }
        let why = "render descendants survived the MCP group kill";
        assert!(left.is_empty(), "{why}: {left:?}");
        let response: Value = serde_json::from_str(text.lines().next().unwrap()).unwrap();
        let doc = &response["result"]["structuredContent"];
        assert_eq!(doc["verdict"], "INCONCLUSIVE", "{response:#}");
        assert_eq!(doc["exit_code"], 5, "{response:#}");
        return;
    }
    panic!("the stub OpenSCAD never ran at MCP limits 1, 4, or 16 seconds");
}
