//! `scad-check`: the SCAD model validation CLI.
//!
//! # Adding a command
//!
//! 1. Put the clap arguments and the handler in a module under `src/cmd/`: a
//!    `#[derive(Debug, clap::Args)]` struct named after the command (no doc comment on the
//!    struct) with `pub(crate) fn run(self) -> CliOutput`. Use an existing area module
//!    (`geometry`, `assembly`, `analysis`, `project`, ...) or add a new file and one
//!    `pub(crate) mod` line in `src/cmd/mod.rs`.
//! 2. Add one variant to [`Command`] below: the `///` help line plus `Name(area::Name),`.
//! 3. Add one dispatch line to [`run`]: `Command::Name(args) => args.run(),`.
//! 4. Add one row to the table in `src/cmd/list.rs` (order is the `list` output order).
//!
//! `--result-json` writing lives in `src/output.rs` ([`output::CliOutput`]); a command only
//! returns a `CliOutput`, usually `CliOutput::from_outcome(outcome, EXIT_MAP)`.

use clap::{CommandFactory, FromArgMatches, Parser, Subcommand, error::ErrorKind};
mod cmd;
mod mcp;
mod output;
mod stop_gate;
use cmd::{
    analysis, approvals, assembly, audit, compare, conformance, diff, geometry, list, materials,
    meta, model, orient, plan, pmi, project, repair, requirements, scan, step, validate,
    validation_log, variants, view, wear,
};
use output::{CliOutput, emit_with_result};
use std::ffi::OsString;
use std::path::PathBuf;

#[derive(Debug, Parser)]
#[command(name = "scad-check", version, about = "SCAD model validation CLI")]
struct Cli {
    #[command(subcommand)]
    command: Command,
    /// Also write the Validation Records as JSON to this file (schema/result.schema.json).
    /// Hidden so `--help` output stays byte-identical.
    #[arg(long, global = true, hide = true, value_name = "PATH")]
    result_json: Option<PathBuf>,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// Print the CLI version.
    Version,
    /// List engineering model features and stable IDs.
    Model(model::Model),
    /// List sourced material profiles and their stiffness validation status.
    Materials(materials::Materials),
    /// Report validation tools, libraries, and printer calibration status.
    Doctor(meta::Doctor),
    /// Run a small end-to-end validation acceptance check.
    Selftest,
    /// Validate a GenKit requirements JSON file against its schema.
    ValidateSchema(validate::ValidateSchema),
    /// List implemented commands and their exit contracts.
    List(list::List),
    /// Render and validate an entire project or one SCAD part.
    Validate(validate::Validate),
    /// Validate every combination in a declared parameter grid.
    Variants(variants::Variants),
    /// Propose parameter changes that repair failing fits in a temporary project copy.
    Repair(repair::Repair),
    /// Check declared supports, clearances and movement across poses.
    CheckBehavior(assembly::CheckBehavior),
    /// Check fastener paths through positioned meshes.
    CheckFasteners(assembly::CheckFasteners),
    /// Sweep the declared moving bodies through their joint ranges.
    MotionSweep(assembly::MotionSweep),
    /// List subtracted cylindrical bore candidates from exported OpenSCAD CSG.
    BoreCandidates(geometry::BoreCandidates),
    /// Discover measured cylindrical hole and shaft candidates from rendered part meshes.
    DiscoverFeatures(geometry::DiscoverFeatures),
    /// Compare discovered mesh features with project declarations and report unverified findings.
    Audit(audit::Audit),
    /// Check OpenSCAD availability and installed library identities.
    EnvGate(validate::EnvGate),
    /// Validate the Stage 0 design manifest.
    CheckIntake(project::CheckIntake),
    /// Fail if a Critical assumption or risk is unresolved.
    CheckAssumptions(project::CheckAssumptions),
    /// Enforce the project rule manifest and report coverage.
    CheckRules(project::CheckRules),
    /// Lint SCAD sources for risky computed defaults and rounded standards.
    CheckScadLint(project::CheckScadLint),
    /// Verify that every declared service-envelope field is populated.
    CheckJointGraph(assembly::CheckJointGraph),
    CheckServiceEnvelope(project::CheckServiceEnvelope),
    /// Sweep declared tool and hand meshes through maintenance access paths.
    CheckServiceAccess(assembly::CheckServiceAccess),
    /// Measure the XYZ bounding-box extents of STL files.
    StlExtent(geometry::StlExtent),
    /// Sample enclosed cavities and narrow gaps across STL parts.
    VoxelAudit(geometry::VoxelAudit),
    /// Compare two STL files or rendered projects: added/removed volume, holes, mass, inertia and position. Exit 0 means computed (including changes), 2 not computed, 4 usage, 5 below mesh error bound, 1 crash.
    Diff(diff::Diff),
    /// Compare measured Validation Records with an independent reference.
    Compare(compare::Compare),
    /// Decide conformance from combined standard uncertainty.
    Conformance(conformance::Conformance),
    /// Serve validate, measure, check-rules and emit-part to an MCP client over stdio.
    Mcp(meta::Mcp),
    /// Count declared through-holes in a watertight STL.
    CheckTopology(geometry::CheckTopology),
    /// Check connected material bodies and enclosed cavities.
    CheckConnectivity(geometry::CheckConnectivity),
    /// Validate declared dimensional and sectional proportions.
    CheckProportions(geometry::CheckProportions),
    /// Re-render the model to test its declared parameter sensitivity.
    CheckSensitivity(geometry::CheckSensitivity),
    /// Measure declared holes in mesh sections perpendicular to their axes.
    CheckFeatures(geometry::CheckFeatures),
    /// Compare projected mesh outlines with declared reference silhouettes.
    CheckSilhouette(geometry::CheckSilhouette),
    /// Confirm material at attachment points declared for mesh parts.
    CheckAttachment(geometry::CheckAttachment),
    /// Measure overlap between sub-features exported before union.
    ///
    /// A mounted feature once overlapped an unrelated motor cradle by 419 mm^3.
    /// Export each named sub-feature separately to measure their overlap before union hides it.
    CheckSubfeatureOverlap(geometry::CheckSubfeatureOverlap),
    /// Measure heat-set inserts and strength of loaded printed sections.
    CheckStrength(analysis::CheckStrength),
    /// Check cited PV limits and Archard wear depth estimates.
    CheckWear(wear::CheckWear),
    /// Check positioned meshes for interference and minimum clearance.
    CheckCollisions(assembly::CheckCollisions),
    /// Measure declared geometric relations between positioned parts.
    CheckRelations(assembly::CheckRelations),
    /// Check declared round fits and warn on undeclared near contacts.
    CheckFits(assembly::CheckFits),
    /// Search for a straight-line assembly order.
    CheckAssemblySequence(assembly::CheckAssemblySequence),
    /// Check fatigue, bolted joints and weld strength.
    CheckMetalStrength(analysis::CheckMetalStrength),
    /// Check declared metal manufacturing processes and export sheet blanks.
    CheckMetalDfm(analysis::CheckMetalDfm),
    /// Generate and check technical drawings or a bill of materials.
    CheckDrawing(analysis::CheckDrawing),
    /// Generate a portable OpenSCAD part from a GenKit requirements JSON file.
    EmitPart(validate::EmitPart),
    /// Check rigid-body actuator loads and declared vibration modes.
    CheckDynamics(analysis::CheckDynamics),
    /// Solve declared static finite-element load cases.
    CheckFea(analysis::CheckFea),
    /// Validate imported STEP solids against a companion STL.
    CheckStep(step::CheckStep),
    /// Read semantic PMI and check CAx-IF datum reference counts.
    Pmi(pmi::Pmi),
    /// Read STL, PLY, XYZ or E57 scan points and report their measured extent.
    ScanInfo(scan::ScanInfo),
    /// Register a measured point cloud to a nominal STL with point-to-plane ICP.
    ScanRegister(scan::ScanRegister),
    /// Measure signed scan deviations from a nominal STL after optional registration.
    ScanDeviation(scan::ScanDeviation),
    /// Convert a supported STEP solid to a binary STL for mesh-based validation.
    ImportStep(step::ImportStep),
    /// Export a closed STL or a dimensioned solid box as STEP.
    ExportStep(step::ExportStep),
    /// Check rendered STL overhangs, wall thickness, cavities and clearances.
    CheckPrintability(geometry::CheckPrintability),
    /// Search build orientations and rank printability.
    OrientPrint(orient::OrientPrint),
    /// Compare printability with support generated by an optional external slicer.
    SlicerOracle(geometry::SlicerOracle),
    /// Check sliced G-code features against a manufacturing profile.
    CheckGcode(geometry::CheckGcode),
    /// Sign or verify a validation receipt with the machine key.
    ReceiptSign(approvals::ReceiptSign),
    /// Query or update the structured incident database.
    Incidents(project::Incidents),
    /// Compare an STL bounding box with its declared SCAD dimensions.
    CheckDimensions(geometry::CheckDimensions),
    /// Check or approve protected validation limits.
    CheckLimits(approvals::CheckLimits),
    /// Check that assertions account for clearance terms and geometry variables.
    CheckMarginProvenance(project::CheckMarginProvenance),
    /// Approve, emit, check, or report the approval status of the acceptance specification.
    Acceptance(approvals::Acceptance),
    /// Requirement coverage matrix of a project test file from the signed validate --all receipt.
    Coverage(requirements::Coverage),
    /// Run validate --all, then the requirement coverage matrix of a project test file.
    Test(requirements::Test),
    /// Approve, or report the approval status of, a project test file and the validated geometry.
    Approval(requirements::Approval),
    /// Fail-closed release gate: coverage, evidence minimum and human approval for one profile.
    ReleaseGate(requirements::ReleaseGate),
    /// Verify that declared bore paths are open through the matching STL parts.
    CheckBoreReachability(geometry::CheckBoreReachability),
    /// Trace parameter changes to dependent parts and requirements.
    CheckDependencies(project::CheckDependencies),
    /// Check that every declared use of a shared parameter has an assertion.
    CheckParamContext(project::CheckParamContext),
    /// Check the planning document against its architecture and layout.
    CheckPlan(plan::CheckPlan),
    /// Evaluate declared worst-case and RSS tolerance chains.
    CheckStackup(assembly::CheckStackup),
    /// Append a validation event to the shared JSONL history.
    ValidationLog(validation_log::ValidationLog),
    /// Write a self-contained offline 3D diagnostic viewer from Validation Records.
    View(view::View),
    /// Execute installed Claude Code hooks.
    Hook(meta::Hook),
}

fn run(cli: Cli) -> CliOutput {
    match cli.command {
        Command::Version => meta::version(),
        Command::Model(args) => args.run(),
        Command::Materials(args) => args.run(),
        Command::Doctor(args) => args.run(),
        Command::Selftest => meta::selftest(),
        Command::ValidateSchema(args) => args.run(),
        Command::List(args) => args.run(),
        Command::Validate(args) => args.run(),
        Command::Variants(args) => args.run(),
        Command::Repair(args) => args.run(),
        Command::CheckBehavior(args) => args.run(),
        Command::CheckFasteners(args) => args.run(),
        Command::MotionSweep(args) => args.run(),
        Command::BoreCandidates(args) => args.run(),
        Command::DiscoverFeatures(args) => args.run(),
        Command::Audit(args) => args.run(),
        Command::EnvGate(args) => args.run(),
        Command::CheckIntake(args) => args.run(),
        Command::CheckAssumptions(args) => args.run(),
        Command::CheckRules(args) => args.run(),
        Command::CheckScadLint(args) => args.run(),
        Command::CheckJointGraph(args) => args.run(),
        Command::CheckServiceEnvelope(args) => args.run(),
        Command::CheckServiceAccess(args) => args.run(),
        Command::StlExtent(args) => args.run(),
        Command::VoxelAudit(args) => args.run(),
        Command::Diff(args) => args.run(),
        Command::Compare(args) => args.run(),
        Command::Conformance(args) => args.run(),
        Command::Mcp(args) => args.run(),
        Command::CheckTopology(args) => args.run(),
        Command::CheckConnectivity(args) => args.run(),
        Command::CheckProportions(args) => args.run(),
        Command::CheckSensitivity(args) => args.run(),
        Command::CheckFeatures(args) => args.run(),
        Command::CheckSilhouette(args) => args.run(),
        Command::CheckAttachment(args) => args.run(),
        Command::CheckSubfeatureOverlap(args) => args.run(),
        Command::CheckStrength(args) => args.run(),
        Command::CheckWear(args) => args.run(),
        Command::CheckCollisions(args) => args.run(),
        Command::CheckRelations(args) => args.run(),
        Command::CheckFits(args) => args.run(),
        Command::CheckAssemblySequence(args) => args.run(),
        Command::CheckMetalStrength(args) => args.run(),
        Command::CheckMetalDfm(args) => args.run(),
        Command::CheckDrawing(args) => args.run(),
        Command::EmitPart(args) => args.run(),
        Command::CheckDynamics(args) => args.run(),
        Command::CheckFea(args) => args.run(),
        Command::CheckStep(args) => args.run(),
        Command::Pmi(args) => args.run(),
        Command::ScanInfo(args) => args.run(),
        Command::ScanRegister(args) => args.run(),
        Command::ScanDeviation(args) => args.run(),
        Command::ImportStep(args) => args.run(),
        Command::ExportStep(args) => args.run(),
        Command::CheckPrintability(args) => args.run(),
        Command::OrientPrint(args) => args.run(),
        Command::SlicerOracle(args) => args.run(),
        Command::CheckGcode(args) => args.run(),
        Command::ReceiptSign(args) => args.run(),
        Command::Incidents(args) => args.run(),
        Command::CheckDimensions(args) => args.run(),
        Command::CheckLimits(args) => args.run(),
        Command::CheckMarginProvenance(args) => args.run(),
        Command::Acceptance(args) => args.run(),
        Command::Coverage(args) => args.run(),
        Command::Test(args) => args.run(),
        Command::Approval(args) => args.run(),
        Command::ReleaseGate(args) => args.run(),
        Command::CheckBoreReachability(args) => args.run(),
        Command::CheckDependencies(args) => args.run(),
        Command::CheckParamContext(args) => args.run(),
        Command::CheckPlan(args) => args.run(),
        Command::CheckStackup(args) => args.run(),
        Command::ValidationLog(args) => args.run(),
        Command::View(args) => args.run(),
        Command::Hook(args) => args.run(),
    }
}

fn take_result_json(args: &[OsString]) -> (Option<PathBuf>, Vec<OsString>) {
    let mut result_json = None;
    let mut remaining = Vec::with_capacity(args.len());
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        if arg == "--result-json" {
            if let Some(path) = iter.next() {
                result_json = Some(PathBuf::from(path));
            }
        } else if let Some(value) = arg.to_string_lossy().strip_prefix("--result-json=") {
            result_json = Some(PathBuf::from(value));
        } else {
            remaining.push(arg.clone());
        }
    }
    (result_json, remaining)
}

fn command_name(args: &[OsString]) -> &str {
    let mut iter = args.iter().skip(1);
    while let Some(arg) = iter.next() {
        if arg == "--result-json" {
            let _ = iter.next();
        } else if arg.to_string_lossy().starts_with("--result-json=") {
            continue;
        } else if let Some(name) = arg.to_str()
            && !name.starts_with('-')
        {
            return name;
        }
    }
    "help"
}

fn main() {
    use std::io::Write as _;
    // Keep crash as the only exit-1 path; normalize Rust panics at the CLI boundary.
    std::panic::set_hook(Box::new(|info| {
        let location = info
            .location()
            .map_or_else(|| "unknown".to_owned(), ToString::to_string);
        let message = info.payload_as_str().unwrap_or("panic").replace('\n', " ");
        let _ = writeln!(std::io::stderr(), "CRASH: {location}: {message}");
        std::process::exit(1);
    }));
    trigger_test_panic();
    let args: Vec<OsString> = std::env::args_os().collect();
    #[cfg(feature = "occt")]
    if args.get(1).and_then(|arg| arg.to_str()) == Some("__occt-tessellate") {
        let result = match (args.get(2), args.get(3)) {
            (Some(input), Some(output)) => scad_checks::step::occt_tessellate_child(
                &PathBuf::from(input),
                &PathBuf::from(output),
            ),
            _ => Err("internal OCCT tessellator expects input and output paths".to_owned()),
        };
        if let Err(error) = result {
            eprintln!("{error}");
            std::process::exit(3);
        }
        std::process::exit(0);
    }
    #[cfg(feature = "occt")]
    if args.get(1).and_then(|arg| arg.to_str()) == Some("__occt-write-step") {
        let result = match (args.get(2), args.get(3)) {
            (Some(input), Some(output)) => scad_checks::step::occt_write_step_child(
                &PathBuf::from(input),
                &PathBuf::from(output),
            ),
            _ => Err("internal OCCT STEP writer expects input and output paths".to_owned()),
        };
        if let Err(error) = result {
            eprintln!("{error}");
            std::process::exit(if error.starts_with("INCONCLUSIVE:") {
                5
            } else {
                4
            });
        }
        std::process::exit(0);
    }
    let exit_code = if args.get(1).and_then(|arg| arg.to_str()) == Some("check-plan") {
        let (result_json, command_args) = take_result_json(&args[2..]);
        emit_with_result(
            plan::check_plan_cli(&command_args),
            result_json,
            "check-plan",
        )
    } else if args.get(1).and_then(|arg| arg.to_str()) == Some("validation-log") {
        let (result_json, command_args) = take_result_json(&args[2..]);
        emit_with_result(
            validation_log::validation_log_cli(&command_args),
            result_json,
            "validation-log",
        )
    } else if args.get(1).and_then(|arg| arg.to_str()) == Some("stl-extent") {
        // The oracle took every argument as a file; only `--result-json P` is lifted out.
        let (result_json, files) = geometry::stl_extent_args(&args[2..]);
        emit_with_result(
            run(Cli {
                command: Command::StlExtent(geometry::StlExtent { files }),
                result_json: None,
            }),
            result_json,
            "stl-extent",
        )
    } else {
        let parsed = Cli::command()
            .try_get_matches_from(args.clone())
            .and_then(|mut matches| {
                let name = matches.subcommand_name().unwrap_or_default().to_owned();
                Cli::from_arg_matches_mut(&mut matches)
                    .map(|cli| (name, cli))
                    .map_err(|error| error.format(&mut Cli::command()))
            });
        match parsed {
            Ok((name, cli)) => {
                let result_json = cli.result_json.clone();
                emit_with_result(run(cli), result_json, &name)
            }
            Err(error) => {
                let code = if matches!(
                    error.kind(),
                    ErrorKind::DisplayHelp | ErrorKind::DisplayVersion
                ) {
                    0
                } else {
                    4
                };
                let (result_json, _) = take_result_json(&args);
                if result_json.is_some() {
                    let is_help = matches!(
                        error.kind(),
                        ErrorKind::DisplayHelp | ErrorKind::DisplayVersion
                    );
                    let message = error.to_string();
                    let output = CliOutput {
                        stdout: if is_help {
                            message.clone()
                        } else {
                            String::new()
                        },
                        stderr: if is_help { String::new() } else { message },
                        exit_code: code,
                        ..Default::default()
                    };
                    emit_with_result(output, result_json, command_name(&args))
                } else {
                    let _ = error.print();
                    output::log_exit(command_name(&args), None, code);
                    code
                }
            }
        }
    };
    std::process::exit(exit_code);
}

#[allow(clippy::panic)] // This hidden trigger verifies the CLI crash exit contract.
fn trigger_test_panic() {
    if std::env::var_os("SCAD_TEST_PANIC").is_some_and(|value| value == "1") {
        panic!("SCAD_TEST_PANIC=1");
    }
}
