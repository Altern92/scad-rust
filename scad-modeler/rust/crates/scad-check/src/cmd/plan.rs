//! `check-plan`: a byte-compatible port of check_plan.py's argparse front end.

use super::argparse::{looks_like_option, option_name};
use crate::output::CliOutput;
use scad_checks::check_plan;
use scad_core::ExitMap;
use std::ffi::OsString;
use std::path::PathBuf;

pub(crate) const CHECK_PLAN_EXIT: ExitMap = check_plan::EXIT_MAP;
const CHECK_PLAN_USAGE: &str = "usage: check_plan.py [-h] --plan PLAN [--layout LAYOUT]";
const CHECK_PLAN_HELP: &str = include_str!("../../help/check_plan.txt");

// `main` sends argv[1] == "check-plan" to `check_plan_cli`; clap parses it only after a global flag.
#[derive(Debug, clap::Args)]
pub(crate) struct CheckPlan {
    #[arg(long)]
    plan: PathBuf,
    #[arg(long)]
    layout: Option<PathBuf>,
}

impl CheckPlan {
    pub(crate) fn run(self) -> CliOutput {
        let Self { plan, layout } = self;
        CliOutput::from_outcome(check_plan::run(&plan, layout.as_deref()), CHECK_PLAN_EXIT)
    }
}

impl CliOutput {
    pub(crate) fn usage_error(message: String) -> Self {
        Self {
            stdout: String::new(),
            stderr: format!("{CHECK_PLAN_USAGE}\ncheck_plan.py: error: {message}\n"),
            // argparse reports malformed/missing command-line arguments as 2.
            exit_code: 2,
            ..Default::default()
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum CheckPlanOption {
    Help,
    Plan,
    Layout,
}

#[derive(Debug, Eq, PartialEq)]
enum CheckPlanArgs {
    Help,
    Run {
        plan: PathBuf,
        layout: Option<PathBuf>,
    },
    Error(String),
}

fn resolve_option(name: &str) -> Result<Option<CheckPlanOption>, String> {
    if name == "-h" {
        return Ok(Some(CheckPlanOption::Help));
    }
    if !name.starts_with("--") {
        return Ok(None);
    }
    let known = [
        ("--help", CheckPlanOption::Help),
        ("--plan", CheckPlanOption::Plan),
        ("--layout", CheckPlanOption::Layout),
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
        _ => {
            let choices = matches
                .iter()
                .map(|(long, _)| *long)
                .collect::<Vec<_>>()
                .join(", ");
            Err(format!("ambiguous option: {name} could match {choices}"))
        }
    }
}

fn value_option_name(option: CheckPlanOption) -> Option<&'static str> {
    match option {
        CheckPlanOption::Plan => Some("--plan"),
        CheckPlanOption::Layout => Some("--layout"),
        CheckPlanOption::Help => None,
    }
}

fn parse_check_plan_args(args: &[OsString]) -> CheckPlanArgs {
    let mut plan = None;
    let mut layout = None;
    let mut unrecognized = Vec::new();
    let mut options_ended = false;
    let mut i = 0;

    while i < args.len() {
        let raw = args[i].to_string_lossy();
        if !options_ended && raw == "--" {
            unrecognized.push(raw.into_owned());
            options_ended = true;
            i += 1;
            continue;
        }
        if !options_ended {
            let (name, inline_value) = option_name(&raw);
            match resolve_option(name) {
                Err(error) => return CheckPlanArgs::Error(error),
                Ok(Some(CheckPlanOption::Help)) => {
                    if let Some(value) = inline_value {
                        return CheckPlanArgs::Error(format!(
                            "argument -h/--help: ignored explicit argument '{value}'"
                        ));
                    }
                    return CheckPlanArgs::Help;
                }
                Ok(Some(option @ (CheckPlanOption::Plan | CheckPlanOption::Layout))) => {
                    let Some(option_label) = value_option_name(option) else {
                        return CheckPlanArgs::Error("invalid check-plan option".to_owned());
                    };
                    let value = if let Some(value) = inline_value {
                        OsString::from(value)
                    } else {
                        let Some(next) = args.get(i + 1) else {
                            return CheckPlanArgs::Error(format!(
                                "argument {option_label}: expected one argument"
                            ));
                        };
                        if looks_like_option(&next.to_string_lossy()) {
                            return CheckPlanArgs::Error(format!(
                                "argument {option_label}: expected one argument"
                            ));
                        }
                        i += 1;
                        next.clone()
                    };
                    match option {
                        CheckPlanOption::Plan => plan = Some(PathBuf::from(value)),
                        CheckPlanOption::Layout => layout = Some(PathBuf::from(value)),
                        CheckPlanOption::Help => {
                            return CheckPlanArgs::Error("invalid check-plan option".to_owned());
                        }
                    }
                    i += 1;
                    continue;
                }
                Ok(None) => {}
            }
        }
        unrecognized.push(raw.into_owned());
        i += 1;
    }

    if plan.is_none() {
        return CheckPlanArgs::Error("the following arguments are required: --plan".to_owned());
    }
    if !unrecognized.is_empty() {
        return CheckPlanArgs::Error(format!(
            "unrecognized arguments: {}",
            unrecognized.join(" ")
        ));
    }
    let Some(plan) = plan else {
        return CheckPlanArgs::Error("the following arguments are required: --plan".to_owned());
    };
    CheckPlanArgs::Run { plan, layout }
}

pub(crate) fn check_plan_cli(args: &[OsString]) -> CliOutput {
    match parse_check_plan_args(args) {
        CheckPlanArgs::Help => CliOutput {
            stdout: CHECK_PLAN_HELP.to_owned(),
            stderr: String::new(),
            exit_code: 0,
            ..Default::default()
        },
        CheckPlanArgs::Error(message) => CliOutput::usage_error(message),
        CheckPlanArgs::Run { plan, layout } => {
            CliOutput::from_outcome(check_plan::run(&plan, layout.as_deref()), CHECK_PLAN_EXIT)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{
        CHECK_PLAN_HELP, CHECK_PLAN_USAGE, CheckPlanArgs, check_plan_cli, parse_check_plan_args,
    };
    use crate::output::CliOutput;
    use std::ffi::OsString;
    use std::path::PathBuf;

    fn args(values: &[&str]) -> Vec<OsString> {
        values.iter().map(OsString::from).collect()
    }

    #[test]
    fn help_matches_the_python_argparse_snapshot() {
        let output = check_plan_cli(&args(&["--help"]));
        assert_eq!(output.stdout, CHECK_PLAN_HELP);
        assert!(output.stderr.is_empty());
        assert_eq!(output.exit_code, 0);
    }

    #[test]
    fn long_option_abbreviations_resolve_and_repeated_values_use_last() {
        assert_eq!(
            parse_check_plan_args(&args(&[
                "--pl",
                "first.md",
                "--plan",
                "last.md",
                "--la",
                "first.scad",
                "--layout=last.scad",
            ])),
            CheckPlanArgs::Run {
                plan: PathBuf::from("last.md"),
                layout: Some(PathBuf::from("last.scad")),
            }
        );
    }

    #[test]
    fn plan_usage_missing_required_option_takes_precedence_over_unknown_arguments() {
        assert_eq!(
            check_plan_cli(&args(&["--wat"])),
            CliOutput {
                stdout: String::new(),
                stderr: format!(
                    "{CHECK_PLAN_USAGE}\ncheck_plan.py: error: the following arguments are required: --plan\n"
                ),
                exit_code: 2,
                ..Default::default()
            }
        );
    }

    #[test]
    fn help_option_abbreviations_and_explicit_values_match_argparse() {
        for token in ["-h", "--h", "--he"] {
            let output = check_plan_cli(&args(&[token]));
            assert_eq!(output.stdout, CHECK_PLAN_HELP);
            assert_eq!(output.exit_code, 0);
        }
        assert_eq!(
            check_plan_cli(&args(&["--he=foo"])).stderr,
            format!(
                "{CHECK_PLAN_USAGE}\ncheck_plan.py: error: argument -h/--help: ignored explicit argument 'foo'\n"
            )
        );
    }

    #[test]
    fn negative_numeric_plan_paths_are_argument_values() {
        assert_eq!(
            parse_check_plan_args(&args(&["--plan", "-1.5"])),
            CheckPlanArgs::Run {
                plan: PathBuf::from("-1.5"),
                layout: None,
            }
        );
        assert!(matches!(
            parse_check_plan_args(&args(&["--plan", "-nan"])),
            CheckPlanArgs::Error(message) if message == "argument --plan: expected one argument"
        ));
    }

    #[test]
    fn missing_option_value_matches_argparse_diagnostic() {
        assert_eq!(
            check_plan_cli(&args(&["--plan", "--layout"])).stderr,
            format!(
                "{CHECK_PLAN_USAGE}\ncheck_plan.py: error: argument --plan: expected one argument\n"
            )
        );
    }

    #[test]
    fn unknown_argument_matches_argparse_diagnostic() {
        assert_eq!(
            check_plan_cli(&args(&["--plan", "x", "--wat", "tail"])).stderr,
            format!(
                "{CHECK_PLAN_USAGE}\ncheck_plan.py: error: unrecognized arguments: --wat tail\n"
            )
        );
        assert_eq!(
            check_plan_cli(&args(&["--plan", "x", "--", "tail"])).stderr,
            format!("{CHECK_PLAN_USAGE}\ncheck_plan.py: error: unrecognized arguments: -- tail\n")
        );
    }
    #[test]
    fn invalid_utf8_plan_is_a_stderr_error_with_python_exit_code() {
        let path =
            std::env::temp_dir().join(format!("scad-check-bad-plan-{}.md", std::process::id()));
        assert!(std::fs::write(&path, [0xff]).is_ok());
        let output = check_plan_cli(&args(&["--plan", path.to_str().unwrap_or_default()]));
        assert!(output.stdout.is_empty());
        assert!(
            output
                .stderr
                .starts_with("check_plan.py: error: could not read plan file:")
        );
        assert_eq!(output.exit_code, 1);
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn missing_plan_is_not_checked() {
        let path = std::env::temp_dir().join(format!(
            "scad-check-missing-plan-{}-{}.md",
            std::process::id(),
            scad_core::unique_suffix()
        ));
        let output = check_plan_cli(&args(&["--plan", path.to_str().unwrap_or_default()]));
        assert_eq!(output.exit_code, 2);
    }

    #[test]
    fn invalid_utf8_layout_is_a_stderr_error_with_python_exit_code() {
        let dir = std::env::temp_dir();
        let plan = dir.join(format!("scad-check-plan-{}.md", std::process::id()));
        let layout = dir.join(format!("scad-check-bad-layout-{}.scad", std::process::id()));
        let plan_text = "## Architecture Options\n| A | B |\n|---|---|\n| one | x |\n| two | y |\n\n## Decision\n| ID | Type | Criticality | Statement | Status | Evidence |\n|---|---|---|---|---|---|\n| D1 | Decision | high | choose | Confirmed | reviewed |\n";
        assert!(std::fs::write(&plan, plan_text).is_ok());
        assert!(std::fs::write(&layout, [0xff]).is_ok());
        let plan_arg = plan.to_str().unwrap_or_default();
        let layout_arg = layout.to_str().unwrap_or_default();
        let output = check_plan_cli(&args(&["--plan", plan_arg, "--layout", layout_arg]));
        assert!(output.stdout.is_empty());
        assert!(
            output
                .stderr
                .starts_with("check_plan.py: error: could not read layout file:")
        );
        assert_eq!(output.exit_code, 1);
        let _ = std::fs::remove_file(plan);
        let _ = std::fs::remove_file(layout);
    }
}
