//! `validation-log`: a byte-compatible port of validation_log.py's argparse front end.

use super::argparse::{looks_like_option, option_name};
use crate::output::CliOutput;
use scad_checks::validation_log;
use scad_core::ExitMap;
use std::ffi::OsString;

pub(crate) const VALIDATION_LOG_EXIT: ExitMap = ExitMap {
    pass: 0,
    fail: 0,
    degraded: None,
    usage: 2,
    extra: &[],
};

const VALIDATION_LOG_HELP: &str = include_str!("../../help/validation_log.txt");
const VALIDATION_LOG_USAGE: &str = "usage: validation_log.py [-h] --checker CHECKER --exit EXIT_CODE --command\n                         COMMAND [--summary SUMMARY] [--project PROJECT]";

// `main` sends argv[1] == "validation-log" to `validation_log_cli`; clap parses it only after a
// global flag.
#[derive(Debug, clap::Args)]
pub(crate) struct ValidationLog {
    #[arg(long)]
    checker: String,
    #[arg(long = "exit")]
    exit_code: i32,
    #[arg(long)]
    command: String,
    #[arg(long, default_value = "")]
    summary: String,
    #[arg(long)]
    project: Option<String>,
}

impl ValidationLog {
    pub(crate) fn run(self) -> CliOutput {
        let Self {
            checker,
            exit_code,
            command,
            summary,
            project,
        } = self;
        CliOutput::from_outcome(
            validation_log::run(&checker, exit_code, &command, &summary, project.as_deref()),
            VALIDATION_LOG_EXIT,
        )
    }
}

impl CliOutput {
    fn validation_log_usage_error(message: String) -> Self {
        Self {
            stdout: String::new(),
            stderr: format!("{VALIDATION_LOG_USAGE}\nvalidation_log.py: error: {message}\n"),
            exit_code: VALIDATION_LOG_EXIT.usage,
            ..Default::default()
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum ValidationLogOption {
    Help,
    Checker,
    Exit,
    Command,
    Summary,
    Project,
}

#[derive(Debug, Eq, PartialEq)]
enum ValidationLogArgs {
    Help,
    Run {
        checker: String,
        exit_code: i32,
        command: String,
        summary: String,
        project: Option<String>,
    },
    Error(String),
}

fn resolve_validation_log_option(name: &str) -> Result<Option<ValidationLogOption>, String> {
    if name == "-h" {
        return Ok(Some(ValidationLogOption::Help));
    }
    if !name.starts_with("--") {
        return Ok(None);
    }
    let known = [
        ("--checker", ValidationLogOption::Checker),
        ("--exit", ValidationLogOption::Exit),
        ("--command", ValidationLogOption::Command),
        ("--summary", ValidationLogOption::Summary),
        ("--project", ValidationLogOption::Project),
        ("--help", ValidationLogOption::Help),
    ];
    if let Some((_, option)) = known.iter().find(|(long, _)| *long == name) {
        return Ok(Some(*option));
    }
    let matches: Vec<_> = known
        .iter()
        .filter(|(long, _)| long.starts_with(name))
        .collect();
    match matches.as_slice() {
        [] => Ok(None),
        [(_, option)] => Ok(Some(*option)),
        _ => Err(format!(
            "ambiguous option: {name} could match {}",
            matches
                .iter()
                .map(|(long, _)| *long)
                .collect::<Vec<_>>()
                .join(", ")
        )),
    }
}

fn validation_log_option_name(option: ValidationLogOption) -> Option<&'static str> {
    match option {
        ValidationLogOption::Checker => Some("--checker"),
        ValidationLogOption::Exit => Some("--exit"),
        ValidationLogOption::Command => Some("--command"),
        ValidationLogOption::Summary => Some("--summary"),
        ValidationLogOption::Project => Some("--project"),
        ValidationLogOption::Help => None,
    }
}

fn parse_validation_log_args(args: &[OsString]) -> ValidationLogArgs {
    let mut checker = None;
    let mut exit_code = None;
    let mut command = None;
    let mut summary = String::new();
    let mut project = None;
    let mut unrecognized = Vec::new();
    let mut options_ended = false;
    let mut index = 0;

    while index < args.len() {
        let raw = args[index].to_string_lossy();
        if !options_ended && raw == "--" {
            unrecognized.push(raw.into_owned());
            options_ended = true;
            index += 1;
            continue;
        }
        if !options_ended {
            let (name, inline_value) = option_name(&raw);
            match resolve_validation_log_option(name) {
                Err(error) => return ValidationLogArgs::Error(error),
                Ok(Some(ValidationLogOption::Help)) => {
                    if inline_value.is_some() {
                        return ValidationLogArgs::Error(format!(
                            "argument -h/--help: ignored explicit argument '{}'",
                            inline_value.unwrap_or_default()
                        ));
                    }
                    return ValidationLogArgs::Help;
                }
                Ok(Some(option)) => {
                    let Some(option_label) = validation_log_option_name(option) else {
                        return ValidationLogArgs::Error(
                            "invalid validation-log option".to_owned(),
                        );
                    };
                    let value = if let Some(value) = inline_value {
                        value.to_owned()
                    } else {
                        let Some(next) = args.get(index + 1) else {
                            return ValidationLogArgs::Error(format!(
                                "argument {name}: expected one argument"
                            ));
                        };
                        if looks_like_option(&next.to_string_lossy()) {
                            return ValidationLogArgs::Error(format!(
                                "argument {name}: expected one argument"
                            ));
                        }
                        index += 1;
                        next.to_string_lossy().into_owned()
                    };
                    match option {
                        ValidationLogOption::Checker => checker = Some(value),
                        ValidationLogOption::Exit => {
                            let parsed = match value.trim().parse::<i32>() {
                                Ok(value) => value,
                                Err(_) => {
                                    return ValidationLogArgs::Error(format!(
                                        "argument {option_label}: invalid int value: '{value}'"
                                    ));
                                }
                            };
                            exit_code = Some(parsed);
                        }
                        ValidationLogOption::Command => command = Some(value),
                        ValidationLogOption::Summary => summary = value,
                        ValidationLogOption::Project => project = Some(value),
                        ValidationLogOption::Help => {
                            return ValidationLogArgs::Error(
                                "invalid validation-log option".to_owned(),
                            );
                        }
                    }
                    index += 1;
                    continue;
                }
                Ok(None) => {}
            }
        }
        unrecognized.push(raw.into_owned());
        index += 1;
    }

    let missing: Vec<&str> = [
        checker.is_none().then_some("--checker"),
        exit_code.is_none().then_some("--exit"),
        command.is_none().then_some("--command"),
    ]
    .into_iter()
    .flatten()
    .collect();
    if !missing.is_empty() {
        return ValidationLogArgs::Error(format!(
            "the following arguments are required: {}",
            missing.join(", ")
        ));
    }
    if !unrecognized.is_empty() {
        return ValidationLogArgs::Error(format!(
            "unrecognized arguments: {}",
            unrecognized.join(" ")
        ));
    }
    ValidationLogArgs::Run {
        checker: checker.unwrap_or_default(),
        exit_code: exit_code.unwrap_or_default(),
        command: command.unwrap_or_default(),
        summary,
        project,
    }
}

pub(crate) fn validation_log_cli(args: &[OsString]) -> CliOutput {
    match parse_validation_log_args(args) {
        ValidationLogArgs::Help => CliOutput {
            stdout: VALIDATION_LOG_HELP.to_owned(),
            stderr: String::new(),
            exit_code: 0,
            ..Default::default()
        },
        ValidationLogArgs::Error(message) => CliOutput::validation_log_usage_error(message),
        ValidationLogArgs::Run {
            checker,
            exit_code,
            command,
            summary,
            project,
        } => CliOutput::from_outcome(
            validation_log::run(&checker, exit_code, &command, &summary, project.as_deref()),
            VALIDATION_LOG_EXIT,
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::{
        VALIDATION_LOG_EXIT, VALIDATION_LOG_HELP, VALIDATION_LOG_USAGE, parse_validation_log_args,
        validation_log_cli,
    };
    use crate::output::CliOutput;
    use std::ffi::OsString;

    fn args(values: &[&str]) -> Vec<OsString> {
        values.iter().map(OsString::from).collect()
    }

    #[test]
    fn unrelated_validation_log_exit_map_is_preserved() {
        assert_eq!(VALIDATION_LOG_EXIT.usage, 2);
    }

    #[test]
    fn validation_log_help_matches_the_python_argparse_snapshot() {
        let output = validation_log_cli(&args(&["--help"]));
        assert_eq!(output.stdout, VALIDATION_LOG_HELP);
        assert!(output.stderr.is_empty());
        assert_eq!(output.exit_code, 0);
    }

    #[test]
    fn validation_log_usage_required_args_precede_unknown_args() {
        assert_eq!(
            validation_log_cli(&args(&["--unknown"])),
            CliOutput {
                stdout: String::new(),
                stderr: format!(
                    "{VALIDATION_LOG_USAGE}\nvalidation_log.py: error: the following arguments are required: --checker, --exit, --command\n"
                ),
                exit_code: 2,
                ..Default::default()
            }
        );
    }

    #[test]
    fn validation_log_rejects_ambiguous_abbreviations_and_bad_exit_values() {
        assert!(matches!(
            parse_validation_log_args(&args(&["--c"])),
            super::ValidationLogArgs::Error(message)
                if message == "ambiguous option: --c could match --checker, --command"
        ));
        assert!(matches!(
            parse_validation_log_args(&args(&[
                "--checker", "check_plan", "--exit", "two", "--command", "fixture"
            ])),
            super::ValidationLogArgs::Error(message)
                if message == "argument --exit: invalid int value: 'two'"
        ));
    }

    #[test]
    fn validation_log_abbreviations_and_repeated_values_match_argparse() {
        assert_eq!(
            parse_validation_log_args(&args(&[
                "--ch",
                "old",
                "--checker",
                "check_plan",
                "--ex",
                "2",
                "--co",
                "fixture",
                "--summary=done",
                "--summary",
                "last",
                "--pr",
                "project",
            ])),
            super::ValidationLogArgs::Run {
                checker: "check_plan".to_owned(),
                exit_code: 2,
                command: "fixture".to_owned(),
                summary: "last".to_owned(),
                project: Some("project".to_owned()),
            }
        );
    }
}
