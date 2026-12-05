//! Human approvals and signatures: acceptance, check-limits, receipt-sign.

use crate::output::CliOutput;
use scad_checks::{acceptance, check_limits, receipt_sign};
use std::path::PathBuf;

#[derive(Debug, clap::Args)]
pub(crate) struct Acceptance {
    #[arg(value_parser = ["approve", "emit", "check", "status"])]
    action: String,
    #[arg(long)]
    quote: Option<String>,
    #[arg(long, default_value = ".")]
    project_dir: PathBuf,
}

impl Acceptance {
    pub(crate) fn run(self) -> CliOutput {
        let Self {
            action,
            quote,
            project_dir,
        } = self;
        CliOutput::from_outcome(
            acceptance::run(&action, &project_dir, quote.as_deref()),
            acceptance::EXIT_MAP,
        )
    }
}

#[derive(Clone, Copy, Debug, clap::ValueEnum)]
enum LimitAction {
    Approve,
    Check,
}

#[derive(Debug, clap::Args)]
pub(crate) struct CheckLimits {
    #[arg(value_enum)]
    action: LimitAction,
    #[arg(long)]
    quote: Option<String>,
    #[arg(long, default_value = ".")]
    project_dir: PathBuf,
    #[arg(long)]
    brief: bool,
}

impl CheckLimits {
    pub(crate) fn run(self) -> CliOutput {
        let Self {
            action,
            quote,
            project_dir,
            brief,
        } = self;
        let outcome = match action {
            LimitAction::Approve => {
                check_limits::approve(&project_dir, quote.as_deref().unwrap_or(""))
            }
            LimitAction::Check => check_limits::check(&project_dir, brief),
        };
        CliOutput::from_outcome(outcome, check_limits::EXIT_MAP)
    }
}

#[derive(Debug, clap::Args)]
pub(crate) struct ReceiptSign {
    action: String,
    receipt: PathBuf,
}

impl ReceiptSign {
    pub(crate) fn run(self) -> CliOutput {
        let Self { action, receipt } = self;
        CliOutput::from_outcome(receipt_sign::run(&action, &receipt), receipt_sign::EXIT_MAP)
    }
}
