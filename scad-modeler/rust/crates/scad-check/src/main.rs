use clap::{CommandFactory, FromArgMatches, Parser, Subcommand, error::ErrorKind};
use scad_checks::assembly_sequence;
use scad_checks::attachment;
use scad_checks::bore_reachability;
use scad_checks::check_connectivity;
use scad_checks::check_features;
use scad_checks::check_fits;
use scad_checks::check_proportions;
use scad_checks::check_relations;
use scad_checks::check_sensitivity;
use scad_checks::check_silhouette;
use scad_checks::check_topology;
use scad_checks::collisions;
use scad_checks::metal_dfm;
use scad_checks::metal_strength;
use scad_checks::printability;
use scad_checks::receipt_sign;
use scad_checks::requirements;
use scad_checks::strength;
use scad_checks::subfeature_overlap;
use scad_checks::{
    acceptance, bore_candidates, check_assumptions, check_joint_graph, check_limits,
    check_param_context, check_plan, check_rules, check_service_envelope, check_stackup,
    dependencies, dimensions, env_gate, incidents, intake, margin_provenance, scad_lint,
    stl_extent, validation_log,
};
use scad_checks::{behavior, fasteners, motion_sweep, validate};
use scad_checks::{drawing, dynamics, fea, genkit, slicer_oracle, step};
use scad_core::{ExitMap, Outcome, Verdict};
mod mcp;
mod stop_gate;
use std::ffi::OsString;
use std::path::PathBuf;

const CHECK_JOINT_GRAPH_EXIT: ExitMap = check_joint_graph::EXIT_MAP;
const CHECK_ASSUMPTIONS_EXIT: ExitMap = check_assumptions::EXIT_MAP;
const CHECK_SERVICE_ENVELOPE_EXIT: ExitMap = check_service_envelope::EXIT_MAP;
const CHECK_SCAD_LINT_EXIT: ExitMap = ExitMap {
    pass: 0,
    fail: 3,
    degraded: None,
    usage: 4,
    extra: &[],
};
const CHECK_PARAM_CONTEXT_EXIT: ExitMap = ExitMap {
    pass: 0,
    fail: 3,
    degraded: None,
    usage: 4,
    extra: &[("decode", 1)],
};
const CHECK_PLAN_EXIT: ExitMap = check_plan::EXIT_MAP;
const VALIDATION_LOG_EXIT: ExitMap = ExitMap {
    pass: 0,
    fail: 0,
    degraded: None,
    usage: 2,
    extra: &[],
};
const CHECK_PLAN_USAGE: &str = "usage: check_plan.py [-h] --plan PLAN [--layout LAYOUT]";
const CHECK_PLAN_HELP: &str = include_str!("../help/check_plan.txt");

const VALIDATION_LOG_HELP: &str = include_str!("../help/validation_log.txt");
const VALIDATION_LOG_USAGE: &str = "usage: validation_log.py [-h] --checker CHECKER --exit EXIT_CODE --command\n                         COMMAND [--summary SUMMARY] [--project PROJECT]";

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

const RESULT_SCHEMA_VERSION: &str = "0.2";

#[derive(Debug, Subcommand)]
enum Command {
    /// Print the CLI version.
    Version,
    /// Report validation tools, libraries, and printer calibration status.
    Doctor {
        #[arg(long)]
        json: bool,
    },
    /// Run a small end-to-end validation acceptance check.
    Selftest,
    /// Validate a GenKit requirements JSON file against its schema.
    ValidateSchema { requirements: PathBuf },
    /// List implemented commands and their exit contracts.
    List {
        /// Include all exit-map fields.
        #[arg(long)]
        exit_map: bool,
    },
    /// Render and validate an entire project or one SCAD part.
    Validate {
        #[arg(long, default_value = ".")]
        project_dir: PathBuf,
        #[arg(long, conflicts_with = "part")]
        all: bool,
        part: Option<PathBuf>,
    },
    /// Check declared supports, clearances and movement across poses.
    CheckBehavior {
        #[arg(long, default_value = ".")]
        project_dir: PathBuf,
        #[arg(long, default_value = "behavior.json")]
        behavior: PathBuf,
        #[arg(short = 'D', value_name = "NAME=VALUE", value_parser = behavior_define)]
        defines: Vec<(String, String)>,
    },
    /// Check fastener paths through positioned meshes.
    CheckFasteners {
        #[arg(long, default_value = ".")]
        project_dir: PathBuf,
        #[arg(long, default_value = "fasteners.json")]
        fasteners: PathBuf,
        stls: Vec<PathBuf>,
    },
    /// Sweep the declared moving bodies through their joint ranges.
    MotionSweep {
        #[arg(long)]
        joints: PathBuf,
        #[arg(long, value_parser = finite_arg)]
        step_deg: Option<f64>,
        #[arg(long = "json")]
        json_output: Option<PathBuf>,
        stls: Vec<PathBuf>,
    },
    /// List subtracted cylindrical bore candidates from exported OpenSCAD CSG.
    BoreCandidates {
        #[arg(long, required = true)]
        scad: Vec<PathBuf>,
        #[arg(long)]
        part: Option<String>,
    },
    /// Check OpenSCAD availability and installed library identities.
    EnvGate {
        #[arg(long, default_value = ".")]
        project_dir: PathBuf,
        #[arg(long)]
        openscad: Option<OsString>,
        #[arg(long, conflicts_with = "libs_json")]
        write_lock: bool,
        #[arg(long)]
        libs_json: bool,
    },
    /// Validate the Stage 0 design manifest.
    CheckIntake {
        #[arg(long)]
        manifest: Option<PathBuf>,
    },
    /// Fail if a Critical assumption or risk is unresolved.
    CheckAssumptions {
        #[arg(long)]
        calc: PathBuf,
    },
    /// Enforce the project rule manifest and report coverage.
    CheckRules {
        #[arg(long, default_value = ".")]
        project_dir: PathBuf,
        #[arg(long)]
        manifest: Option<PathBuf>,
    },
    /// Lint SCAD sources for risky computed defaults and rounded standards.
    CheckScadLint {
        #[arg(long, default_value = ".")]
        project_dir: PathBuf,
        #[arg(long = "scad", action = clap::ArgAction::Append)]
        scad: Vec<PathBuf>,
    },
    /// Verify that every declared service-envelope field is populated.
    CheckJointGraph {
        #[arg(long, default_value = ".")]
        project_dir: PathBuf,
        #[arg(long)]
        geometry: Option<PathBuf>,
    },
    CheckServiceEnvelope {
        #[arg(long)]
        envelope: PathBuf,
    },
    /// Measure the XYZ bounding-box extents of STL files.
    StlExtent { files: Vec<PathBuf> },
    /// Serve validate, measure, check-rules and emit-part to an MCP client over stdio.
    Mcp {
        /// Project root every tool path must stay inside (default: current directory).
        #[arg(long)]
        root: Option<PathBuf>,
    },
    /// Count declared through-holes in a watertight STL.
    CheckTopology {
        #[arg(long)]
        stl: PathBuf,
        #[arg(long)]
        scad: PathBuf,
    },
    /// Check connected material bodies and enclosed cavities.
    CheckConnectivity {
        #[arg(long)]
        stl: PathBuf,
        #[arg(long)]
        scad: PathBuf,
    },
    /// Validate declared dimensional and sectional proportions.
    CheckProportions {
        #[arg(long)]
        scad: PathBuf,
        #[arg(long)]
        stl: PathBuf,
    },
    /// Re-render the model to test its declared parameter sensitivity.
    CheckSensitivity {
        #[arg(long)]
        scad: PathBuf,
        #[arg(long)]
        stl: PathBuf,
    },
    /// Measure declared holes in mesh sections perpendicular to their axes.
    CheckFeatures {
        #[arg(long)]
        stl: PathBuf,
        #[arg(long)]
        scad: PathBuf,
        #[arg(long, default_value_t = 0.05, allow_negative_numbers = true, value_parser = nonneg_arg)]
        tol: f64,
    },
    /// Compare projected mesh outlines with declared reference silhouettes.
    CheckSilhouette {
        #[arg(long)]
        scad: PathBuf,
        #[arg(long)]
        stl: PathBuf,
    },
    /// Confirm material at attachment points declared for mesh parts.
    CheckAttachment {
        #[arg(long)]
        attachments: PathBuf,
        stls: Vec<PathBuf>,
    },
    /// Measure overlap between sub-features exported before union.
    ///
    /// A mounted feature once overlapped an unrelated motor cradle by 419 mm^3.
    /// Export each named sub-feature separately to measure their overlap before union hides it.
    CheckSubfeatureOverlap {
        stls: Vec<PathBuf>,
        #[arg(
            long,
            default_value_t = 0.5,
            allow_negative_numbers = true,
            value_parser = nonneg_arg,
            help = "Fail above this overlap volume (default 0.5 mm^3)"
        )]
        max_overlap_mm3: f64,
        #[arg(long)]
        exempt: Option<PathBuf>,
    },
    /// Measure heat-set inserts and strength of loaded printed sections.
    CheckStrength {
        #[arg(long, default_value = ".")]
        project_dir: PathBuf,
        #[arg(long, default_value = "fasteners.json")]
        fasteners: PathBuf,
        #[arg(long, default_value = "loads.json")]
        loads: PathBuf,
        stls: Vec<PathBuf>,
    },
    /// Check positioned meshes for interference and minimum clearance.
    CheckCollisions {
        #[arg(long, default_value_t = 0.0, value_parser = finite_arg)]
        min_clearance: f64,
        #[arg(long)]
        expected_contacts: Option<PathBuf>,
        #[arg(long)]
        strict: bool,
        #[arg(long, default_value_t = 0.05, value_parser = finite_arg)]
        touch_tolerance: f64,
        #[arg(long, default_value_t = 0.2, value_parser = finite_arg)]
        near_miss_tolerance: f64,
        stls: Vec<PathBuf>,
    },
    /// Measure declared geometric relations between positioned parts.
    CheckRelations {
        #[arg(long, default_value = ".")]
        project_dir: PathBuf,
        #[arg(long, default_value = "relations.json")]
        relations: PathBuf,
    },
    /// Check declared round fits and warn on undeclared near contacts.
    CheckFits {
        #[arg(long, default_value = ".")]
        project_dir: PathBuf,
        #[arg(long)]
        positioned: Option<PathBuf>,
        #[arg(long)]
        joints: Option<PathBuf>,
        #[arg(long, default_value_t = 0.05, value_parser = finite_arg)]
        tol: f64,
        #[arg(long = "meas-tol", default_value_t = 0.01, value_parser = finite_arg)]
        meas_tol: f64,
        #[arg(long, default_value_t = 0.3, value_parser = finite_arg)]
        near: f64,
        #[arg(long = "min-area", default_value_t = 1.0, value_parser = finite_arg)]
        min_area: f64,
        #[arg(long)]
        strict: bool,
    },
    /// Search for a straight-line assembly order.
    CheckAssemblySequence {
        #[arg(long, default_value = ".")]
        project_dir: PathBuf,
        #[arg(long)]
        positioned: Option<PathBuf>,
        #[arg(long)]
        exceptions: Option<PathBuf>,
        #[arg(long, default_value_t = 0.05, allow_negative_numbers = true, value_parser = nonneg_arg)]
        clearance: f64,
        #[arg(long, default_value_t = 60.0, allow_negative_numbers = true, value_parser = positive_arg)]
        time_budget: f64,
    },
    /// Check fatigue, bolted joints and weld strength.
    CheckMetalStrength {
        #[arg(long, default_value = ".")]
        project_dir: PathBuf,
        #[arg(long, default_value = "metal_loads.json")]
        loads: PathBuf,
    },
    /// Check declared metal manufacturing processes and export sheet blanks.
    CheckMetalDfm {
        #[arg(long, default_value = ".")]
        project_dir: PathBuf,
        #[arg(long, default_value = "dfm.json")]
        dfm: PathBuf,
        #[arg(long, default_value = "build")]
        build_dir: PathBuf,
    },
    /// Generate and check technical drawings or a bill of materials.
    CheckDrawing {
        #[arg(long, default_value = ".")]
        project_dir: PathBuf,
        #[arg(long, default_value = "drawing.json")]
        drawing: PathBuf,
        #[arg(long, default_value = "build")]
        build_dir: PathBuf,
        #[arg(long, conflicts_with_all = ["all", "bom"])]
        part: Option<String>,
        #[arg(long, conflicts_with = "bom")]
        all: bool,
        #[arg(long)]
        bom: bool,
        #[arg(long)]
        third_angle: bool,
        #[arg(long)]
        check_only: bool,
        #[arg(long, default_value_t = 0.05, value_parser = finite_arg)]
        tol: f64,
    },
    /// Generate a portable OpenSCAD part from a GenKit requirements JSON file.
    EmitPart {
        requirements: PathBuf,
        #[arg(short, long, required_unless_present = "check")]
        output: Option<PathBuf>,
        #[arg(long)]
        check: bool,
        #[arg(long)]
        kit_root: Option<PathBuf>,
    },
    /// Check rigid-body actuator loads and declared vibration modes.
    CheckDynamics {
        #[arg(long, default_value = ".")]
        project_dir: PathBuf,
        #[arg(long, default_value = "build")]
        build_dir: PathBuf,
        #[arg(long, default_value = "dynamics.json")]
        dynamics: PathBuf,
    },
    /// Solve declared static finite-element load cases.
    CheckFea {
        #[arg(long, default_value = ".")]
        project_dir: PathBuf,
        #[arg(long, default_value = "build")]
        build_dir: PathBuf,
        #[arg(long, default_value = "fea.json")]
        fea: PathBuf,
    },
    /// Validate imported STEP solids against a companion STL.
    CheckStep {
        #[arg(long)]
        step: PathBuf,
        #[arg(long)]
        stl: PathBuf,
    },
    /// Convert a supported STEP solid to a binary STL for mesh-based validation.
    ImportStep {
        #[arg(long)]
        step: PathBuf,
        #[arg(long)]
        output: PathBuf,
    },
    /// Export a closed STL or a dimensioned solid box as STEP.
    ExportStep {
        #[arg(long)]
        output: PathBuf,
        #[arg(long, conflicts_with = "box_mm", required_unless_present = "box_mm")]
        stl: Option<PathBuf>,
        #[arg(
            long,
            value_delimiter = ',',
            num_args = 3,
            allow_negative_numbers = true,
            value_parser = positive_arg
        )]
        box_mm: Vec<f64>,
    },
    /// Check rendered STL overhangs, wall thickness, cavities and clearances.
    CheckPrintability {
        #[arg(long, required = true)]
        stl: PathBuf,
        #[arg(long, default_value = "0,0,1")]
        build_axis: String,
        #[arg(long, num_args = 3, value_names = ["X", "Y", "Z"], allow_negative_numbers = true, value_parser = finite_arg)]
        bed: Vec<f64>,
        #[arg(long, value_parser = finite_arg)]
        layer: Option<f64>,
        #[arg(long, default_value_t = 45.0, value_parser = finite_arg)]
        overhang_deg: f64,
        #[arg(long, default_value_t = 0.4, value_parser = finite_arg)]
        nozzle_d: f64,
        #[arg(long, value_parser = finite_arg)]
        min_wall: Option<f64>,
        #[arg(long, default_value_t = 1500)]
        wall_samples: usize,
        #[arg(long, default_value_t = 0.05, value_parser = finite_arg)]
        baseplate_eps: f64,
        #[arg(long, default_value = "fdm", value_parser = ["fdm", "sla", "sls"])]
        process: String,
        #[arg(long, value_parser = finite_arg)]
        inplace_gap: Option<f64>,
        #[arg(long, value_parser = finite_arg)]
        max_thick: Option<f64>,
    },
    /// Compare printability with support generated by an optional external slicer.
    SlicerOracle {
        #[arg(required = true)]
        stls: Vec<PathBuf>,
        #[arg(long, default_value = "Bambu Lab X1 Carbon 0.4 nozzle")]
        machine: String,
        #[arg(long, default_value = "0.20mm Standard @BBL X1C")]
        process: String,
        #[arg(long, default_value = "Bambu PLA Basic @BBL X1C")]
        filament: String,
    },
    /// Sign or verify a validation receipt with the machine key.
    ReceiptSign { action: String, receipt: PathBuf },
    /// Query or update the structured incident database.
    Incidents {
        #[command(subcommand)]
        action: IncidentsAction,
    },
    /// Compare an STL bounding box with its declared SCAD dimensions.
    CheckDimensions {
        #[arg(long, required = true)]
        stl: PathBuf,
        #[arg(long, required = true)]
        scad: PathBuf,
        #[arg(long = "fn", value_parser = nonneg_arg)]
        fn_: Option<f64>,
        #[arg(long, value_parser = positive_arg)]
        fa: Option<f64>,
        #[arg(long, value_parser = positive_arg)]
        fs: Option<f64>,
        #[arg(long, value_parser = nonneg_arg)]
        abs_tol: Option<f64>,
        #[arg(long, value_parser = nonneg_arg)]
        rel_tol: Option<f64>,
        #[arg(long, default_value_t = 0.005, value_parser = nonneg_arg)]
        floor: f64,
    },
    /// Check or approve protected validation limits.
    CheckLimits {
        #[arg(value_enum)]
        action: LimitAction,
        #[arg(long)]
        quote: Option<String>,
        #[arg(long, default_value = ".")]
        project_dir: PathBuf,
        #[arg(long)]
        brief: bool,
    },
    /// Check that assertions account for clearance terms and geometry variables.
    CheckMarginProvenance {
        #[arg(long)]
        scad: PathBuf,
        #[arg(long, default_value = "parts")]
        parts_dir: PathBuf,
    },
    /// Approve, emit, check, or report the approval status of the acceptance specification.
    Acceptance {
        #[arg(value_parser = ["approve", "emit", "check", "status"])]
        action: String,
        #[arg(long)]
        quote: Option<String>,
        #[arg(long, default_value = ".")]
        project_dir: PathBuf,
    },
    /// Requirement coverage matrix of a project test file from the signed validate --all receipt.
    Coverage {
        /// Project test file (default <project-dir>/scad_tests.json).
        file: Option<PathBuf>,
        #[arg(long, default_value = ".")]
        project_dir: PathBuf,
    },
    /// Run validate --all, then the requirement coverage matrix of a project test file.
    Test {
        /// Project test file (default <project-dir>/scad_tests.json).
        file: Option<PathBuf>,
        #[arg(long, default_value = ".")]
        project_dir: PathBuf,
    },
    /// Approve, or report the approval status of, a project test file and the validated geometry.
    Approval {
        #[arg(value_parser = ["approve", "status"])]
        action: String,
        /// Project test file (default <project-dir>/scad_tests.json).
        file: Option<PathBuf>,
        #[arg(long)]
        quote: Option<String>,
        #[arg(long, default_value = ".")]
        project_dir: PathBuf,
    },
    /// Fail-closed release gate: coverage, evidence minimum and human approval for one profile.
    ReleaseGate {
        /// Project test file (default <project-dir>/scad_tests.json).
        file: Option<PathBuf>,
        #[arg(long)]
        profile: String,
        #[arg(long, default_value = ".")]
        project_dir: PathBuf,
    },
    /// Verify that declared bore paths are open through the matching STL parts.
    CheckBoreReachability {
        #[arg(long)]
        bores: PathBuf,
        #[arg(value_name = "STL")]
        stls: Vec<PathBuf>,
    },
    /// Trace parameter changes to dependent parts and requirements.
    CheckDependencies {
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
    },
    /// Check that every declared use of a shared parameter has an assertion.
    CheckParamContext {
        #[arg(long, default_value = ".")]
        project_dir: PathBuf,
    },
    /// Check the planning document against its architecture and layout.
    CheckPlan {
        #[arg(long)]
        plan: PathBuf,
        #[arg(long)]
        layout: Option<PathBuf>,
    },
    /// Evaluate declared worst-case and RSS tolerance chains.
    CheckStackup {
        #[arg(long, default_value = ".")]
        project_dir: PathBuf,
        #[arg(long, default_value = "stackup.json")]
        stackup: PathBuf,
    },
    /// Append a validation event to the shared JSONL history.
    ValidationLog {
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
    },
    /// Execute installed Claude Code hooks.
    Hook {
        #[command(subcommand)]
        action: HookCommand,
    },
}

#[derive(Debug, Subcommand)]
enum HookCommand {
    /// Gate session stop on validation receipts.
    StopGate,
}

#[derive(Debug, Subcommand)]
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

#[derive(Clone, Copy, Debug, clap::ValueEnum)]
enum LimitAction {
    Approve,
    Check,
}

#[derive(Debug, Default, Eq, PartialEq)]
struct CliOutput {
    stdout: String,
    stderr: String,
    exit_code: i32,
    /// Verdict name and Validation Records for `--result-json`; only `from_outcome` sets them.
    verdict: Option<&'static str>,
    records: Vec<serde_json::Value>,
    /// Requirement coverage rows (coverage, test, release-gate) for `--result-json`.
    requirements: Option<serde_json::Value>,
    /// Command measurements for the envelope's optional `data` (e.g. stl-extent extents).
    data: Option<serde_json::Value>,
}

impl CliOutput {
    fn usage_error(message: String) -> Self {
        Self {
            stdout: String::new(),
            stderr: format!("{CHECK_PLAN_USAGE}\ncheck_plan.py: error: {message}\n"),
            // argparse reports malformed/missing command-line arguments as 2.
            exit_code: 2,
            ..Default::default()
        }
    }

    fn validation_log_usage_error(message: String) -> Self {
        Self {
            stdout: String::new(),
            stderr: format!("{VALIDATION_LOG_USAGE}\nvalidation_log.py: error: {message}\n"),
            exit_code: VALIDATION_LOG_EXIT.usage,
            ..Default::default()
        }
    }

    fn from_outcome(outcome: Outcome, exit_map: ExitMap) -> Self {
        let stdout = lines_to_text(outcome.lines);
        let stderr = lines_to_text(outcome.stderr_lines);
        let exit_code = exit_map.code_for(&outcome.verdict);
        let verdict = Some(match outcome.verdict {
            Verdict::Pass => "PASS",
            Verdict::Fail => "FAIL",
            Verdict::Degraded(_) => "DEGRADED",
            Verdict::Inconclusive(_) => "INCONCLUSIVE",
            Verdict::NotApplicable(_) => "NOT_APPLICABLE",
            Verdict::Usage(_) => "USAGE",
        });
        let records = outcome
            .json
            .as_ref()
            .and_then(|json| json.get("records"))
            .and_then(serde_json::Value::as_array)
            .cloned()
            .unwrap_or_default()
            .into_iter()
            .map(|mut record| {
                // checker_version is the binary's version, not the library crate's.
                if let Some(object) = record.as_object_mut() {
                    object.insert("checker_version".into(), env!("CARGO_PKG_VERSION").into());
                }
                record
            })
            .collect();
        let requirements = outcome
            .json
            .as_ref()
            .and_then(|json| json.get("requirements"))
            .cloned();
        let data = outcome
            .json
            .as_ref()
            .and_then(|json| json.get("data"))
            .cloned();
        Self {
            stdout,
            stderr,
            exit_code,
            verdict,
            records,
            requirements,
            data,
        }
    }

    /// The `--result-json` envelope (scad-modeler/schema/result.schema.json); never on stdout.
    fn write_result(&self, path: &std::path::Path, command: &str) -> std::io::Result<()> {
        let mut doc = serde_json::json!({
            "schema_version": RESULT_SCHEMA_VERSION, "command": command,
            "exit_code": self.exit_code, "verdict": self.verdict, "records": self.records,
        });
        if let Some(rows) = &self.requirements {
            doc["requirements"] = rows.clone();
        }
        if let (Some(data), Some(object)) = (&self.data, doc.as_object_mut()) {
            object.insert("data".into(), data.clone());
        }
        std::fs::write(path, format!("{doc:#}\n"))
    }
}

/// Numeric flags: syntax (finite) for all, range where the flag has no check further in. A clap
/// error exits 4 for every command.
fn finite_arg(text: &str) -> Result<f64, String> {
    scad_core::num::parse_finite(text)
}
fn nonneg_arg(text: &str) -> Result<f64, String> {
    finite_arg(text).and_then(|x| scad_core::num::nonneg(x, "value"))
}
fn positive_arg(text: &str) -> Result<f64, String> {
    finite_arg(text).and_then(|x| scad_core::num::positive(x, "value"))
}

fn behavior_define(definition: &str) -> Result<(String, String), String> {
    definition
        .split_once('=')
        .filter(|(name, value)| !name.is_empty() && !value.is_empty())
        .map(|(name, value)| (name.to_owned(), value.to_owned()))
        .ok_or_else(|| "expected NAME=VALUE".into())
}

fn lines_to_text(lines: Vec<String>) -> String {
    if lines.is_empty() {
        String::new()
    } else {
        format!("{}\n", lines.join("\n"))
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

fn option_name(token: &str) -> (&str, Option<&str>) {
    token
        .split_once('=')
        .map_or((token, None), |(name, value)| (name, Some(value)))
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

fn looks_like_option(token: &str) -> bool {
    if !token.starts_with('-') || token == "-" {
        return false;
    }
    let Some(number) = token.strip_prefix('-') else {
        return true;
    };
    let is_integer = !number.is_empty() && number.bytes().all(|byte| byte.is_ascii_digit());
    let is_decimal = number.split_once('.').is_some_and(|(whole, fraction)| {
        fraction.bytes().all(|byte| byte.is_ascii_digit())
            && !fraction.is_empty()
            && whole.bytes().all(|byte| byte.is_ascii_digit())
    });
    !(is_integer || is_decimal)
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

fn check_plan_cli(args: &[OsString]) -> CliOutput {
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

fn validation_log_cli(args: &[OsString]) -> CliOutput {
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

fn doctor(json: bool) -> CliOutput {
    use std::{env, fs, process::Command};
    let candidates = [
        env::var_os("OPENSCAD"),
        Some("openscad".into()),
        Some("openscad-nightly".into()),
        Some("OpenSCAD".into()),
        Some("/Applications/OpenSCAD.app/Contents/MacOS/OpenSCAD".into()),
        Some("/Applications/OpenSCAD-nightly.app/Contents/MacOS/OpenSCAD".into()),
    ];
    let openscad = candidates.into_iter().flatten().find_map(|candidate| {
        let output = Command::new(&candidate).arg("--version").output().ok()?;
        output.status.success().then(|| {
            let version = String::from_utf8_lossy(&output.stdout).trim().to_owned();
            let help = Command::new(&candidate).arg("--help").output().ok();
            let help = help
                .map(|o| {
                    format!(
                        "{}{}",
                        String::from_utf8_lossy(&o.stdout),
                        String::from_utf8_lossy(&o.stderr)
                    )
                    .to_lowercase()
                })
                .unwrap_or_default();
            (
                candidate.to_string_lossy().into_owned(),
                if version.is_empty() {
                    String::from_utf8_lossy(&output.stderr).trim().to_owned()
                } else {
                    version
                },
                help.contains("backend"),
                help.contains("--summary"),
            )
        })
    });
    let calibration_candidates = [
        PathBuf::from("printer_profile.json"),
        PathBuf::from("calibration/printer_profile.json"),
        env::var_os("HOME")
            .map(PathBuf::from)
            .unwrap_or_default()
            .join(".config/openscad-skills/printer_profile.json"),
    ];
    let calibration = calibration_candidates.into_iter().find(|p| p.is_file());
    let today = env::var("SCAD_CHECK_TODAY")
        .ok()
        .or_else(|| {
            Command::new("date")
                .arg("+%Y-%m-%d")
                .output()
                .ok()
                .filter(|o| o.status.success())
                .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_owned())
        })
        .unwrap_or_default();
    let (cal_status, cal_reason) = match calibration {
        None => ("none", "no calibration profile".to_owned()),
        Some(path) => {
            let result = fs::read_to_string(&path)
                .ok()
                .and_then(|s| serde_json::from_str::<serde_json::Value>(&s).ok());
            match result {
                None => ("invalid", format!("{} unreadable", path.display())),
                Some(doc)
                    if doc["material"].as_str().unwrap_or("").trim().is_empty()
                        || !doc["holes"].as_array().is_some_and(|hs| {
                            !hs.is_empty()
                                && hs.iter().all(|h| {
                                    scad_core::num::finite(&h["nominal"], "nominal").is_ok()
                                        && scad_core::num::finite(&h["measured"], "measured")
                                            .is_ok()
                                })
                        }) =>
                {
                    (
                        "invalid",
                        format!("{}: invalid calibration profile", path.display()),
                    )
                }
                Some(doc) if !today.is_empty() && doc["measured"].as_str() == Some(&today) => (
                    "ok",
                    format!(
                        "{} coupon measured today",
                        doc["material"].as_str().unwrap_or("")
                    ),
                ),
                Some(doc) => (
                    "stale",
                    format!(
                        "{} measured {}",
                        path.display(),
                        doc["measured"].as_str().unwrap_or("unknown")
                    ),
                ),
            }
        }
    };
    let mut roots = env::var_os("OPENSCADPATH")
        .map(|v| env::split_paths(&v).collect::<Vec<_>>())
        .unwrap_or_default();
    let home = env::var_os("HOME").map(PathBuf::from).unwrap_or_default();
    if cfg!(target_os = "macos") {
        roots.push(home.join("Documents/OpenSCAD/libraries"));
    } else {
        roots.push(home.join(".local/share/OpenSCAD/libraries"));
        roots.push(PathBuf::from("/usr/share/openscad/libraries"));
    }
    let bosl = roots
        .iter()
        .map(|root| root.join("BOSL2").join("std.scad"))
        .find(|p| p.is_file());
    let tier = if openscad.is_none() {
        0
    } else if cal_status == "ok" {
        5
    } else {
        2
    };
    let mut stdout = String::new();
    if json {
        stdout = serde_json::json!({"openscad": openscad.as_ref().map(|(p,v,manifold,summary)| serde_json::json!({"path":p,"version":v,"manifold":manifold,"summary":summary})), "bosl2": bosl.as_ref().map(|p|p.display().to_string()), "scad_check_version": env!("CARGO_PKG_VERSION"), "gmsh": Command::new("gmsh").arg("--version").output().ok().filter(|o|o.status.success()).map(|o|String::from_utf8_lossy(&o.stdout).trim().to_owned()), "calibration_status":cal_status,"calibration_reason":cal_reason,"max_tier":tier}).to_string()+"\n";
    } else {
        stdout.push_str("OpenSCAD\n");
        if let Some((path, version, manifold, summary)) = openscad {
            stdout.push_str(&format!(
                "  path      {path}\n  version   {version}\n  Manifold  {}\n  --summary {}\n",
                if manifold { "yes" } else { "no (older build)" },
                if summary { "yes" } else { "no" }
            ));
        } else {
            stdout.push_str("  NOT FOUND -- install it before anything else.\n");
        }
        stdout.push_str(&format!("\nBOSL2: {}\nscad-check: {}\nGmsh: {}\n\nCalibration profile: {cal_status} -- {cal_reason}\n\nHighest supportable tier: {tier}\n", bosl.map_or_else(|| "missing".to_owned(), |p| p.display().to_string()), env!("CARGO_PKG_VERSION"), if Command::new("gmsh").arg("--version").output().is_ok_and(|o|o.status.success()) {"available"} else {"missing"}));
    }
    CliOutput {
        stdout,
        stderr: String::new(),
        exit_code: if tier == 0 {
            3
        } else if cal_status != "ok" {
            2
        } else {
            0
        },
        ..Default::default()
    }
}

fn selftest() -> CliOutput {
    use std::{fs, process::Command};
    const PLATE: &str = r#"// selftest plate -- generated, do not edit
use <patterns.scad>
$fa = 2; $fs = 0.3;
plate_w = 40; plate_d = 20; plate_h = 10; bore_d = 8;
// EXPECTED_BBOX: [40, 20, 10]
// EXPECTED_HOLE: [-10, 0, 5, "Z", 8]
difference() {
    translate([-plate_w/2, -plate_d/2, 0]) cube([plate_w, plate_d, plate_h]);
    translate([-10, 0, -1]) true_hole(d = bore_d, h = plate_h + 2);
    translate([10, 0, -1]) { $fa = 12; $fs = 2; cylinder(d = bore_d, h = plate_h + 2); }
}
"#;
    let openscad = std::env::var_os("OPENSCAD").unwrap_or_else(|| "openscad".into());
    let version = Command::new(&openscad).arg("--version").output();
    let Ok(version) = version else {
        return CliOutput {
            stdout: "INCONCLUSIVE: OpenSCAD is required for selftest.\n".into(),
            stderr: String::new(),
            exit_code: 5,
            ..Default::default()
        };
    };
    if !version.status.success() {
        return CliOutput {
            stdout: "INCONCLUSIVE: OpenSCAD is required for selftest.\n".into(),
            stderr: String::new(),
            exit_code: 5,
            ..Default::default()
        };
    }
    let help = Command::new(&openscad).arg("--help").output().ok();
    let capabilities = help
        .map(|o| {
            format!(
                "{}{}",
                String::from_utf8_lossy(&o.stdout),
                String::from_utf8_lossy(&o.stderr)
            )
            .to_lowercase()
        })
        .unwrap_or_default();
    let patterns = std::env::current_exe()
        .ok()
        .and_then(|exe| {
            exe.parent()
                .map(|bin| bin.join("../../openscad-cad/references/patterns.scad"))
        })
        .into_iter()
        .chain([
            PathBuf::from("openscad-cad/references/patterns.scad"),
            PathBuf::from("../openscad-cad/references/patterns.scad"),
        ])
        .chain(
            std::env::var_os("HOME")
                .map(PathBuf::from)
                .into_iter()
                .flat_map(|home| {
                    [
                        home.join(".claude/skills/openscad-cad/references/patterns.scad"),
                        home.join(".dsh/skills/openscad-cad/references/patterns.scad"),
                    ]
                }),
        )
        .find(|path| path.is_file());
    let Some(patterns) = patterns else {
        return CliOutput {
            stdout: String::new(),
            stderr: "FAIL: patterns.scad not found -- is the openscad-cad skill present?\n".into(),
            exit_code: 3,
            ..Default::default()
        };
    };
    let dir = std::env::temp_dir().join(format!(
        "scad-selftest-{}-{}",
        std::process::id(),
        scad_core::unique_suffix()
    ));
    let source = dir.join("smoke.scad");
    let bad_source = dir.join("smoke_badbore.scad");
    let mesh = dir.join("smoke.stl");
    let pattern_copy = dir.join("patterns.scad");
    if let Err(error) = fs::create_dir_all(&dir)
        .and_then(|_| fs::copy(&patterns, &pattern_copy).map(|_| ()))
        .and_then(|_| fs::write(&source, PLATE))
        .and_then(|_| fs::write(&bad_source, PLATE.replace("[-10, 0, 5", "[10, 0, 5")))
    {
        return CliOutput {
            stdout: String::new(),
            stderr: format!("ERROR: selftest setup failed: {error}\n"),
            exit_code: 1,
            ..Default::default()
        };
    }
    let mut command = Command::new(&openscad);
    if capabilities.contains("backend") {
        command.arg("--backend=Manifold");
    }
    let rendered = command
        .args(["-o"])
        .arg(&mesh)
        .args(["--export-format=binstl"])
        .arg(&source)
        .output();
    let result = match rendered {
        Ok(output)
            if output.status.success()
                && mesh.is_file()
                && fs::metadata(&mesh).is_ok_and(|m| m.len() > 84) =>
        {
            let dims = scad_checks::dimensions::run(
                &mesh,
                &source,
                None,
                Some(2.0),
                Some(0.3),
                None,
                None,
                0.005,
            );
            let dimensions = scad_checks::dimensions::EXIT_MAP.code_for(&dims.verdict) == 0;
            let good_features = scad_checks::check_features::run(&mesh, &source, 0.05);
            let positive =
                scad_checks::check_features::EXIT_MAP.code_for(&good_features.verdict) == 0;
            let bad_features = scad_checks::check_features::run(&mesh, &bad_source, 0.05);
            let negative =
                scad_checks::check_features::EXIT_MAP.code_for(&bad_features.verdict) == 3;
            let mut stdout = format!(
                "OpenSCAD: {}\n\n1. Does patterns.scad render at all?\n  {}  true_hole() parses and renders\n\n2. Do the checkers reach the right verdicts?\n  {}  envelope check passes on a correct plate\n  {}  compensated bore passes\n  {}  UNcompensated bore fails, as it must\n\n3. OpenSCAD summary support: {}\n\n{}/4 passed\n",
                String::from_utf8_lossy(&version.stdout).trim(),
                "PASS",
                if dimensions { "PASS" } else { "FAIL" },
                if positive { "PASS" } else { "FAIL" },
                if negative { "PASS" } else { "FAIL" },
                if capabilities.contains("--summary") {
                    "supported"
                } else {
                    "not supported"
                },
                1 + usize::from(dimensions) + usize::from(positive) + usize::from(negative)
            );
            if capabilities.contains("--summary") {
                stdout.push_str("Summary support is informational; the STL export remains required for mesh checks.\n");
            }
            CliOutput {
                stdout,
                stderr: String::new(),
                exit_code: if dimensions && positive && negative {
                    0
                } else {
                    3
                },
                ..Default::default()
            }
        }
        Ok(output) => CliOutput {
            stdout: String::new(),
            stderr: format!(
                "FAIL: OpenSCAD export failed: {}\n",
                String::from_utf8_lossy(&output.stderr).trim()
            ),
            exit_code: 3,
            ..Default::default()
        },
        Err(error) => CliOutput {
            stdout: String::new(),
            stderr: format!("FAIL: could not run OpenSCAD: {error}\n"),
            exit_code: 3,
            ..Default::default()
        },
    };
    let _ = fs::remove_dir_all(dir);
    result
}

fn run(cli: Cli) -> CliOutput {
    match cli.command {
        Command::Validate {
            project_dir, part, ..
        } => CliOutput::from_outcome(
            validate::run(&project_dir, part.as_deref()),
            validate::EXIT_MAP,
        ),
        Command::CheckBehavior {
            project_dir,
            behavior,
            defines,
        } => CliOutput::from_outcome(
            behavior::run(&project_dir, &behavior, &defines),
            behavior::EXIT_MAP,
        ),
        Command::CheckFasteners {
            project_dir,
            fasteners,
            stls,
        } => CliOutput::from_outcome(
            fasteners::run(&project_dir, &fasteners, &stls),
            fasteners::EXIT_MAP,
        ),
        Command::MotionSweep {
            joints,
            step_deg,
            json_output,
            stls,
        } => CliOutput::from_outcome(
            motion_sweep::run(&joints, &stls, step_deg, json_output.as_deref()),
            motion_sweep::EXIT_MAP,
        ),
        Command::Version => CliOutput {
            stdout: format!("scad-check {}\n", env!("CARGO_PKG_VERSION")),
            stderr: String::new(),
            exit_code: 0,
            ..Default::default()
        },
        Command::ValidateSchema { requirements } => {
            CliOutput::from_outcome(genkit::run(&requirements, None, None), genkit::EXIT_MAP)
        }
        Command::Doctor { json } => doctor(json),
        Command::Selftest => selftest(),
        Command::Hook {
            action: HookCommand::StopGate,
        } => CliOutput {
            stdout: stop_gate::run(),
            stderr: String::new(),
            exit_code: 0,
            ..Default::default()
        },
        Command::List { exit_map } => {
            let mut stdout = String::from("list\nversion\ndoctor\nselftest\nvalidate-schema\n");
            let commands = [
                ("validate", validate::EXIT_MAP),
                (
                    "doctor",
                    scad_core::ExitMap {
                        pass: 0,
                        fail: 3,
                        degraded: Some(2),
                        usage: 4,
                        extra: &[],
                    },
                ),
                (
                    "selftest",
                    scad_core::ExitMap {
                        pass: 0,
                        fail: 3,
                        degraded: Some(5),
                        usage: 4,
                        extra: &[],
                    },
                ),
                ("validate-schema", genkit::EXIT_MAP),
                ("check-behavior", behavior::EXIT_MAP),
                ("check-fasteners", fasteners::EXIT_MAP),
                ("motion-sweep", motion_sweep::EXIT_MAP),
                ("acceptance", acceptance::EXIT_MAP),
                ("bore-candidates", bore_candidates::EXIT_MAP),
                ("check-assumptions", CHECK_ASSUMPTIONS_EXIT),
                ("check-bore-reachability", bore_reachability::EXIT_MAP),
                ("check-dependencies", dependencies::EXIT_MAP),
                ("check-dimensions", dimensions::EXIT_MAP),
                ("check-intake", intake::EXIT_MAP),
                ("check-limits", check_limits::EXIT_MAP),
                ("check-margin-provenance", margin_provenance::EXIT_MAP),
                ("check-joint-graph", CHECK_JOINT_GRAPH_EXIT),
                ("check-param-context", CHECK_PARAM_CONTEXT_EXIT),
                ("check-plan", CHECK_PLAN_EXIT),
                ("check-rules", check_rules::EXIT_MAP),
                ("check-scad-lint", CHECK_SCAD_LINT_EXIT),
                ("check-stackup", check_stackup::EXIT_MAP),
                ("check-service-envelope", CHECK_SERVICE_ENVELOPE_EXIT),
                ("check-topology", check_topology::EXIT_MAP),
                ("check-connectivity", check_connectivity::EXIT_MAP),
                ("check-proportions", check_proportions::EXIT_MAP),
                ("check-sensitivity", check_sensitivity::EXIT_MAP),
                ("check-features", check_features::EXIT_MAP),
                ("check-silhouette", check_silhouette::EXIT_MAP),
                ("check-attachment", attachment::EXIT_MAP),
                ("check-subfeature-overlap", subfeature_overlap::EXIT_MAP),
                ("check-strength", strength::EXIT_MAP),
                ("check-collisions", collisions::EXIT_MAP),
                ("check-relations", check_relations::EXIT_MAP),
                ("check-fits", check_fits::EXIT_MAP),
                ("check-assembly-sequence", assembly_sequence::EXIT_MAP),
                ("check-metal-strength", metal_strength::EXIT_MAP),
                ("check-metal-dfm", metal_dfm::EXIT_MAP),
                ("check-drawing", drawing::EXIT_MAP),
                ("emit-part", genkit::EXIT_MAP),
                ("check-dynamics", dynamics::EXIT_MAP),
                ("check-fea", fea::EXIT_MAP),
                ("check-step", step::EXIT_MAP),
                ("import-step", step::EXIT_MAP),
                ("export-step", step::EXIT_MAP),
                ("check-printability", printability::EXIT_MAP),
                ("receipt-sign", receipt_sign::EXIT_MAP),
                ("env-gate", env_gate::EXIT_MAP),
                ("incidents", incidents::EXIT_MAP),
                ("stl-extent", stl_extent::EXIT_MAP),
                ("coverage", requirements::EXIT_MAP),
                ("test", requirements::EXIT_MAP),
                ("approval", requirements::EXIT_MAP),
                ("release-gate", requirements::EXIT_MAP),
                ("validation-log", VALIDATION_LOG_EXIT),
                (
                    "mcp",
                    scad_core::ExitMap {
                        pass: 0,
                        fail: 0,
                        degraded: None,
                        usage: 4,
                        extra: &[],
                    },
                ),
            ];
            for (name, map) in commands {
                if exit_map {
                    use std::fmt::Write;
                    let _ = writeln!(
                        stdout,
                        "{name} pass={} fail={} degraded={:?} usage={}",
                        map.pass, map.fail, map.degraded, map.usage,
                    );
                } else {
                    stdout.push_str(name);
                    stdout.push('\n');
                }
            }
            stdout.push_str("hook stop-gate\n");
            CliOutput {
                stdout,
                stderr: String::new(),
                exit_code: 0,
                ..Default::default()
            }
        }
        Command::BoreCandidates { scad, part } => CliOutput::from_outcome(
            bore_candidates::run(&scad, part.as_deref()),
            bore_candidates::EXIT_MAP,
        ),
        Command::EnvGate {
            project_dir,
            openscad,
            write_lock,
            libs_json,
        } => {
            let mode = if libs_json {
                env_gate::Mode::LibrariesJson
            } else if write_lock {
                env_gate::Mode::WriteLock
            } else {
                env_gate::Mode::Check
            };
            CliOutput::from_outcome(
                env_gate::run(&project_dir, openscad, mode),
                env_gate::EXIT_MAP,
            )
        }
        Command::CheckBoreReachability { bores, stls } => CliOutput::from_outcome(
            bore_reachability::run(&bores, &stls),
            bore_reachability::EXIT_MAP,
        ),
        Command::ValidationLog {
            checker,
            exit_code,
            command,
            summary,
            project,
        } => CliOutput::from_outcome(
            validation_log::run(&checker, exit_code, &command, &summary, project.as_deref()),
            VALIDATION_LOG_EXIT,
        ),
        Command::CheckAssumptions { calc } => {
            CliOutput::from_outcome(check_assumptions::run(&calc), CHECK_ASSUMPTIONS_EXIT)
        }
        Command::CheckRules {
            project_dir,
            manifest,
        } => CliOutput::from_outcome(
            check_rules::run(&project_dir, manifest.as_deref()),
            check_rules::EXIT_MAP,
        ),
        Command::CheckScadLint { project_dir, scad } => {
            CliOutput::from_outcome(scad_lint::run(&project_dir, &scad), CHECK_SCAD_LINT_EXIT)
        }
        Command::CheckJointGraph {
            project_dir,
            geometry,
        } => CliOutput::from_outcome(
            check_joint_graph::run(&project_dir, geometry.as_deref()),
            CHECK_JOINT_GRAPH_EXIT,
        ),
        Command::CheckServiceEnvelope { envelope } => CliOutput::from_outcome(
            check_service_envelope::run(&envelope),
            CHECK_SERVICE_ENVELOPE_EXIT,
        ),
        Command::CheckIntake { manifest } => CliOutput::from_outcome(
            intake::run(manifest.as_deref(), std::path::Path::new(".")),
            intake::EXIT_MAP,
        ),
        Command::Mcp { root } => CliOutput {
            exit_code: mcp::serve(root.as_deref()),
            ..Default::default()
        },
        Command::StlExtent { files } => {
            CliOutput::from_outcome(stl_extent::run(&files), stl_extent::EXIT_MAP)
        }
        Command::CheckTopology { stl, scad } => {
            CliOutput::from_outcome(check_topology::run(&stl, &scad), check_topology::EXIT_MAP)
        }
        Command::CheckConnectivity { stl, scad } => CliOutput::from_outcome(
            check_connectivity::run(&stl, &scad),
            check_connectivity::EXIT_MAP,
        ),
        Command::CheckProportions { scad, stl } => CliOutput::from_outcome(
            check_proportions::run(&scad, &stl),
            check_proportions::EXIT_MAP,
        ),
        Command::CheckSensitivity { scad, stl } => CliOutput::from_outcome(
            check_sensitivity::run(&scad, &stl),
            check_sensitivity::EXIT_MAP,
        ),
        Command::CheckFeatures { stl, scad, tol } => CliOutput::from_outcome(
            check_features::run(&stl, &scad, tol),
            check_features::EXIT_MAP,
        ),
        Command::CheckSilhouette { scad, stl } => CliOutput::from_outcome(
            check_silhouette::run(&scad, &stl),
            check_silhouette::EXIT_MAP,
        ),
        Command::CheckAttachment { attachments, stls } => {
            CliOutput::from_outcome(attachment::run(&attachments, &stls), attachment::EXIT_MAP)
        }
        Command::CheckSubfeatureOverlap {
            stls,
            max_overlap_mm3,
            exempt,
        } => {
            let outcome = subfeature_overlap::run(&stls, max_overlap_mm3, exempt.as_deref());
            let code = subfeature_overlap::EXIT_MAP.code_for(&outcome.verdict);
            let args: Vec<_> = std::env::args_os()
                .skip(2)
                .map(|arg| arg.to_string_lossy().into_owned())
                .collect();
            let command = format!("check_subfeature_overlap.py {}", args.join(" "));
            validation_log::log_run(
                "subfeature_overlap",
                code,
                &command,
                &validation_log::label_for_exit(code),
                None,
            );
            CliOutput::from_outcome(outcome, subfeature_overlap::EXIT_MAP)
        }
        Command::CheckStrength {
            project_dir,
            fasteners,
            loads,
            stls,
        } => CliOutput::from_outcome(
            strength::run(&project_dir, &fasteners, &loads, &stls),
            strength::EXIT_MAP,
        ),
        Command::CheckCollisions {
            min_clearance,
            expected_contacts,
            strict,
            touch_tolerance,
            near_miss_tolerance,
            stls,
        } => CliOutput::from_outcome(
            collisions::run(
                &stls,
                min_clearance,
                expected_contacts.as_deref(),
                strict,
                touch_tolerance,
                near_miss_tolerance,
            ),
            collisions::EXIT_MAP,
        ),
        Command::CheckRelations {
            project_dir,
            relations,
        } => CliOutput::from_outcome(
            check_relations::run(&project_dir, &relations),
            check_relations::EXIT_MAP,
        ),
        Command::CheckFits {
            project_dir,
            positioned,
            joints,
            tol,
            meas_tol,
            near,
            min_area,
            strict,
        } => CliOutput::from_outcome(
            check_fits::run(
                &project_dir,
                positioned.as_deref(),
                joints.as_deref(),
                check_fits::FitOptions {
                    tolerance: tol,
                    measurement_tolerance: meas_tol,
                    near_distance: near,
                    minimum_area: min_area,
                    strict,
                },
            ),
            check_fits::EXIT_MAP,
        ),
        Command::CheckAssemblySequence {
            project_dir,
            positioned,
            exceptions,
            clearance,
            time_budget,
        } => CliOutput::from_outcome(
            assembly_sequence::run(
                &project_dir,
                positioned.as_deref(),
                exceptions.as_deref(),
                clearance,
                time_budget,
            ),
            assembly_sequence::EXIT_MAP,
        ),
        Command::CheckMetalStrength { project_dir, loads } => CliOutput::from_outcome(
            metal_strength::run(&project_dir, &loads),
            metal_strength::EXIT_MAP,
        ),
        Command::CheckMetalDfm {
            project_dir,
            dfm,
            build_dir,
        } => CliOutput::from_outcome(
            metal_dfm::run(&project_dir, &dfm, &build_dir),
            metal_dfm::EXIT_MAP,
        ),
        Command::CheckDrawing {
            project_dir,
            drawing,
            build_dir,
            part,
            all: _,
            bom,
            third_angle,
            check_only,
            tol,
        } => CliOutput::from_outcome(
            drawing::run_with_options(
                &project_dir,
                &drawing,
                &build_dir,
                part.as_deref(),
                bom,
                third_angle,
                check_only,
                tol,
            ),
            drawing::EXIT_MAP,
        ),
        Command::EmitPart {
            requirements,
            output,
            check,
            kit_root,
        } => CliOutput::from_outcome(
            genkit::run(
                &requirements,
                if check { None } else { output.as_deref() },
                kit_root.as_deref(),
            ),
            genkit::EXIT_MAP,
        ),
        Command::CheckDynamics {
            project_dir,
            build_dir,
            dynamics,
        } => CliOutput::from_outcome(
            dynamics::run(&project_dir, &build_dir, &dynamics),
            dynamics::EXIT_MAP,
        ),
        Command::CheckFea {
            project_dir,
            build_dir,
            fea,
        } => CliOutput::from_outcome(fea::run(&project_dir, &build_dir, &fea), fea::EXIT_MAP),
        Command::CheckStep { step, stl } => {
            CliOutput::from_outcome(step::run(&step, &stl), step::EXIT_MAP)
        }
        Command::ImportStep {
            step: input,
            output,
        } => {
            let outcome = match step::import_step_stl(&input, &output) {
                Ok(()) => Outcome::new(
                    scad_core::Verdict::Pass,
                    vec![format!("STL {}", output.display())],
                ),
                Err(error)
                    if error.kind() == std::io::ErrorKind::InvalidData
                        && error.to_string().starts_with("INCONCLUSIVE:") =>
                {
                    Outcome::new(
                        scad_core::Verdict::Inconclusive("step-occt-failure".to_owned()),
                        vec![],
                    )
                    .with_stderr(vec![error.to_string()])
                }
                Err(error) if error.kind() == std::io::ErrorKind::InvalidData => {
                    Outcome::new(scad_core::Verdict::Fail, vec![])
                        .with_stderr(vec![format!("FAIL STEP import: {error}")])
                }
                Err(error) => Outcome::new(scad_core::Verdict::Usage(error.to_string()), vec![])
                    .with_stderr(vec![format!("ERROR: {error}")]),
            };
            CliOutput::from_outcome(outcome, step::EXIT_MAP)
        }
        Command::ExportStep {
            output,
            stl,
            box_mm,
        } => {
            let result = match stl {
                Some(input) => step::export_stl_step(&input, &output),
                None => <[f64; 3]>::try_from(box_mm)
                    .map_err(|_| std::io::Error::other("--box-mm needs x,y,z dimensions"))
                    .and_then(|size| step::export_box_step(&output, size)),
            };
            let outcome = match result {
                Ok(()) => Outcome::new(
                    scad_core::Verdict::Pass,
                    vec![format!("STEP {}", output.display())],
                ),
                Err(error) => Outcome::new(scad_core::Verdict::Usage(error.to_string()), vec![])
                    .with_stderr(vec![format!("ERROR: {error}")]),
            };
            CliOutput::from_outcome(outcome, step::EXIT_MAP)
        }
        Command::CheckPrintability {
            stl,
            build_axis,
            bed,
            layer,
            overhang_deg,
            nozzle_d,
            min_wall,
            wall_samples,
            baseplate_eps,
            process,
            inplace_gap,
            max_thick,
        } => {
            let axis: Result<Vec<f64>, _> = build_axis.split(',').map(str::parse).collect();
            match axis {
                Ok(v) if v.len() == 3 => CliOutput::from_outcome(
                    printability::run_with_options(
                        &stl,
                        [v[0], v[1], v[2]],
                        overhang_deg,
                        nozzle_d,
                        min_wall,
                        wall_samples,
                        baseplate_eps,
                        printability::PrintabilityOptions {
                            process: printability::PrintProcess::parse(&process)
                                .unwrap_or_default(),
                            bed: bed.last_chunk().copied(),
                            layer,
                            inplace_gap,
                            max_thick,
                        },
                    ),
                    printability::EXIT_MAP,
                ),
                _ => CliOutput::usage_error(format!(
                    "error: --build-axis must be 3 comma-separated numbers, got {build_axis:?}"
                )),
            }
        }
        Command::SlicerOracle {
            stls,
            machine,
            process,
            filament,
        } => CliOutput::from_outcome(
            slicer_oracle::run(&stls, &machine, &process, &filament),
            slicer_oracle::EXIT_MAP,
        ),
        Command::ReceiptSign { action, receipt } => {
            CliOutput::from_outcome(receipt_sign::run(&action, &receipt), receipt_sign::EXIT_MAP)
        }
        Command::Incidents { action } => {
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
        Command::CheckDimensions {
            stl,
            scad,
            fn_,
            fa,
            fs,
            abs_tol,
            rel_tol,
            floor,
        } => CliOutput::from_outcome(
            dimensions::run(&stl, &scad, fn_, fa, fs, abs_tol, rel_tol, floor),
            dimensions::EXIT_MAP,
        ),
        Command::CheckLimits {
            action,
            quote,
            project_dir,
            brief,
        } => {
            let outcome = match action {
                LimitAction::Approve => {
                    check_limits::approve(&project_dir, quote.as_deref().unwrap_or(""))
                }
                LimitAction::Check => check_limits::check(&project_dir, brief),
            };
            CliOutput::from_outcome(outcome, check_limits::EXIT_MAP)
        }
        Command::CheckMarginProvenance { scad, parts_dir } => CliOutput::from_outcome(
            margin_provenance::run(&scad, Some(&parts_dir)),
            margin_provenance::EXIT_MAP,
        ),
        Command::Acceptance {
            action,
            quote,
            project_dir,
        } => CliOutput::from_outcome(
            acceptance::run(&action, &project_dir, quote.as_deref()),
            acceptance::EXIT_MAP,
        ),
        Command::Coverage { file, project_dir } => {
            let file = file.unwrap_or_else(|| project_dir.join(requirements::DEFAULT_FILE));
            CliOutput::from_outcome(
                requirements::coverage(&project_dir, &file),
                requirements::EXIT_MAP,
            )
        }
        Command::Test { file, project_dir } => {
            let file = file.unwrap_or_else(|| project_dir.join(requirements::DEFAULT_FILE));
            CliOutput::from_outcome(
                requirements::test(&project_dir, &file),
                requirements::EXIT_MAP,
            )
        }
        Command::Approval {
            action,
            file,
            quote,
            project_dir,
        } => {
            let file = file.unwrap_or_else(|| project_dir.join(requirements::DEFAULT_FILE));
            CliOutput::from_outcome(
                requirements::approval(&action, &project_dir, &file, quote.as_deref()),
                requirements::EXIT_MAP,
            )
        }
        Command::ReleaseGate {
            file,
            profile,
            project_dir,
        } => {
            let file = file.unwrap_or_else(|| project_dir.join(requirements::DEFAULT_FILE));
            CliOutput::from_outcome(
                requirements::release_gate(&project_dir, &file, &profile),
                requirements::EXIT_MAP,
            )
        }
        Command::CheckDependencies {
            scad,
            all,
            change,
            parts_dir,
            joints,
            bores,
        } => {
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
        Command::CheckParamContext { project_dir } => CliOutput::from_outcome(
            check_param_context::run(&project_dir),
            CHECK_PARAM_CONTEXT_EXIT,
        ),
        Command::CheckPlan { plan, layout } => {
            CliOutput::from_outcome(check_plan::run(&plan, layout.as_deref()), CHECK_PLAN_EXIT)
        }
        Command::CheckStackup {
            project_dir,
            stackup,
        } => CliOutput::from_outcome(
            check_stackup::run(&project_dir, &stackup),
            check_stackup::EXIT_MAP,
        ),
    }
}

fn emit(output: CliOutput) -> i32 {
    print!("{}", output.stdout);
    eprint!("{}", output.stderr);
    output.exit_code
}

fn main() {
    // Keep crash as the only exit-1 path; normalize Rust panics at the CLI boundary.
    std::panic::set_hook(Box::new(|info| {
        let location = info
            .location()
            .map_or_else(|| "unknown".to_owned(), ToString::to_string);
        let message = info.payload_as_str().unwrap_or("panic").replace('\n', " ");
        eprintln!("CRASH: {location}: {message}");
        std::process::exit(1);
    }));
    trigger_test_panic();
    let args: Vec<OsString> = std::env::args_os().collect();
    #[cfg(feature = "occt")]
    if args.get(1).and_then(|arg| arg.to_str()) == Some("__occt-tessellate") {
        let result = match (args.get(2), args.get(3)) {
            (Some(input), Some(output)) => {
                step::occt_tessellate_child(&PathBuf::from(input), &PathBuf::from(output))
            }
            _ => Err("internal OCCT tessellator expects input and output paths".to_owned()),
        };
        if let Err(error) = result {
            eprintln!("{error}");
            std::process::exit(3);
        }
        std::process::exit(0);
    }
    let exit_code = if args.get(1).and_then(|arg| arg.to_str()) == Some("check-plan") {
        emit(check_plan_cli(&args[2..]))
    } else if args.get(1).and_then(|arg| arg.to_str()) == Some("validation-log") {
        emit(validation_log_cli(&args[2..]))
    } else if args.get(1).and_then(|arg| arg.to_str()) == Some("stl-extent") {
        // The oracle took every argument as a file; only `--result-json P` is lifted out.
        let (result_json, files) = stl_extent_args(&args[2..]);
        emit_with_result(
            run(Cli {
                command: Command::StlExtent { files },
                result_json: None,
            }),
            result_json,
            "stl-extent",
        )
    } else {
        let parsed = Cli::command()
            .try_get_matches_from(args)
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
                let _ = error.print();
                code
            }
        }
    };
    std::process::exit(exit_code);
}

/// Print the output and write the `--result-json` envelope; an unwritable path is exit 4.
fn emit_with_result(output: CliOutput, result_json: Option<PathBuf>, name: &str) -> i32 {
    let written = result_json
        .as_ref()
        .map(|path| (path, output.write_result(path, name)));
    let code = emit(output);
    match written {
        Some((path, Err(error))) => {
            eprintln!("ERROR: --result-json {}: {error}", path.display());
            4
        }
        _ => code,
    }
}

/// `stl-extent` argv: `--result-json P` / `--result-json=P` anywhere, every other argument a file.
fn stl_extent_args(args: &[OsString]) -> (Option<PathBuf>, Vec<PathBuf>) {
    let mut result_json = None;
    let mut files = Vec::new();
    let mut rest = args.iter();
    while let Some(arg) = rest.next() {
        match arg.to_str() {
            Some("--result-json") => match rest.next() {
                Some(path) => result_json = Some(PathBuf::from(path)),
                None => files.push(PathBuf::from(arg)),
            },
            Some(text) if text.starts_with("--result-json=") => {
                result_json = Some(PathBuf::from(&text["--result-json=".len()..]));
            }
            _ => files.push(PathBuf::from(arg)),
        }
    }
    (result_json, files)
}

#[allow(clippy::panic)] // This hidden trigger verifies the CLI crash exit contract.
fn trigger_test_panic() {
    if std::env::var_os("SCAD_TEST_PANIC").is_some_and(|value| value == "1") {
        panic!("SCAD_TEST_PANIC=1");
    }
}

#[cfg(test)]
mod tests {
    use super::{
        CHECK_ASSUMPTIONS_EXIT, CHECK_PLAN_EXIT, CHECK_PLAN_HELP, CHECK_PLAN_USAGE,
        CHECK_SERVICE_ENVELOPE_EXIT, CheckPlanArgs, CliOutput, VALIDATION_LOG_EXIT,
        VALIDATION_LOG_HELP, VALIDATION_LOG_USAGE, check_plan_cli, parse_check_plan_args,
        parse_validation_log_args, validation_log_cli,
    };
    use scad_checks::{check_connectivity, dependencies, dimensions};
    use scad_core::{Outcome, Verdict};
    use std::ffi::OsString;
    use std::path::PathBuf;

    fn args(values: &[&str]) -> Vec<OsString> {
        values.iter().map(OsString::from).collect()
    }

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
    fn unrelated_validation_log_exit_map_is_preserved() {
        assert_eq!(VALIDATION_LOG_EXIT.usage, 2);
    }

    #[test]
    fn dependency_unknown_variable_uses_usage_four() {
        assert_eq!(
            dependencies::EXIT_MAP.code_for(&Verdict::Inconclusive("missing-variable".into())),
            4
        );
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
