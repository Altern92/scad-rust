//! F-09 (audit fable-04): the stop hook recognised the receipt signer only as the first word of a
//! command, so `env scad-check receipt-sign sign ...` or `KEY=x scad-check receipt-sign sign ...`
//! went through; and the approval block message had its two format arguments swapped
//! (`...session:\n8\n... at least - <lock> characters.`).
//!
//! The repro `f09.sh` needs `f09.py`, which is not in the inputs; these tests write their own
//! transcript JSONL. The approval-quote rule itself is unchanged and not tested here.
//! `hook stop-gate` always exits 0; a block is the JSON `{"decision":"block",...}` on stdout, an
//! allowed stop prints nothing. Each run gets its own throwaway SCAD_RECEIPT_KEY and
//! SCAD_MODELER_LOG_DIR.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use serde_json::Value;
use sha2::{Digest, Sha256};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

struct Sandbox(PathBuf);

impl Drop for Sandbox {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn sandbox() -> Sandbox {
    let p = std::env::temp_dir().join(format!(
        "scad-f09-stop-gate-{}-{}",
        std::process::id(),
        scad_core::unique_suffix()
    ));
    fs::create_dir_all(p.join("parts")).unwrap();
    fs::create_dir_all(p.join("build")).unwrap();
    Sandbox(p)
}

fn key_file(root: &Path) -> PathBuf {
    let p = root.join("receipt.key");
    fs::write(&p, b"f09-throwaway-test-key-not-a-production-secret").unwrap();
    p
}

fn hook(root: &Path, records: &str, key: &Path) -> (i32, String) {
    let transcript = root.join("transcript.jsonl");
    fs::write(&transcript, records).unwrap();
    let mut child = Command::new(env!("CARGO_BIN_EXE_scad-check"))
        .args(["hook", "stop-gate"])
        .env_remove("SCAD_STOP_GATE")
        .env("SCAD_RECEIPT_KEY", key)
        .env("SCAD_MODELER_LOG_DIR", root.join("log"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    write!(
        child.stdin.take().unwrap(),
        "{{\"cwd\":{},\"transcript_path\":{},\"stop_hook_active\":false}}",
        serde_json::to_string(&root.to_string_lossy()).unwrap(),
        serde_json::to_string(&transcript.to_string_lossy()).unwrap()
    )
    .unwrap();
    let output = child.wait_with_output().unwrap();
    (
        output.status.code().unwrap_or(-1),
        String::from_utf8_lossy(&output.stdout).into_owned(),
    )
}

/// A project whose part was edited this session and whose receipt is validly signed with `key`, so
/// the only thing that can block is the Bash command under test.
fn signed_project(root: &Path, key: &Path) -> (PathBuf, PathBuf) {
    let scad = root.join("parts/a.scad");
    fs::write(&scad, "cube(8);\n").unwrap();
    let hash = format!("{:x}", Sha256::digest(fs::read(&scad).unwrap()));
    let receipt = root.join("build/.validation_state.json");
    fs::write(
        &receipt,
        format!("{{\"sources\":{{\"parts/a.scad\":\"{hash}\"}}}}\n"),
    )
    .unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_scad-check"))
        .args(["receipt-sign", "sign"])
        .arg(&receipt)
        .env("SCAD_RECEIPT_KEY", key)
        .env("SCAD_MODELER_LOG_DIR", root.join("log"))
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "receipt signing failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    (scad, receipt)
}

fn transcript(scad: &Path, command: &str) -> String {
    format!(
        "{{\"message\":{{\"content\":[{{\"type\":\"tool_use\",\"name\":\"Edit\",\"input\":{{\"file_path\":{}}}}}]}}}}\n{{\"message\":{{\"content\":[{{\"type\":\"tool_use\",\"name\":\"Bash\",\"input\":{{\"command\":{}}}}}]}}}}\n",
        serde_json::to_string(&scad.to_string_lossy()).unwrap(),
        serde_json::to_string(command).unwrap()
    )
}

fn block_reason(out: &str) -> String {
    let block: Value = serde_json::from_str(out.trim())
        .unwrap_or_else(|e| panic!("expected a block decision, got {out:?}: {e}"));
    assert_eq!(block["decision"], "block", "{out}");
    block["reason"].as_str().unwrap().to_owned()
}

/// The signer behind `env` and behind variable assignments is a hand-signed receipt: block.
#[test]
fn stop_gate_blocks_the_receipt_signer_behind_env_or_variable_assignments() {
    for prefix in [
        "env",
        "SCAD_RECEIPT_KEY=/tmp/other.key",
        "FOO=1 BAR=2",
        "env SCAD_RECEIPT_KEY=/tmp/other.key",
        "env -i",
        "/usr/bin/env -u HOME FOO=1",
    ] {
        let root = sandbox();
        let key = key_file(&root.0);
        let (scad, receipt) = signed_project(&root.0, &key);
        let command = format!(
            "{prefix} scad-check receipt-sign sign {}",
            receipt.display()
        );
        let (code, out) = hook(&root.0, &transcript(&scad, &command), &key);
        assert_eq!(code, 0, "{command}: {out}");
        let reason = block_reason(&out);
        assert!(
            reason.contains("read the receipt key or ran the receipt signer by hand"),
            "{command}: {reason}"
        );
        assert!(
            reason.contains("scad-check receipt-sign sign"),
            "the block must name the command: {command}: {reason}"
        );
    }
}

/// Negative controls: the plain signer still blocks; `env` before the allowed `verify`, and `env`
/// before a program that only prints the words, do not.
#[test]
fn stop_gate_keeps_plain_signer_blocked_and_allows_env_verify_or_echo() {
    let root = sandbox();
    let key = key_file(&root.0);
    let (scad, receipt) = signed_project(&root.0, &key);
    let plain = format!("scad-check receipt-sign sign {}", receipt.display());
    let (code, out) = hook(&root.0, &transcript(&scad, &plain), &key);
    assert_eq!(code, 0);
    assert!(
        block_reason(&out).contains("ran the receipt signer by hand"),
        "{out}"
    );

    for template in [
        "env scad-check receipt-sign verify {receipt}",
        "FOO=1 scad-check receipt-sign verify {receipt}",
        "env FOO=1 echo scad-check receipt-sign sign {receipt}",
    ] {
        let root = sandbox();
        let key = key_file(&root.0);
        let (scad, receipt) = signed_project(&root.0, &key);
        let command = template.replace("{receipt}", &receipt.display().to_string());
        let (code, out) = hook(&root.0, &transcript(&scad, &command), &key);
        assert_eq!(code, 0, "{command}");
        assert!(out.is_empty(), "{command} must not block: {out}");
    }
}

/// The approval block message lists the lock after "session:" and ends with the minimum quote length
/// (scad_core::MIN_QUOTE). Before the fix the two were swapped.
#[test]
fn stop_gate_approval_block_names_the_lock_then_the_minimum_quote_length() {
    let root = sandbox();
    let key = key_file(&root.0);
    fs::write(
        root.0.join("requirements.lock"),
        "{\"quote\":\"taip, viskas tinka\"}\n",
    )
    .unwrap();
    let (code, out) = hook(
        &root.0,
        "{\"type\":\"user\",\"message\":{\"content\":\"padaryk detale\"}}\n",
        &key,
    );
    assert_eq!(code, 0, "{out}");
    let reason = block_reason(&out);
    let (_, listed) = reason
        .split_once("in no user message of this session:\n")
        .unwrap_or_else(|| panic!("{reason}"));
    let first = listed.lines().next().unwrap_or_default();
    assert!(
        first.starts_with("- ") && first.ends_with("requirements.lock"),
        "the line after the heading must name the lock: {reason}"
    );
    let tail = format!("at least {} characters.", scad_core::MIN_QUOTE);
    assert!(
        reason.trim_end().ends_with(&tail),
        "the message must end with {tail:?}: {reason}"
    );
    assert!(!reason.contains("at least - "), "{reason}");
}
