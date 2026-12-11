//! One module per command area; each command is a clap `Args` struct with `run(self)`.
//! See the crate docs in `main.rs` for the steps to add a command.

pub(crate) mod analysis;
pub(crate) mod approvals;
mod argparse;
pub(crate) mod assembly;
pub(crate) mod audit;
pub(crate) mod compare;
pub(crate) mod conformance;
pub(crate) mod diff;
pub(crate) mod geometry;
pub(crate) mod list;
pub(crate) mod materials;
pub(crate) mod meta;
pub(crate) mod model;
pub(crate) mod orient;
pub(crate) mod plan;
pub(crate) mod pmi;
pub(crate) mod project;
pub(crate) mod repair;
pub(crate) mod requirements;
pub(crate) mod scan;
pub(crate) mod step;
pub(crate) mod validate;
pub(crate) mod validation_log;
pub(crate) mod variants;
pub(crate) mod view;
pub(crate) mod wear;

/// Numeric flags: syntax (finite) for all, range where the flag has no check further in. A clap
/// error exits 4 for every command.
pub(crate) fn finite_arg(text: &str) -> Result<f64, String> {
    scad_core::num::parse_finite(text)
}
pub(crate) fn nonneg_arg(text: &str) -> Result<f64, String> {
    finite_arg(text).and_then(|x| scad_core::num::nonneg(x, "value"))
}
pub(crate) fn positive_arg(text: &str) -> Result<f64, String> {
    finite_arg(text).and_then(|x| scad_core::num::positive(x, "value"))
}

#[cfg(test)]
mod tests {
    use super::plan::CHECK_PLAN_EXIT;
    use super::project::{CHECK_ASSUMPTIONS_EXIT, CHECK_SERVICE_ENVELOPE_EXIT};
    use crate::output::CliOutput;
    use scad_checks::{check_connectivity, dependencies, dimensions};
    use scad_core::{Outcome, Verdict};

    #[test]
    fn migrated_direct_checker_failures_use_exit_three() {
        for map in [
            CHECK_ASSUMPTIONS_EXIT,
            CHECK_PLAN_EXIT,
            CHECK_SERVICE_ENVELOPE_EXIT,
            check_connectivity::EXIT_MAP,
            dimensions::EXIT_MAP,
        ] {
            let output = CliOutput::from_outcome(Outcome::new(Verdict::Fail, Vec::new()), map);
            assert_eq!(output.exit_code, 3);
        }
    }

    #[test]
    fn dependency_unknown_variable_uses_usage_four() {
        assert_eq!(
            dependencies::EXIT_MAP.code_for(&Verdict::Inconclusive("missing-variable".into())),
            4
        );
    }
}
