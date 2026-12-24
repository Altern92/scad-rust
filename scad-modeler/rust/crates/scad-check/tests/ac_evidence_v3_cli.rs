//! Acceptance CLI regressions for the fixed evidence criteria.
//!
//! These reuse the focused, no-OpenSCAD input builders from the regression suites so the
//! acceptance run exercises the exact audited inputs and their clean controls.

#[path = "fit_missing_param_cli.rs"]
mod missing_fit_parameter;

#[path = "press_fit_cli.rs"]
mod press_fit_insertion;

#[path = "fasteners_record_paths_cli.rs"]
mod fastener_records;
