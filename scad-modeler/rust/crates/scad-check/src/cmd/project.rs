//! Project-level design hygiene: intake, assumptions, rules, lint, parameters, incidents.

use crate::output::CliOutput;
use scad_checks::{
    check_assumptions, check_param_context, check_rules, check_service_envelope, dependencies,
    incidents, intake, margin_provenance, scad_lint,
};
use scad_core::ExitMap;
use std::path::PathBuf;

pub(crate) const CHECK_ASSUMPTIONS_EXIT: ExitMap = check_assumptions::EXIT_MAP;
pub(crate) const CHECK_SERVICE_ENVELOPE_EXIT: ExitMap = check_service_envelope::EXIT_MAP;
pub(crate) const CHECK_SCAD_LINT_EXIT: ExitMap = ExitMap {
    pass: 0,
    fail: 3,
    degraded: None,
    usage: 4,
    extra: &[("no-files", 2)],
};
pub(crate) const CHECK_PARAM_CONTEXT_EXIT: ExitMap = ExitMap {
    pass: 0,
    fail: 3,
    degraded: None,
    usage: 4,
    extra: &[("decode", 1)],
};

#[derive(Debug, clap::Args)]
pub(crate) struct CheckIntake {
    #[arg(long)]
    manifest: Option<PathBuf>,
}

impl CheckIntake {
    pub(crate) fn run(self) -> CliOutput {
        let Self { manifest } = self;
        CliOutput::from_outcome(
            intake::run(manifest.as_deref(), std::path::Path::new(".")),
            intake::EXIT_MAP,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::CheckScadLint;

    #[test]
    fn empty_scad_lint_project_exits_not_checked() {
        let project = std::env::temp_dir().join(format!(
            "scad-check-empty-lint-{}-{}",
            std::process::id(),
            scad_core::unique_suffix()
        ));
        std::fs::create_dir_all(&project).unwrap();
        let output = CheckScadLint {
            project_dir: project.clone(),
            scad: Vec::new(),
        }
        .run();
        assert_eq!(output.exit_code, 2);
        std::fs::remove_dir_all(project).unwrap();
    }
}

#[derive(Debug, clap::Args)]
pub(crate) struct CheckAssumptions {
    #[arg(long)]
    calc: PathBuf,
}

impl CheckAssumptions {
    pub(crate) fn run(self) -> CliOutput {
        let Self { calc } = self;
        CliOutput::from_outcome(check_assumptions::run(&calc), CHECK_ASSUMPTIONS_EXIT)
    }
}

#[derive(Debug, clap::Args)]
pub(crate) struct CheckRules {
    #[arg(long, default_value = ".")]
    project_dir: PathBuf,
    #[arg(long)]
    manifest: Option<PathBuf>,
    /// Run shell gates from a --manifest that is not the skill's own (never set by MCP).
    #[arg(long)]
    allow_shell_gates: bool,
}

impl CheckRules {
    pub(crate) fn run(self) -> CliOutput {
        let Self {
            project_dir,
            manifest,
            allow_shell_gates,
        } = self;
        CliOutput::from_outcome(
            check_rules::run(&project_dir, manifest.as_deref(), allow_shell_gates),
            check_rules::EXIT_MAP,
        )
    }
}

#[derive(Debug, clap::Args)]
pub(crate) struct CheckScadLint {
    #[arg(long, default_value = ".")]
    project_dir: PathBuf,
    #[arg(long = "scad", action = clap::ArgAction::Append)]
    scad: Vec<PathBuf>,
}

impl CheckScadLint {
    pub(crate) fn run(self) -> CliOutput {
        let Self { project_dir, scad } = self;
        CliOutput::from_outcome(scad_lint::run(&project_dir, &scad), CHECK_SCAD_LINT_EXIT)
    }
}

#[derive(Debug, clap::Args)]
pub(crate) struct CheckServiceEnvelope {
    #[arg(long)]
    envelope: PathBuf,
}

impl CheckServiceEnvelope {
    pub(crate) fn run(self) -> CliOutput {
        let Self { envelope } = self;
        CliOutput::from_outcome(
            check_service_envelope::run(&envelope),
            CHECK_SERVICE_ENVELOPE_EXIT,
        )
    }
}

#[derive(Debug, clap::Args)]
pub(crate) struct CheckMarginProvenance {
    #[arg(long)]
    scad: PathBuf,
    #[arg(long, default_value = "parts")]
    parts_dir: PathBuf,
}

impl CheckMarginProvenance {
    pub(crate) fn run(self) -> CliOutput {
        let Self { scad, parts_dir } = self;
        CliOutput::from_outcome(
            margin_provenance::run(&scad, Some(&parts_dir)),
            margin_provenance::EXIT_MAP,
        )
    }
}

#[derive(Debug, clap::Args)]
pub(crate) struct CheckDependencies {
    #[arg(long)]
    scad: PathBuf,
    #[arg(long)]
    all: bool,
    #[arg(long, value_name = "VAR")]
    change: Option<String>,
    #[arg(long, value_name = "DIR")]
    parts_dir: Option<PathBuf>,
    #[arg(long, default_value = "joints.json")]
    joints: PathBuf,
    #[arg(long, default_value = "bores.json")]
    bores: PathBuf,
}

impl CheckDependencies {
    pub(crate) fn run(self) -> CliOutput {
        let Self {
            scad,
            all,
            change,
            parts_dir,
            joints,
            bores,
        } = self;
        if all {
            CliOutput::from_outcome(dependencies::run_all(&scad), dependencies::EXIT_MAP)
        } else if let Some(change) = change {
            CliOutput::from_outcome(
                dependencies::run_change_args(
                    &change,
                    &scad,
                    parts_dir.as_deref(),
                    &joints,
                    &bores,
                ),
                dependencies::EXIT_MAP,
            )
        } else {
            CliOutput {
                stdout: String::new(),
                stderr: "error: provide --all or --change\n".into(),
                exit_code: dependencies::EXIT_MAP.usage,
                ..Default::default()
            }
        }
    }
}

#[derive(Debug, clap::Args)]
pub(crate) struct CheckParamContext {
    #[arg(long, default_value = ".")]
    project_dir: PathBuf,
}

impl CheckParamContext {
    pub(crate) fn run(self) -> CliOutput {
        let Self { project_dir } = self;
        CliOutput::from_outcome(
            check_param_context::run(&project_dir),
            CHECK_PARAM_CONTEXT_EXIT,
        )
    }
}

#[derive(Debug, clap::Args)]
pub(crate) struct Incidents {
    #[command(subcommand)]
    action: IncidentsAction,
}

#[derive(Debug, clap::Subcommand)]
enum IncidentsAction {
    Check {
        positional_file: Option<PathBuf>,
        #[arg(long)]
        file: Option<PathBuf>,
    },
    List {
        #[arg(long)]
        date: Option<String>,
        #[arg(long)]
        file: Option<PathBuf>,
    },
    Search {
        query: String,
        #[arg(long)]
        json: bool,
        #[arg(long)]
        file: Option<PathBuf>,
    },
    Show {
        id: String,
        #[arg(long)]
        file: Option<PathBuf>,
    },
    Add {
        #[arg(long, required = true)]
        title: String,
        #[arg(long = "where", required = true)]
        where_: String,
        #[arg(long, required = true)]
        symptom: String,
        #[arg(long = "root-cause", required = true)]
        root_cause: String,
        #[arg(long, required = true)]
        fix: String,
        #[arg(long = "promoted-to-rule", default_value = "not yet")]
        promoted_to_rule: String,
        #[arg(long, default_value = "")]
        details: String,
        #[arg(long, default_value = "")]
        date: String,
        #[arg(long)]
        file: Option<PathBuf>,
    },
}

impl Incidents {
    pub(crate) fn run(self) -> CliOutput {
        let Self { action } = self;
        let output = match action {
            IncidentsAction::Check {
                positional_file,
                file,
            } => incidents::check(file.as_deref().or(positional_file.as_deref())),
            IncidentsAction::List { date, file } => {
                incidents::list(file.as_deref(), date.as_deref())
            }
            IncidentsAction::Search { query, json, file } => {
                incidents::search(file.as_deref(), &query, json)
            }
            IncidentsAction::Show { id, file } => incidents::show(file.as_deref(), &id),
            IncidentsAction::Add {
                title,
                where_,
                symptom,
                root_cause,
                fix,
                promoted_to_rule,
                details,
                date,
                file,
            } => incidents::add(
                file.as_deref(),
                incidents::NewIncident {
                    title: &title,
                    where_: &where_,
                    symptom: &symptom,
                    root_cause: &root_cause,
                    fix: &fix,
                    promoted_to_rule: Some(&promoted_to_rule),
                    details: Some(&details),
                    date: Some(&date),
                },
            ),
        };
        CliOutput::from_outcome(output, incidents::EXIT_MAP)
    }
}
