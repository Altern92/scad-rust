//! Keep every documented command path in the short skill router executable.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::process::{Command, Output};

const SKILL: &str = include_str!("../../../../SKILL.md");
const NESTED_ACTIONS: [&str; 4] = ["add", "list", "search", "show"];

fn help(path: &[&str]) -> Output {
    let mut command = Command::new(env!("CARGO_BIN_EXE_scad-check"));
    command.args(path).arg("--help").output().unwrap()
}

fn command_paths(text: &str) -> Vec<Vec<String>> {
    let words: Vec<&str> = text.split_whitespace().collect();
    let mut paths = Vec::new();
    for (index, word) in words.iter().enumerate() {
        let word = word.trim_matches(|c: char| !c.is_ascii_alphanumeric() && c != '-');
        if word != "scad-check" {
            continue;
        }
        let Some(command) = words
            .get(index + 1)
            .copied()
            .map(|word| word.trim_matches(|c: char| !c.is_ascii_alphanumeric() && c != '-'))
            .filter(|word| {
                word.as_bytes().first().is_some_and(u8::is_ascii_lowercase)
                    && word
                        .bytes()
                        .all(|byte| byte.is_ascii_lowercase() || byte == b'-')
            })
        else {
            continue;
        };
        let mut path = vec![command.to_owned()];
        if let Some(action) = words
            .get(index + 2)
            .copied()
            .map(|word| word.trim_matches(|c: char| !c.is_ascii_alphanumeric() && c != '-'))
            && NESTED_ACTIONS.contains(&action)
        {
            path.push(action.to_owned());
        }
        if !paths.contains(&path) {
            paths.push(path);
        }
    }
    paths
}

#[test]
fn every_documented_scad_check_command_has_help() {
    let paths = command_paths(SKILL);
    assert!(
        !paths.is_empty(),
        "the skill contains no scad-check commands"
    );
    for path in paths {
        let refs: Vec<&str> = path.iter().map(String::as_str).collect();
        let output = help(&refs);
        assert!(
            output.status.success(),
            "scad-check {} --help failed: {}",
            path.join(" "),
            String::from_utf8_lossy(&output.stderr)
        );
    }
}

#[test]
fn unknown_fake_command_fails_the_same_help_check() {
    let fake = ["codex-fake-command"];
    let output = help(&fake);
    println!(
        "negative case: scad-check {} --help exited {:?}: {}",
        fake[0],
        output.status.code(),
        String::from_utf8_lossy(&output.stderr).trim()
    );
    assert!(!output.status.success(), "fake command unexpectedly passed");
}
