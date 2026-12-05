//! `scad-check mcp` over stdio (NEXT.md [G] MCP interface): handshake, tool list and the
//! JSON-RPC error paths. stdout must carry only JSON-RPC lines.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use serde_json::{Value, json};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

const RESULT_SCHEMA: &str = include_str!("../../../../schema/result.schema.json");

struct Root(PathBuf);

impl Root {
    fn new() -> Self {
        let dir = std::env::temp_dir().join(format!(
            "scad-mcp-test-{}-{}",
            std::process::id(),
            scad_core::unique_suffix()
        ));
        std::fs::create_dir_all(dir.join("parts")).unwrap();
        Self(dir.canonicalize().unwrap())
    }
}

impl Drop for Root {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

struct Session {
    responses: Vec<Value>,
    stderr: String,
    code: Option<i32>,
}

/// Send `requests` (one per line), close stdin, collect every stdout line as JSON.
fn session(root: &Path, requests: &[String], env: &[(&str, &Path)]) -> Session {
    let mut command = Command::new(env!("CARGO_BIN_EXE_scad-check"));
    command
        .args(["mcp", "--root"])
        .arg(root)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    for (key, value) in env {
        command.env(key, value);
    }
    let mut child = command.spawn().unwrap();
    {
        let mut stdin = child.stdin.take().unwrap();
        for request in requests {
            writeln!(stdin, "{request}").unwrap();
        }
    }
    let output = child.wait_with_output().unwrap();
    let stdout = String::from_utf8(output.stdout).unwrap();
    let responses = stdout
        .lines()
        .map(|line| {
            let value: Value = serde_json::from_str(line)
                .map_err(|e| format!("non-JSON line on stdout: {line:?}: {e}"))
                .unwrap();
            assert_eq!(value["jsonrpc"], "2.0", "{line}");
            value
        })
        .collect();
    Session {
        responses,
        stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
        code: output.status.code(),
    }
}

fn request(id: i64, method: &str, params: Value) -> String {
    json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}).to_string()
}

// AC-1, AC-2: handshake, exact tool set, valid 2020-12 input schemas, outputSchema is the
// result schema; ping; unknown method; bad JSON; version negotiation.
#[test]
fn handshake_tools_list_and_jsonrpc_errors() {
    let root = Root::new();
    let s = session(
        &root.0,
        &[
            request(
                1,
                "initialize",
                json!({"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "t", "version": "0"}}),
            ),
            json!({"jsonrpc": "2.0", "method": "notifications/initialized"}).to_string(),
            request(2, "tools/list", json!({})),
            request(3, "ping", json!({})),
            request(4, "resources/list", json!({})),
            "{not json".into(),
            request(5, "initialize", json!({"protocolVersion": "1999-01-01"})),
            request(6, "initialize", json!({"protocolVersion": "2025-11-25"})),
            json!({"jsonrpc": "2.0", "id": {"x": 1}, "method": "ping"}).to_string(),
        ],
        &[],
    );
    assert_eq!(s.code, Some(0), "{}", s.stderr);
    let r = &s.responses;
    assert_eq!(r.len(), 8, "the notification must get no response: {r:#?}");
    assert_eq!(r[0]["id"], 1);
    assert_eq!(r[0]["result"]["protocolVersion"], "2025-06-18");
    assert!(r[0]["result"]["capabilities"]["tools"].is_object());
    assert_eq!(r[0]["result"]["serverInfo"]["name"], "scad-check");

    let tools = r[1]["result"]["tools"].as_array().unwrap();
    let mut names: Vec<&str> = tools.iter().map(|t| t["name"].as_str().unwrap()).collect();
    names.sort_unstable();
    assert_eq!(names, ["check_rules", "emit_part", "measure", "validate"]);
    let result_schema: Value = serde_json::from_str(RESULT_SCHEMA).unwrap();
    for tool in tools {
        let input = &tool["inputSchema"];
        assert_eq!(
            input["$schema"],
            "https://json-schema.org/draft/2020-12/schema"
        );
        assert_eq!(input["additionalProperties"], false, "{tool}");
        assert!(jsonschema::draft202012::meta::is_valid(input), "{tool}");
        assert!(jsonschema::validator_for(input).is_ok(), "{tool}");
        assert_eq!(tool["outputSchema"], result_schema, "{}", tool["name"]);
        let hints = &tool["annotations"];
        assert_eq!(hints["destructiveHint"], false);
        assert_eq!(hints["openWorldHint"], false);
    }
    let input = |name: &str| {
        let tool = tools.iter().find(|t| t["name"] == name).unwrap();
        jsonschema::validator_for(&tool["inputSchema"]).unwrap()
    };
    assert!(input("validate").is_valid(&json!({"all": true})));
    assert!(input("validate").is_valid(&json!({"part": "parts/a.scad"})));
    assert!(!input("validate").is_valid(&json!({"part": "a.scad", "all": true})));
    assert!(!input("validate").is_valid(&json!({"part": "--result-json=/x"})));
    assert!(!input("measure").is_valid(&json!({"stls": []})));
    assert!(!input("emit_part").is_valid(&json!({"requirements": "r.json", "quote": "x"})));

    assert_eq!(r[2]["result"], json!({}));
    assert_eq!(r[3]["error"]["code"], -32601);
    assert_eq!(r[4]["error"]["code"], -32700);
    assert_eq!(r[4]["id"], Value::Null);
    assert_eq!(r[5]["result"]["protocolVersion"], "2025-06-18");
    assert_eq!(r[6]["result"]["protocolVersion"], "2025-11-25");
    assert_eq!(r[7]["error"]["code"], -32600);
}

#[test]
fn bad_root_is_exit_4_with_nothing_on_stdout() {
    let missing = std::env::temp_dir().join(format!("scad-mcp-no-root-{}", std::process::id()));
    let s = session(&missing, &[request(1, "ping", json!({}))], &[]);
    assert_eq!(s.code, Some(4));
    assert!(s.responses.is_empty());
    assert!(s.stderr.contains("--root"), "{}", s.stderr);
}
