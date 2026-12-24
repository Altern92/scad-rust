#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! Job 217 (audit 07 F-01): the MCP `emit_part` tool must not leave `--root` through symlinks
//! below `build/mcp-proposals/`, and its description must not claim a single output file.
//! Symlinks are Unix-only.
#![cfg(unix)]

use serde_json::{Value, json};
use std::io::Write;
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::{env, fs};

/// Scratch directory holding the server root and its sibling "outside" directory.
struct Scratch {
    base: PathBuf,
    root: PathBuf,
    outside: PathBuf,
}

impl Scratch {
    fn new() -> Self {
        let base = env::temp_dir().join(format!(
            "scad-217-mcp-{}-{}",
            std::process::id(),
            scad_core::unique_suffix()
        ));
        fs::create_dir_all(&base).unwrap();
        let base = base.canonicalize().unwrap();
        let root = base.join("root");
        let outside = base.join("outside");
        fs::create_dir_all(root.join("build/mcp-proposals")).unwrap();
        fs::create_dir_all(&outside).unwrap();
        Self {
            base,
            root,
            outside,
        }
    }

    fn proposals(&self) -> PathBuf {
        self.root.join("build/mcp-proposals")
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.base);
    }
}

const BOX_WITH_LID: &str = r#"{"version":1,"kind":"box_with_lid","params":{"w":100,"d":60,"h":40,"corner_r":4,"hole":"M4","inset":8},"assumptions":["job 217 probe"],"source":{"brief":"job 217 probe box","date":"2026-12-23"}}"#;

/// Send one request line per entry, close stdin and parse every stdout line.
fn session(root: &Path, requests: &[Value]) -> (Option<i32>, Vec<Value>, String) {
    let mut child = Command::new(env!("CARGO_BIN_EXE_scad-check"))
        .args(["mcp", "--root"])
        .arg(root)
        .env("SCAD_MCP_TIMEOUT_S", "60")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    {
        let mut stdin = child.stdin.take().unwrap();
        for request in requests {
            writeln!(stdin, "{request}").unwrap();
        }
    }
    let output = child.wait_with_output().unwrap();
    let responses = String::from_utf8(output.stdout)
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    (
        output.status.code(),
        responses,
        String::from_utf8_lossy(&output.stderr).into_owned(),
    )
}

fn emit_call(requirements: &str) -> Value {
    json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call",
           "params": {"name": "emit_part", "arguments": {"requirements": requirements}}})
}

fn entries(dir: &Path) -> Vec<String> {
    fn walk(root: &Path, dir: &Path, out: &mut Vec<String>) {
        for entry in fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            out.push(
                path.strip_prefix(root)
                    .unwrap()
                    .to_string_lossy()
                    .into_owned(),
            );
            if fs::symlink_metadata(&path).unwrap().is_dir() {
                walk(root, &path, out);
            }
        }
    }
    let mut out = Vec::new();
    walk(dir, dir, &mut out);
    out.sort();
    out
}

/// One emit_part call for box_with_lid; assert the report's expected refusal.
fn assert_refused(scratch: &Scratch) {
    fs::write(scratch.root.join("req.json"), BOX_WITH_LID).unwrap();
    let before = entries(&scratch.proposals());
    let (code, responses, stderr) = session(&scratch.root, &[emit_call("req.json")]);
    assert_eq!(code, Some(0), "{stderr}");
    assert_eq!(responses.len(), 1, "{stderr}");
    let result = &responses[0]["result"];
    assert_eq!(result["isError"], true, "{result:#}");
    assert_eq!(result["structuredContent"]["exit_code"], 4, "{result:#}");
    assert_eq!(
        entries(&scratch.proposals()),
        before,
        "nothing may be written"
    );
}

#[test]
fn mcp_emit_part_box_with_lid_refuses_a_parts_symlink_out_of_the_root() {
    let scratch = Scratch::new();
    let dir = scratch.outside.join("dir");
    fs::create_dir(&dir).unwrap();
    fs::write(dir.join("box.scad"), "ORIGINAL USER FILE\n").unwrap();
    symlink(&dir, scratch.proposals().join("parts")).unwrap();
    assert_refused(&scratch);
    assert_eq!(entries(&scratch.outside), ["dir", "dir/box.scad"]);
    assert_eq!(
        fs::read_to_string(dir.join("box.scad")).unwrap(),
        "ORIGINAL USER FILE\n"
    );
}

#[test]
fn mcp_emit_part_box_with_lid_refuses_a_dangling_joints_json_symlink() {
    let scratch = Scratch::new();
    symlink(
        scratch.outside.join("new_file_any_name"),
        scratch.proposals().join("joints.json"),
    )
    .unwrap();
    assert_refused(&scratch);
    assert!(entries(&scratch.outside).is_empty());
}

#[test]
fn mcp_emit_part_box_with_lid_refuses_a_genkit_symlink_out_of_the_root() {
    let scratch = Scratch::new();
    let genkit = scratch.outside.join("genkit");
    fs::create_dir(&genkit).unwrap();
    symlink(&genkit, scratch.proposals().join("_genkit")).unwrap();
    assert_refused(&scratch);
    assert_eq!(entries(&scratch.outside), ["genkit"]);
}

#[test]
fn mcp_emit_part_box_with_lid_refuses_a_dangling_assembly_symlink() {
    let scratch = Scratch::new();
    symlink(
        scratch.outside.join("any_new_name"),
        scratch.proposals().join("assembly.scad"),
    )
    .unwrap();
    assert_refused(&scratch);
    assert!(entries(&scratch.outside).is_empty());
}

// Negative control: the same call without symlinks passes and writes only below the root.
#[test]
fn mcp_emit_part_box_with_lid_without_symlinks_passes_and_writes_inside() {
    let scratch = Scratch::new();
    fs::write(scratch.root.join("req.json"), BOX_WITH_LID).unwrap();
    let (code, responses, stderr) = session(&scratch.root, &[emit_call("req.json")]);
    assert_eq!(code, Some(0), "{stderr}");
    let result = &responses[0]["result"];
    assert_eq!(result["isError"], false, "{result:#}");
    assert_eq!(result["structuredContent"]["exit_code"], 0, "{result:#}");
    assert_eq!(result["structuredContent"]["verdict"], "PASS", "{result:#}");
    for file in [
        "parts/box.scad",
        "parts/lid.scad",
        "assembly.scad",
        "joints.json",
        "behavior.json",
        "req.scad",
    ] {
        assert!(scratch.proposals().join(file).is_file(), "{file} missing");
    }
    assert!(entries(&scratch.outside).is_empty());
}

// The label (the requirements path) must not start a new line in a generated file.
#[test]
fn mcp_emit_part_file_name_cannot_inject_a_line_into_generated_files() {
    let scratch = Scratch::new();
    let name = "a\necho INJECTED_LINE_FROM_FILE_NAME #.json";
    fs::write(scratch.root.join(name), BOX_WITH_LID).unwrap();
    let (code, responses, stderr) = session(&scratch.root, &[emit_call(name)]);
    assert_eq!(code, Some(0), "{stderr}");
    assert_eq!(responses.len(), 1, "{stderr}");
    for relative in entries(&scratch.root) {
        let path = scratch.root.join(&relative);
        if !fs::symlink_metadata(&path).unwrap().is_file() {
            continue;
        }
        if let Ok(body) = fs::read_to_string(&path) {
            assert!(
                !body.lines().any(|line| line.starts_with("echo INJECTED")),
                "{relative}:\n{body}"
            );
        }
    }
    assert!(entries(&scratch.outside).is_empty());
}

// The description claimed a single output file; box_with_lid writes several.
#[test]
fn mcp_emit_part_description_does_not_claim_a_single_output_file() {
    let scratch = Scratch::new();
    let list = json!({"jsonrpc": "2.0", "id": 1, "method": "tools/list", "params": {}});
    let (code, responses, stderr) = session(&scratch.root, &[list]);
    assert_eq!(code, Some(0), "{stderr}");
    let tool = responses[0]["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .find(|tool| tool["name"] == "emit_part")
        .unwrap()
        .clone();
    let description = tool["description"].as_str().unwrap();
    assert!(
        !description.contains("written only to build/mcp-proposals/<name>.scad"),
        "{description}"
    );
}
