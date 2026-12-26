use crate::mesh_assets::MeshAssets;
use crate::{
    acceptance, assembly_sequence, attachment, bore_reachability, check_assumptions,
    check_connectivity, check_features, check_fits, check_joint_graph, check_limits,
    check_param_context, check_plan, check_proportions, check_relations, check_sensitivity,
    check_service_envelope, check_silhouette, check_stackup, check_topology, collisions,
    dimensions, env_gate, intake, margin_provenance, metal_dfm, metal_strength, receipt_sign,
    scad_lint, scad_render::Scratch, strength, subfeature_overlap, validation_log,
};
use regex::Regex;
use scad_core::{Checked, ExitMap, Outcome, Verdict};
use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    env,
    ffi::OsString,
    fs::{self, File, OpenOptions},
    io::{self, Read},
    path::{Path, PathBuf},
    process::Command,
    sync::{
        Mutex, OnceLock,
        atomic::{AtomicU64, Ordering},
    },
    time::Instant,
};

static USER_VALIDATE_DEFINES: OnceLock<Mutex<Vec<String>>> = OnceLock::new();
#[cfg(not(test))]
static USER_BUILD_OVERRIDE: OnceLock<Mutex<Option<PathBuf>>> = OnceLock::new();
#[cfg(test)]
thread_local! {
    static TEST_BUILD_OVERRIDE: std::cell::RefCell<Option<PathBuf>> = const { std::cell::RefCell::new(None) };
}
static USER_VARIANT_CASCADE: OnceLock<Mutex<bool>> = OnceLock::new();
fn user_validate_defines() -> Vec<String> {
    USER_VALIDATE_DEFINES
        .get_or_init(|| Mutex::new(Vec::new()))
        .lock()
        .map(|v| v.clone())
        .unwrap_or_default()
}

fn motion_declared(project: &Path) -> bool {
    fs::read(project.join("joints.json"))
        .ok()
        .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok())
        .and_then(|value| value.get("motion").cloned())
        .is_some_and(|motion| match motion {
            Value::Null | Value::Bool(false) => false,
            Value::Array(values) => !values.is_empty(),
            Value::Object(values) => !values.is_empty(),
            Value::String(value) => !value.is_empty(),
            ref value @ Value::Number(_) => scad_core::num::produced(value) != Some(0.0),
            Value::Bool(true) => true,
        })
}

/// Text of the misspelled-motion-key error for `joints.json`, if it has one.
fn motion_key_error(project: &Path) -> Option<String> {
    let path = project.join("joints.json");
    let value = fs::read(&path)
        .ok()
        .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok())?;
    crate::motion_sweep::misspelled_motion_key(&path, &value)
}

pub const EXIT_MAP: ExitMap = ExitMap {
    pass: 0,
    fail: 1,
    degraded: Some(2),
    usage: 5,
    extra: &[],
};

const PART_CHECKS: [&str; 7] = [
    "connectivity",
    "dimensions",
    "features",
    "topology",
    "sensitivity",
    "proportions",
    "silhouette",
];

/// Files `import()` and `surface()` can read; a receipt covers all of them when a name is computed.
const OPENSCAD_IMPORT_EXTENSIONS: &[&str] = &[
    "csg", "stl", "off", "obj", "amf", "3mf", "svg", "dxf", "dat", "png",
];

#[derive(Clone, Copy, PartialEq, Eq)]
enum GateCost {
    Cheap,
    Expensive,
}

// Single source of truth for the variant cascade. Unlisted gates retain their normal ordering.
const GATE_COST_CLASSES: &[(&str, GateCost)] = &[
    ("render", GateCost::Cheap),
    ("dimensions", GateCost::Cheap),
    ("collisions", GateCost::Cheap),
    ("connectivity", GateCost::Cheap),
    ("topology", GateCost::Cheap),
    ("features", GateCost::Cheap),
    ("fea", GateCost::Expensive),
    ("assembly_sequence", GateCost::Expensive),
    ("wear", GateCost::Expensive),
    ("mechanics", GateCost::Expensive),
    ("metal", GateCost::Expensive),
];

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
enum Status {
    Skip,
    Skipped,
    Pass,
    Advisory,
    Inconclusive,
    Fail,
}

impl Status {
    fn label(self) -> &'static str {
        match self {
            Self::Skip => "SKIP",
            Self::Skipped => "SKIPPED",
            Self::Pass => "PASS",
            Self::Advisory => "ADVISORY",
            Self::Inconclusive => "INCONCLUSIVE",
            Self::Fail => "FAIL",
        }
    }
}

fn status_for_outcome(verdict: &Verdict, degraded: Status) -> Status {
    match verdict {
        verdict if verdict.is_pass() => Status::Pass,
        Verdict::Done => Status::Skip,
        Verdict::NotApplicable(_) => Status::Skip,
        Verdict::Inconclusive(reason)
            if matches!(reason.as_str(), "gauge" | "record-inconclusive") =>
        {
            Status::Inconclusive
        }
        Verdict::Degraded(_) | Verdict::Inconclusive(_) => degraded,
        Verdict::Fail | Verdict::Usage(_) => Status::Fail,
        verdict => {
            if verdict.is_pass() {
                Status::Pass
            } else {
                Status::Fail
            }
        }
    }
}

fn merge_coaxial_verdict(relations: &mut Outcome, coaxial: &Outcome) {
    if matches!(relations.verdict, Verdict::Fail | Verdict::Usage(_)) {
        return;
    }
    if matches!(
        coaxial.verdict,
        Verdict::Fail | Verdict::Usage(_) | Verdict::Inconclusive(_)
    ) {
        relations.verdict = coaxial.verdict.clone();
    }
}

#[cfg(test)]
mod verdict_readback_tests {
    use super::{Status, merge_coaxial_verdict, status_for_outcome};
    use scad_core::{Checked, Outcome, Verdict};

    #[test]
    fn coaxial_inconclusive_reaches_validate_and_existing_fail_wins() {
        let coaxial = Outcome::new(
            Verdict::Inconclusive("coaxial-data-missing".into()),
            Vec::new(),
        );
        let mut relations = Outcome::new(Verdict::Pass(Checked::new(1).unwrap()), Vec::new());
        merge_coaxial_verdict(&mut relations, &coaxial);
        assert_eq!(relations.verdict, coaxial.verdict);
        assert_eq!(
            status_for_outcome(&relations.verdict, Status::Inconclusive),
            Status::Inconclusive
        );

        relations.verdict = Verdict::Fail;
        merge_coaxial_verdict(&mut relations, &coaxial);
        assert_eq!(relations.verdict, Verdict::Fail);
    }

    #[test]
    fn coaxial_inconclusive_does_not_mask_relations_usage_error() {
        let usage = Outcome::new(Verdict::Usage("invalid relations.json".into()), Vec::new());
        let coaxial = Outcome::new(
            Verdict::Inconclusive("coaxial-data-missing".into()),
            Vec::new(),
        );
        let mut relations = usage.clone();
        merge_coaxial_verdict(&mut relations, &coaxial);
        assert_eq!(relations.verdict, usage.verdict);
        assert_eq!(
            status_for_outcome(&relations.verdict, Status::Inconclusive),
            Status::Fail
        );
    }

    #[test]
    fn record_inconclusive_absorbs_as_inconclusive_status() {
        assert_eq!(
            status_for_outcome(
                &Verdict::Inconclusive("record-inconclusive".into()),
                Status::Fail,
            ),
            Status::Inconclusive
        );
    }

    #[test]
    fn status_maps_pass_done_and_fail_to_distinct_gate_states() {
        assert_eq!(
            status_for_outcome(
                &Verdict::Pass(scad_core::Checked::new(1).unwrap()),
                Status::Fail
            ),
            Status::Pass
        );
        assert_eq!(
            status_for_outcome(&Verdict::Done, Status::Fail),
            Status::Skip
        );
        assert_eq!(
            status_for_outcome(&Verdict::Fail, Status::Inconclusive),
            Status::Fail
        );
    }
}

struct Validation<'a> {
    project: &'a Path,
    model: scad_core::model::Model,
    build: PathBuf,
    openscad: OsString,
    backend: String,
    mode: String,
    output: Outcome,
    coverage: [usize; 6],
    cascade: bool,
    rejected_by: Option<(String, String)>,
    checks: Map<String, Value>,
    declaration_errors: Vec<String>,
    meshes: MeshAssets,
    step_directory: Option<PathBuf>,
    step_unavailable: bool,
    pre_rendered: BTreeMap<PathBuf, Result<(Rendered, String), String>>,
    render_tool_failure: bool,
    render_total: usize,
    render_reused: usize,
    checker_total: usize,
    checker_reused: usize,
    /// Validation Records from absorbed outcomes not yet claimed by a CHECK_RESULT line.
    pending_records: Vec<Value>,
    /// One entry per CHECK_RESULT line: the check, its status and the records it claimed.
    announced: Vec<(String, Status, Vec<Value>)>,
    openscad_version: Option<String>,
    assembly_sequence_seconds: usize,
    run_started: Instant,
    gate_started: Instant,
    /// `process::openscad_process_nanos()` at run start and at the current gate's start.
    render_nanos_at_run_start: u64,
    render_nanos_at_gate_start: u64,
    gate_timings: BTreeMap<String, GateTiming>,
    reused_at_gate_start: usize,
}

/// The checker a receipt (`skill`) and an approval (`checker_version` in requirements.lock) were
/// made by: `scad-rust-<binary version>+<build identity>`, so a rebuilt checker voids both.
pub(crate) fn checker_identity() -> String {
    format!("scad-rust-{}", crate::checker_version())
}

fn nanos_to_s(nanos: u64) -> f64 {
    std::time::Duration::from_nanos(nanos).as_secs_f64()
}

#[derive(Clone, Copy, Default)]
struct GateTiming {
    wall_s: f64,
    render_s: f64,
    reused: bool,
}

/// Positioned meshes this validate run rendered from assembly.scad (one file name per line).
const RENDERED_MANIFEST: &str = ".rendered-by-validate";

impl Validation<'_> {
    fn cached_checker(
        &mut self,
        name: &str,
        stl: &Path,
        source: &Path,
        check: impl FnOnce() -> Outcome,
    ) -> Outcome {
        self.checker_total += 1;
        if env::var("SCAD_NO_CACHE").as_deref() != Ok("1")
            && let Some(key) = verdict_cache_key(name, stl, source)
        {
            let artifact_id = format!("{:x}", Sha256::digest(stl.to_string_lossy().as_bytes()));
            let cache = self
                .build
                .join(".cache")
                .join("verdict")
                .join(format!("{name}_{artifact_id}.json"));
            if let Err(error) = guard_build_path(self.project, &cache) {
                return Outcome::new(Verdict::Usage("invalid build directory".into()), Vec::new())
                    .with_stderr(vec![format!("ERROR: {error}")]);
            }
            if let Ok(bytes) = fs::read(&cache)
                && let Ok(record) = serde_json::from_slice::<Value>(&bytes)
                && crate::receipt_sign::verify_value(&record)
                && record.get("key").and_then(Value::as_str) == Some(&key)
                && let Some(outcome) = outcome_from_json(record.get("outcome"))
                && cacheable_outcome(&outcome)
            {
                self.checker_reused += 1;
                let display = stl.strip_prefix(self.project).unwrap_or(stl);
                self.output.lines.push(format!(
                    "VERDICT CACHED: {name}.py on {}",
                    display.display()
                ));
                return outcome;
            }
            let outcome = check();
            // Store only a settled verdict, and only if no input changed while the checker ran.
            if cacheable_outcome(&outcome)
                && verdict_cache_key(name, stl, source).as_deref() == Some(key.as_str())
                && let mut value = json!({"key": key, "outcome": outcome_to_json(&outcome)})
                && crate::receipt_sign::sign_value(&mut value, true)
                && let Ok(value) = serde_json::to_vec(&value)
            {
                if let Some(parent) = cache.parent() {
                    let _ = fs::create_dir_all(parent);
                }
                let _ = fs::write(cache, value);
            }
            return outcome;
        }
        check()
    }

    fn cached_assembly_checker(
        &mut self,
        name: &str,
        stls: &[PathBuf],
        inputs: &[PathBuf],
        knobs: &[(&str, String)],
        check: impl FnOnce(&mut MeshAssets) -> Outcome,
    ) -> Outcome {
        self.checker_total += 1;
        if env::var("SCAD_NO_CACHE").as_deref() != Ok("1")
            && let Some(key) = assembly_verdict_cache_key(name, stls, inputs, knobs)
        {
            let cache = self
                .build
                .join(".cache")
                .join("verdict")
                .join(format!("{name}_assembly.json"));
            if let Err(error) = guard_build_path(self.project, &cache) {
                return Outcome::new(Verdict::Usage("invalid build directory".into()), Vec::new())
                    .with_stderr(vec![format!("ERROR: {error}")]);
            }
            if let Ok(bytes) = fs::read(&cache)
                && let Ok(record) = serde_json::from_slice::<Value>(&bytes)
                && crate::receipt_sign::verify_value(&record)
                && record.get("key").and_then(Value::as_str) == Some(&key)
                && let Some(outcome) = outcome_from_json(record.get("outcome"))
                && cacheable_outcome(&outcome)
            {
                self.checker_reused += 1;
                self.output
                    .lines
                    .push(format!("VERDICT CACHED: {name} (assembly)"));
                return outcome;
            }
            let outcome = check(&mut self.meshes);
            if cacheable_outcome(&outcome)
                && assembly_verdict_cache_key(name, stls, inputs, knobs).as_deref()
                    == Some(key.as_str())
                && let mut value = json!({
                    "key": key,
                    "outcome": outcome_to_json(&outcome)
                })
                && crate::receipt_sign::sign_value(&mut value, true)
                && let Ok(value) = serde_json::to_vec(&value)
            {
                if let Some(parent) = cache.parent() {
                    let _ = fs::create_dir_all(parent);
                }
                let _ = fs::write(cache, value);
            }
            return outcome;
        }
        check(&mut self.meshes)
    }

    fn announce(&mut self, check: &str, status: Status, detail: &str) {
        let wall_s = self.gate_started.elapsed().as_secs_f64();
        let reused = self.render_reused + self.checker_reused > self.reused_at_gate_start;
        let render_nanos = crate::process::openscad_process_nanos();
        let timing = self.gate_timings.entry(check.to_owned()).or_default();
        timing.wall_s += wall_s;
        timing.render_s += nanos_to_s(render_nanos - self.render_nanos_at_gate_start);
        timing.reused |= reused;
        self.render_nanos_at_gate_start = render_nanos;
        self.reused_at_gate_start = self.render_reused + self.checker_reused;
        self.gate_started = Instant::now();
        let (claimed, rest) = std::mem::take(&mut self.pending_records)
            .into_iter()
            .partition(|record| record["check"] == check);
        self.pending_records = rest;
        self.announced.push((check.into(), status, claimed));
        let label = status.label();
        self.coverage[status as usize] += 1;
        self.checks.insert(
            check.into(),
            json!({"status": label, "version": crate::checker_version()}),
        );
        self.output
            .lines
            .push(format!("CHECK_RESULT {check}={label}"));
        if !detail.is_empty() {
            self.output.lines.push(format!("  -> {detail}"));
        }
        let description = if detail.is_empty() {
            label.into()
        } else {
            format!("{label}: {detail}")
        };
        validation_log::log_run(
            check,
            i32::from(status == Status::Fail),
            &format!("scad-check validate {}", self.mode),
            &description,
            self.project.to_str(),
        );
    }

    fn absorb(&mut self, outcome: Outcome, degraded: Status) -> Status {
        if let Some(records) = outcome
            .json
            .as_ref()
            .and_then(|json| json.get("records"))
            .and_then(Value::as_array)
        {
            // Checkers name their inputs as given (absolute here); records keep project-relative paths.
            let relative = |value: &mut Value| {
                if let Some(path) = value.as_str().map(Path::new)
                    && let Ok(rest) = path.strip_prefix(self.project)
                {
                    *value = json!(rest.to_string_lossy());
                }
            };
            for mut record in records.iter().cloned() {
                if let Some(geometry) = record["derived_from"]["geometry"].as_array_mut() {
                    geometry.iter_mut().for_each(|g| relative(&mut g["path"]));
                }
                if record["derived_from"]["requirement_source"].is_object() {
                    relative(&mut record["derived_from"]["requirement_source"]["name"]);
                }
                self.pending_records.push(record);
            }
        }
        let status = status_for_outcome(&outcome.verdict, degraded);
        self.output.lines.extend(outcome.lines);
        self.output.stderr_lines.extend(outcome.stderr_lines);
        status
    }

    fn check(&mut self, name: &str, outcome: Outcome, degraded: Status) {
        let status = self.absorb(outcome, degraded);
        self.announce(name, status, "");
    }

    fn reject_expensive(&mut self, check: &str, reason: &str) {
        if self.rejected_by.is_some() {
            return;
        }
        self.rejected_by = Some((check.to_owned(), reason.to_owned()));
        let applicable = GATE_COST_CLASSES
            .iter()
            .filter(|(_, cost)| *cost == GateCost::Expensive)
            .map(|(name, _)| *name)
            .filter(|name| match *name {
                "fea" => self.project.join("fea.json").is_file(),
                "wear" => self.project.join("wear.json").is_file(),
                "metal" => self.project.join("metal_loads.json").is_file(),
                "mechanics" => motion_declared(self.project),
                "assembly_sequence" => self.project.join("assembly.scad").is_file(),
                _ => false,
            })
            .collect::<Vec<_>>();
        self.skip_expensive(&applicable);
        self.output.lines.push(format!(
            "VARIANT_REJECTED skipped expensive checks: {}; rejected by {check}: {reason}",
            applicable.join(", ")
        ));
    }

    fn skip_expensive(&mut self, checks: &[&str]) {
        for check in checks {
            if self.checks.contains_key(*check) {
                continue;
            }
            self.announce(check, Status::Skipped, "skipped after cheap check failed");
        }
    }

    fn declared(&mut self, name: &str, file: &str, check: impl FnOnce(&Path) -> Outcome) {
        let path = self.project.join(file);
        if path.is_file() {
            self.check(name, check(&path), Status::Fail);
        } else {
            self.announce(name, Status::Skip, &format!("no {file}"));
        }
    }

    fn render(&mut self, source: &Path, destination: &Path, defines: &[String]) -> Rendered {
        self.render_source(source, destination, defines, false)
    }

    fn render_source(
        &mut self,
        source: &Path,
        destination: &Path,
        defines: &[String],
        rewrite_preflight: bool,
    ) -> Rendered {
        self.render_total += 1;
        let native_defines;
        let defines = if let Some(directory) = &self.step_directory {
            let path = directory.to_string_lossy().replace('\\', "/");
            let Ok(literal) = serde_json::to_string(&path) else {
                return Rendered::Failure;
            };
            native_defines = defines
                .iter()
                .cloned()
                .chain([format!("SCAD_STEP_DIR={literal}")])
                .collect::<Vec<_>>();
            &native_defines
        } else {
            defines
        };
        let result = self.pre_rendered.remove(source).unwrap_or_else(|| {
            render(
                &self.backend,
                self.project,
                source,
                destination,
                defines,
                rewrite_preflight,
            )
            .map_err(|error| error.to_string())
        });
        match result {
            Ok((rendered, log)) => {
                let cached = log.starts_with("\u{0}CACHE_HIT\n");
                let log = log.strip_prefix("\u{0}CACHE_HIT\n").unwrap_or(&log);
                let tool_failure = log.starts_with("\u{0}TOOL_FAILURE\n");
                self.render_tool_failure |= tool_failure;
                let log = log.strip_prefix("\u{0}TOOL_FAILURE\n").unwrap_or(log);
                if cached {
                    self.render_reused += 1;
                    let display = destination
                        .strip_prefix(self.project)
                        .unwrap_or(destination);
                    self.output.lines.push(format!(
                        "CACHED: {} (inputs unchanged since its last render)",
                        display.display()
                    ));
                }
                self.output.lines.extend(
                    log.lines()
                        .filter(|line| show_render_line(line))
                        .map(str::to_owned),
                );
                if matches!(rendered, Rendered::Failure) {
                    if log.contains("WARNING:") {
                        self.output
                            .stderr_lines
                            .push("ERROR: render stopped by a warning under --hardwarnings".into());
                    }
                    self.output
                        .stderr_lines
                        .push(format!("ERROR: render failed: {}", source.display()));
                }
                rendered
            }
            Err(error) => {
                self.render_tool_failure |= error.to_ascii_lowercase().contains("timed out")
                    || error.contains("capture limit");
                self.output.stderr_lines.push(format!(
                    "ERROR: render failed for {}: {error}",
                    source.display()
                ));
                Rendered::Failure
            }
        }
    }

    fn prepare_step_parts(&mut self, wrappers: &[PathBuf]) -> BTreeMap<PathBuf, Option<PathBuf>> {
        let mut prepared = BTreeMap::new();
        let directory = self.build.join("step");
        for wrapper in wrappers {
            let Ok(source) = fs::read_to_string(wrapper) else {
                continue;
            };
            let Some(name) = marker_value(&source, "STEP_SOURCE") else {
                continue;
            };
            let result = (|| {
                let stem = wrapper.file_stem().ok_or("missing SCAD part name")?;
                let mut filename = stem.to_os_string();
                filename.push(".stl");
                let artifact = directory.join(&filename);
                guard_build_path(self.project, &directory).map_err(|error| error.to_string())?;
                for stale in [&artifact, &self.build.join(&filename)] {
                    guard_build_path(self.project, stale).map_err(|error| error.to_string())?;
                    if let Err(error) = fs::remove_file(stale)
                        && error.kind() != io::ErrorKind::NotFound
                    {
                        return Err(format!("could not clear {}: {error}", stale.display()));
                    }
                }
                let native = step_companion(wrapper, name).ok_or(
                    "STEP_SOURCE must name a .step or .stp file next to the SCAD part".to_string(),
                )?;
                let input = canonical(&native)
                    .map_err(|error| format!("could not open {}: {error}", native.display()))?;
                if !input.starts_with(self.project) || !input.is_file() {
                    return Err(format!(
                        "STEP source is outside the project or is not a file: {}",
                        native.display()
                    ));
                }
                fs::create_dir_all(&directory).map_err(|error| error.to_string())?;
                crate::step::import_step_stl(&input, &artifact)
                    .map_err(|error| format!("could not import {}: {error}", native.display()))?;
                Ok(input)
            })();
            let native = match result {
                Ok(input) => {
                    self.step_directory = Some(directory.clone());
                    Some(input)
                }
                Err(error) => {
                    self.output
                        .stderr_lines
                        .push(format!("FAIL STEP {}: {error}", wrapper.display()));
                    None
                }
            };
            prepared.insert(wrapper.clone(), native);
        }
        prepared
    }

    fn preflight(&mut self, parts: &[PathBuf], extra: &[PathBuf]) {
        let project = self.project;
        let params = project.join("params.scad");
        if params.is_file() {
            let result =
                Scratch::new().and_then(|scratch| {
                    let wrapper = scratch.join("preflight.scad");
                    let include = params.to_string_lossy().replace('\\', "/");
                    fs::write(&wrapper, format!("include <{include}>\ncube(1);\n"))?;
                    Ok(self.render_source(
                        &wrapper,
                        &self.build.join(".analytic_check.stl"),
                        &[],
                        true,
                    ))
                });
            let status = if matches!(result, Ok(Rendered::Geometry)) {
                Status::Pass
            } else {
                Status::Fail
            };
            self.announce(
                "analytic_bounds",
                status,
                "evaluated assertions in params.scad",
            );
            self.check(
                "margin_provenance",
                margin_provenance::run(&params, Some(&project.join("parts"))),
                Status::Fail,
            );
        } else {
            self.announce("analytic_bounds", Status::Skip, "no params.scad");
            self.announce("margin_provenance", Status::Skip, "no params.scad");
        }
        self.check(
            "param_context",
            check_param_context::run(project),
            Status::Fail,
        );
        self.check("scad_lint", scad_lint::run(project, extra), Status::Fail);
        self.declared("assumptions", "calculations.md", check_assumptions::run);
        self.declared(
            "service_envelope",
            "service_envelope.md",
            check_service_envelope::run,
        );
        if parts.len() >= 3 && !project.join("plan.md").is_file() {
            self.announce(
                "plan",
                Status::Fail,
                "assemblies with three or more parts require plan.md",
            );
        } else {
            let layout = project.join("layout.scad");
            self.declared("plan", "plan.md", |plan| {
                check_plan::run(plan, layout.is_file().then_some(layout.as_path()))
            });
        }
        self.check(
            "acceptance",
            acceptance::run("check", project, None),
            Status::Inconclusive,
        );
        self.check(
            "limits",
            check_limits::check(project, true),
            Status::Inconclusive,
        );
    }

    fn part(
        &mut self,
        source: &Path,
        assembly: bool,
        checks: &mut [Status; 7],
    ) -> (Rendered, Option<PathBuf>) {
        let output = source.with_extension("stl");
        let Some(name) = output.file_name() else {
            return (Rendered::Failure, None);
        };
        let stl = self.build.join(name);
        self.meshes.invalidate(&stl);
        let Ok(text) = fs::read_to_string(source) else {
            self.output
                .stderr_lines
                .push(format!("ERROR: could not read {}", source.display()));
            return (Rendered::Failure, None);
        };
        self.output.lines.push(format!(
            "--- Validating {} -> {} ---",
            source.display(),
            stl.display()
        ));
        let rendered = self.render(source, &stl, &[]);
        if matches!(rendered, Rendered::Empty)
            && marker_value(&text, "LIBRARY_FILE").is_some_and(|s| !s.is_empty())
        {
            self.output.lines.push(format!(
                "SKIP: {} declares LIBRARY_FILE and renders no geometry",
                source.display()
            ));
            return (Rendered::Library, None);
        }
        if !matches!(rendered, Rendered::Geometry) {
            if matches!(rendered, Rendered::Empty) {
                self.output
                    .stderr_lines
                    .push(format!("ERROR: {} renders nothing", source.display()));
            }
            self.output.stderr_lines.push(format!(
                "ERROR: {} produced no usable STL",
                source.display()
            ));
            return (Rendered::Failure, None);
        }
        if marker(&text, "PREVIEW_FILE") {
            self.output
                .lines
                .push(format!("SKIP: {} declares PREVIEW_FILE", source.display()));
            return (Rendered::Preview, Some(stl));
        }
        let has_dimensions = ["EXPECTED_BBOX", "EXPECTED_VOLUME", "EXPECTED_MASS"]
            .iter()
            .any(|name| marker_value(&text, name).is_some());
        let has_features = marker(&text, "EXPECTED_HOLE");
        let has_topology = marker(&text, "EXPECTED_THROUGH_HOLES");
        let checks_using_mesh = [!assembly, has_dimensions, has_features, has_topology]
            .into_iter()
            .filter(|needed| *needed)
            .count();
        let mesh = (checks_using_mesh > 1 || self.mode == "--all")
            .then(|| {
                self.meshes
                    .load(&stl)
                    .ok()
                    .filter(|mesh| !mesh.faces.is_empty())
            })
            .flatten();
        let shared = mesh.as_deref();
        if !assembly {
            let connectivity = self.cached_checker("check_connectivity", &stl, source, || {
                shared.map_or_else(
                    || check_connectivity::run(&stl, Some(source)),
                    |mesh| check_connectivity::run_with_mesh(&stl, source, mesh),
                )
            });
            checks[0] = checks[0].max(self.absorb(connectivity, Status::Fail));
            for (required, exemption) in [
                ("EXPECTED_BBOX", "NO_BBOX"),
                ("EXPECTED_THROUGH_HOLES", "NO_THROUGH_HOLES_CHECK"),
            ] {
                if marker_value(&text, required).is_none()
                    && !marker_value(&text, exemption).is_some_and(|s| !s.is_empty())
                {
                    self.declaration_errors.push(format!(
                        "{}: declare {required} or {exemption}: <reason>",
                        source.display()
                    ));
                }
            }
        }
        let checks_for_source: [Option<Outcome>; 6] = [
            has_dimensions.then(|| {
                self.cached_checker("check_dimensions", &stl, source, || {
                    shared.map_or_else(
                        || dimensions::run(&stl, source, None, None, None, None, None, 0.005),
                        |mesh| {
                            dimensions::run_with_mesh(
                                &stl, source, None, None, None, None, None, 0.005, mesh,
                            )
                        },
                    )
                })
            }),
            has_features.then(|| {
                self.cached_checker("check_features", &stl, source, || {
                    shared.map_or_else(
                        || check_features::run(&stl, source, 0.05),
                        |mesh| check_features::run_with_mesh(&stl, source, 0.05, mesh),
                    )
                })
            }),
            has_topology.then(|| {
                self.cached_checker("check_topology", &stl, source, || {
                    shared.map_or_else(
                        || check_topology::run(&stl, source),
                        |mesh| check_topology::run_with_mesh(&stl, source, mesh),
                    )
                })
            }),
            marker(&text, "SENSITIVE_TO").then(|| {
                self.cached_checker("check_sensitivity", &stl, source, || {
                    check_sensitivity::run(source, &stl)
                })
            }),
            marker(&text, "PROPORTION").then(|| {
                self.cached_checker("check_proportions", &stl, source, || {
                    check_proportions::run(source, &stl)
                })
            }),
            marker(&text, "SILHOUETTE").then(|| {
                self.cached_checker("check_silhouette", &stl, source, || {
                    check_silhouette::run(source, &stl)
                })
            }),
        ];
        for (index, outcome) in checks_for_source.into_iter().enumerate() {
            if let Some(outcome) = outcome {
                checks[index + 1] = checks[index + 1].max(self.absorb(outcome, Status::Fail));
            }
        }
        (Rendered::Geometry, Some(stl))
    }

    fn mesh_declaration(
        &mut self,
        name: &str,
        file: &str,
        stls: &[PathBuf],
        unavailable: Status,
        check: impl FnOnce(&Path, &[PathBuf], &mut MeshAssets) -> Outcome,
    ) {
        let path = self.project.join(file);
        if !path.is_file() {
            self.announce(name, Status::Skip, &format!("no {file}"));
        } else if stls.is_empty() {
            self.announce(
                name,
                unavailable,
                &format!("{file} declared, but no usable meshes were available"),
            );
        } else {
            let outcome = check(&path, stls, &mut self.meshes);
            self.check(name, outcome, Status::Fail);
        }
    }

    fn subfeatures(&mut self, parts: &[PathBuf]) {
        let mut status = Status::Skip;
        let mut declared = false;
        let dir = self.build.join("subfeatures");
        let exempt = self.project.join("fusions.json");
        for part in parts {
            let text = fs::read_to_string(part).unwrap_or_default();
            let Some(names) = marker_value(&text, "SUBFEATURES") else {
                continue;
            };
            declared = true;
            let names: Vec<_> = names
                .split(|c: char| c == ',' || c.is_whitespace())
                .filter(|name| !name.is_empty())
                .collect();
            if names.len() < 2 {
                continue;
            }
            let mut meshes = Vec::new();
            let stem = part.file_stem().unwrap_or_default().to_string_lossy();
            for name in names {
                if !valid_file_component(name) {
                    status = Status::Fail;
                    continue;
                }
                let output = dir.join(format!("{stem}__{name}.stl"));
                if matches!(
                    self.render(part, &output, &[format!("SUBFEATURE={}", json!(name))]),
                    Rendered::Geometry
                ) {
                    meshes.push(output);
                } else {
                    self.output.stderr_lines.push(format!(
                        "ERROR: sub-feature '{name}' rendered nothing ({stem})"
                    ));
                    status = Status::Fail;
                }
            }
            if meshes.len() >= 2 {
                status = status.max(self.absorb(
                    subfeature_overlap::run(
                        &meshes,
                        0.5,
                        exempt.is_file().then_some(exempt.as_path()),
                    ),
                    Status::Fail,
                ));
            }
        }
        self.announce(
            "subfeature_overlap",
            status,
            if status == Status::Skip && !declared {
                "declare // SUBFEATURES: in templates/part_template.scad"
            } else {
                ""
            },
        );
    }

    fn assembly(&mut self, parts: &[PathBuf], printable: usize) -> Vec<PathBuf> {
        let project = self.project;
        let joints = project.join("joints.json");
        let motion = motion_declared(project);
        let directory = self.build.join("positioned");
        if let Err(error) = guard_build_path(self.project, &directory) {
            self.output
                .stderr_lines
                .push(format!("ERROR: unsafe build output path: {error}"));
            return Vec::new();
        }
        let assembly = project.join("assembly.scad");
        if !assembly.is_file() {
            if !self.checks.contains_key("mechanics") {
                if let Some(error) = motion_key_error(project) {
                    self.announce("mechanics", Status::Fail, &error);
                } else {
                    self.announce(
                        "mechanics",
                        if motion {
                            Status::Inconclusive
                        } else {
                            Status::Skip
                        },
                        if motion {
                            "motion is declared, but assembly.scad is missing"
                        } else {
                            "no motion declared"
                        },
                    );
                }
            }
            // Parts exported straight to build/positioned (no assembly.scad) are the fastener input,
            // as in Python; meshes an earlier validate run rendered from a now-removed assembly are not.
            let rendered =
                fs::read_to_string(directory.join(RENDERED_MANIFEST)).unwrap_or_default();
            return files(&directory, "stl")
                .into_iter()
                .filter(|mesh| {
                    let name = mesh.file_name().and_then(|n| n.to_str()).unwrap_or("");
                    !rendered.lines().any(|line| line == name)
                })
                .collect();
        }

        // Never feed an earlier run's positioned parts into this run's checks.
        let mut paths = Vec::new();
        let mut removal_failed = false;
        for stale in files(&directory, "stl") {
            if let Err(error) = guard_build_path(self.project, &stale) {
                self.output
                    .stderr_lines
                    .push(format!("ERROR: unsafe build output path: {error}"));
                removal_failed = true;
                continue;
            }
            if let Err(error) = fs::remove_file(&stale) {
                self.output.stderr_lines.push(format!(
                    "ERROR: could not clear positioned mesh {}: {error}",
                    stale.display()
                ));
                removal_failed = true;
            }
        }
        if self.step_unavailable {
            self.announce(
                "mechanics",
                Status::Inconclusive,
                "one or more native STEP parts were not validated",
            );
            return paths;
        }
        let mut names = BTreeSet::new();
        let mut optional = BTreeSet::new();
        for path in parts {
            let Some(name) = path.file_stem().and_then(|stem| stem.to_str()) else {
                continue;
            };
            names.insert(name.to_owned());
            if let Ok(source) = fs::read_to_string(path)
                && (marker(&source, "PREVIEW_FILE") || marker(&source, "LIBRARY_FILE"))
            {
                optional.insert(name.to_owned());
            }
        }
        if let (Ok(layout), Ok(pattern)) = (
            fs::read_to_string(project.join("layout.scad")),
            Regex::new(r#"(?m)^\s*\[\s*"([A-Za-z0-9_]+)""#),
        ) {
            names.extend(
                pattern
                    .captures_iter(&layout)
                    .map(|capture| capture[1].to_owned()),
            );
        }
        if let Ok(bytes) = fs::read(project.join("behavior.json"))
            && let Ok(behavior) = serde_json::from_slice::<Value>(&bytes)
        {
            if let Some(bodies) = behavior["bodies"].as_object() {
                for body in bodies.values() {
                    if let Some(renders) = body["render"].as_array() {
                        names.extend(renders.iter().filter_map(|render| {
                            (render["MODE"].as_str() == Some("part"))
                                .then(|| render["PART"].as_str().map(str::to_owned))
                                .flatten()
                        }));
                    }
                }
            }
            if let Some(spares) = behavior["spares"].as_array() {
                optional.extend(spares.iter().filter_map(Value::as_str).map(str::to_owned));
            }
        }
        let mut missing = Vec::new();
        for name in names {
            let mesh = directory.join(format!("{name}.stl"));
            if valid_file_component(&name)
                && matches!(
                    self.render(
                        &assembly,
                        &mesh,
                        &["MODE=\"part\"".into(), format!("PART={}", json!(name))]
                    ),
                    Rendered::Geometry
                )
            {
                paths.push(mesh);
            } else if !optional.contains(&name) {
                missing.push(name);
            }
        }
        let manifest = paths
            .iter()
            .filter_map(|mesh| mesh.file_name().and_then(|n| n.to_str()))
            .map(|name| format!("{name}\n"))
            .collect::<String>();
        if let Err(error) = guard_build_path(self.project, &directory.join(RENDERED_MANIFEST)) {
            self.output
                .stderr_lines
                .push(format!("ERROR: unsafe build output path: {error}"));
            return Vec::new();
        }
        if let Err(error) = fs::create_dir_all(&directory)
            .and_then(|()| fs::write(directory.join(RENDERED_MANIFEST), manifest))
        {
            self.output.stderr_lines.push(format!(
                "ERROR: could not record positioned meshes in {}: {error}",
                directory.display()
            ));
        }
        if !missing.is_empty() {
            let detail = format!(
                "positioned render failed or was empty for: {} ",
                missing.join(", ")
            );
            self.announce("collisions", Status::Inconclusive, &detail);
            self.announce(
                "mechanics",
                if motion { Status::Fail } else { Status::Skip },
                &detail,
            );
            return Vec::new();
        }
        let assembly_stl = self.build.join("assembly.stl");
        let only_one = printable <= 1 && !motion;
        let problem = if removal_failed {
            Some("could not clear meshes from an earlier run")
        } else if paths.len() < 2 && !only_one {
            Some("fewer than two positioned parts rendered via MODE=part")
        } else if paths.len() > 1 && assembly_stl.is_file() {
            match same_assembly_geometry(&mut self.meshes, &assembly_stl, &paths) {
                Ok(false) => None,
                Ok(true) => Some(
                    "a positioned part has exactly the assembly's geometry -- assembly.scad's MODE/PART switch did not take effect; guard its default (SKILL.md §6): MODE = is_undef(MODE) ? \"assembly\" : MODE;",
                ),
                Err(_) => Some("could not verify positioned mesh geometry"),
            }
        } else {
            None
        };
        if let Some(detail) = problem {
            self.announce("collisions", Status::Inconclusive, detail);
            let bad_switch = detail.contains("geometry");
            self.announce(
                "mechanics",
                if motion || bad_switch {
                    Status::Fail
                } else {
                    Status::Skip
                },
                detail,
            );
            return Vec::new();
        }
        if paths.len() < 2 {
            for name in ["collisions", "mechanics"] {
                self.announce(name, Status::Skip, "no positioned part pair to check");
            }
            return paths;
        }
        let declared_contacts = joints.is_file().then_some(joints.as_path());
        let collision_inputs = [joints.clone()];
        let collision_outcome = self.cached_assembly_checker(
            "collisions",
            &paths,
            &collision_inputs,
            &[
                ("min_clearance", "0".into()),
                ("strict", "false".into()),
                ("touch_tolerance", "0.05".into()),
                ("near_miss_tolerance", "0.2".into()),
            ],
            |assets| {
                collisions::run_with_assets(
                    &paths,
                    0.0,
                    declared_contacts,
                    false,
                    0.05,
                    0.2,
                    Some(assets),
                )
            },
        );
        self.check("collisions", collision_outcome, Status::Inconclusive);
        if self.cascade
            && self
                .checks
                .get("collisions")
                .and_then(|v| v["status"].as_str())
                == Some("FAIL")
            && self.rejected_by.is_none()
        {
            self.reject_expensive("collisions", "collision check failed");
        }
        if joints.is_file() || project.join("attachments.json").is_file() {
            let mut contact_inputs = vec![
                project.join("joints.json"),
                project.join("attachments.json"),
                project.join("behavior.json"),
            ];
            contact_inputs.extend(files(&project.join("parts"), "scad"));
            let contact_stls = assembly_cache_mesh_inputs(&self.build, &paths);
            let build = self.build.clone();
            let outcome = self.cached_assembly_checker(
                "contact_geometry",
                &contact_stls,
                &contact_inputs,
                &[],
                |assets| {
                    check_joint_graph::run_with_assets(
                        project,
                        &build,
                        Some(&directory),
                        Some(assets),
                    )
                },
            );
            let status = self.absorb(outcome, Status::Fail);
            self.announce("contact_geometry", status, "");
        } else {
            self.announce("contact_geometry", Status::Skip, "");
        }
        if !self.checks.contains_key("assembly_sequence") {
            let sequence_inputs = [project.join("assembly.json")];
            let sequence_stls = assembly_cache_mesh_inputs(&self.build, &paths);
            let sequence_seconds = self.assembly_sequence_seconds;
            let sequence_outcome = self.cached_assembly_checker(
                "assembly_sequence",
                &sequence_stls,
                &sequence_inputs,
                &[
                    ("clearance", "0.05".into()),
                    ("time_budget_seconds", sequence_seconds.to_string()),
                ],
                |assets| {
                    assembly_sequence::run_with_assets(
                        project,
                        Some(&directory),
                        None,
                        0.05,
                        sequence_seconds as f64,
                        Some(assets),
                    )
                },
            );
            self.check("assembly_sequence", sequence_outcome, Status::Inconclusive);
        }
        crate::model::set_positioned(&mut self.model, &paths);
        let fits_outcome = check_fits::run_with_model(
            project,
            Some(&directory),
            None,
            check_fits::FitOptions {
                tolerance: 0.05,
                measurement_tolerance: 0.01,
                near_distance: 0.3,
                minimum_area: 1.0,
                strict: false,
            },
            Some(&mut self.meshes),
            Some(&self.model),
        );
        self.check("fits", fits_outcome, Status::Inconclusive);
        if !self.checks.contains_key("mechanics") {
            if motion {
                // The sweep renders BOSL2 for gear centre distances and its records carry the
                // OpenSCAD version and the libs.lock hash, so both are part of the key.
                let motion_inputs = [joints.clone(), project.join("libs.lock")];
                let openscad = openscad_identity().map(|id| format!("{:x}", Sha256::digest(id)));
                let sweep =
                    |_: &mut MeshAssets| crate::motion_sweep::run(&joints, &paths, None, None);
                // It also resolves BOSL2 itself, so the resolved BOSL2 files are in the key too.
                let motion_outcome = if let Some(bosl2) = bosl2_identity() {
                    self.cached_assembly_checker(
                        "motion_sweep",
                        &paths,
                        &motion_inputs,
                        &[
                            ("step_override", "none".into()),
                            ("openscad", openscad.unwrap_or_else(|| "unavailable".into())),
                            ("bosl2", bosl2),
                        ],
                        sweep,
                    )
                } else {
                    self.checker_total += 1;
                    sweep(&mut self.meshes)
                };
                self.check("mechanics", motion_outcome, Status::Inconclusive);
            } else if let Some(error) = motion_key_error(project) {
                self.announce("mechanics", Status::Fail, &error);
            } else {
                self.announce("mechanics", Status::Skip, "no motion declared");
            }
        }
        paths
    }

    fn combined(&mut self, parts: &[PathBuf], stls: &[PathBuf], printable: usize) {
        let project = self.project;
        let joints_outcome =
            check_joint_graph::run_with_assets(project, &self.build, None, Some(&mut self.meshes));
        self.check("joints", joints_outcome, Status::Fail);
        let behavior = project.join("behavior.json");
        if behavior.is_file() {
            self.check(
                "behavior",
                crate::behavior::run(project, &behavior, &self.model, &[]),
                Status::Inconclusive,
            );
        } else if project.join("assembly.scad").is_file() && printable >= 2 {
            self.announce(
                "behavior",
                Status::Fail,
                "an assembly with two or more printable parts requires behavior.json",
            );
        } else {
            self.announce("behavior", Status::Skip, "no behavior.json");
        }
        self.mesh_declaration(
            "bore_reachability",
            "bores.json",
            stls,
            Status::Skip,
            |file, paths, assets| bore_reachability::run_with_assets(file, paths, Some(assets)),
        );
        self.mesh_declaration(
            "attachment",
            "attachments.json",
            stls,
            Status::Inconclusive,
            |file, paths, assets| attachment::run_with_assets(file, paths, Some(assets)),
        );
        self.subfeatures(parts);
        let positioned = self.assembly(parts, printable);
        crate::model::set_positioned(&mut self.model, &positioned);
        self.mesh_declaration(
            "fasteners",
            "fasteners.json",
            &positioned,
            Status::Inconclusive,
            |file, paths, assets| {
                crate::fasteners::run_with_assets(project, file, paths, Some(assets))
            },
        );
        let fasteners = project.join("fasteners.json");
        let loads = project.join("loads.json");
        let inserts = fasteners.is_file()
            && parts.iter().any(|path| {
                let text = fs::read_to_string(path)
                    .unwrap_or_default()
                    .to_ascii_lowercase();
                ["heat-set", "heat set", "insert"]
                    .iter()
                    .any(|term| text.contains(term))
            });
        let outcome = strength::run_positioned_with_model(
            project,
            &fasteners,
            &loads,
            Some(&positioned),
            &self.model,
        );
        // Only when nothing is declared: a load case without its limit is "not checked", not missing insert evidence.
        if inserts
            && outcome
                .lines
                .iter()
                .any(|line| line.starts_with("STRENGTH: nothing declared"))
        {
            self.absorb(outcome, Status::Inconclusive);
            self.announce(
                "strength",
                Status::Fail,
                "declared inserts require strength evidence",
            );
        } else {
            self.check("strength", outcome, Status::Inconclusive);
        }
        self.check(
            "stackup",
            check_stackup::run(project, &project.join("stackup.json")),
            Status::Inconclusive,
        );
        let rejected = self.cascade && self.rejected_by.is_some();
        if rejected {
            self.skip_expensive(&["wear"]);
        } else {
            self.declared("wear", "wear.json", |file| crate::wear::run(project, file));
        }
        if rejected {
            self.skip_expensive(&["metal"]);
        } else {
            self.check(
                "metal",
                metal_strength::run(project, &project.join("metal_loads.json")),
                Status::Inconclusive,
            );
        }
        self.check(
            "dfm",
            metal_dfm::run_with_artifacts(&project.join("dfm.json"), &self.build, Some(stls)),
            Status::Inconclusive,
        );
        let fea_manifest = project.join("fea.json");
        if rejected && fea_manifest.is_file() {
            self.skip_expensive(&["fea"]);
        } else if fea_manifest.is_file() {
            self.check(
                "fea",
                crate::fea::run_positioned_with_model(
                    project,
                    &self.build,
                    &fea_manifest,
                    Some(stls),
                    &self.model,
                ),
                Status::Inconclusive,
            );
        }
        if project.join("drawing.json").is_file() {
            self.check(
                "drawing",
                crate::drawing::run_with_artifacts(
                    project,
                    &project.join("drawing.json"),
                    &self.build,
                    stls,
                    &self.model,
                ),
                Status::Inconclusive,
            );
        }
        if project.join("dynamics.json").is_file() {
            self.check(
                "dynamics",
                crate::dynamics::run_with_artifacts(
                    project,
                    &self.build,
                    &project.join("dynamics.json"),
                    &self.model,
                    Some(stls),
                ),
                Status::Inconclusive,
            );
        }
        let mut relations = check_relations::run_positioned_with_model(
            project,
            &project.join("relations.json"),
            Some(&positioned),
            &self.model,
        );
        let coaxial = check_relations::run_coaxial_positioned_with_model(
            project,
            Some(&positioned),
            &self.model,
        );
        merge_coaxial_verdict(&mut relations, &coaxial);
        relations.lines.extend(coaxial.lines);
        let mut records = relations
            .json
            .as_ref()
            .and_then(|json| json.get("records"))
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        records.extend(
            coaxial
                .json
                .as_ref()
                .and_then(|json| json.get("records"))
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .cloned(),
        );
        relations.json = Some(json!({"records": records}));
        self.check("relations", relations, Status::Inconclusive);
    }

    fn advisories(&mut self, stls: &[PathBuf]) {
        let project = self.project;
        let has_printable_parts = stls
            .iter()
            .any(|mesh| mesh.file_name().is_none_or(|name| name != "assembly.stl"));
        self.announce(
            "printability",
            if has_printable_parts {
                Status::Advisory
            } else {
                Status::Skip
            },
            "run scad-check check-printability --stl <stl> for per-part findings",
        );
        self.declared("intake", "design_manifest.json", |manifest| {
            intake::run(Some(manifest), project)
        });
        self.announce(
            "dependencies",
            Status::Skip,
            "on-demand analysis via scad-check check-dependencies",
        );
    }

    /// Validation Records for --result-json and the `--all` receipt (never stdout): the checker's
    /// own records per CHECK_RESULT line, else one synthesized record (UNKNOWN, or HEURISTIC for
    /// an advisory) with the verdict of the line and the rendered STL hashes as its geometry.
    fn attach_records(&mut self, artifacts: Option<&Map<String, Value>>) {
        self.output.json = Some(json!({
            "records": self.records(artifacts),
            "render_tool_failure": self.render_tool_failure,
        }));
    }

    fn records(&self, artifacts: Option<&Map<String, Value>>) -> Vec<Value> {
        use scad_core::record::{Environment, EvidenceClass, Geometry, Judged, Record, push};
        let geometry: Vec<Geometry> = artifacts
            .into_iter()
            .flatten()
            .map(|(path, digest)| Geometry {
                path: path.clone(),
                sha256: digest.as_str().map(str::to_owned),
                repaired: false,
            })
            .collect();
        let environment = Environment {
            openscad: self.openscad_version.clone(),
            libs_lock_sha256: hash(&self.project.join("libs.lock")),
        };
        let mut records = Vec::new();
        for (check, status, claimed) in &self.announced {
            if !claimed.is_empty() {
                // Checker records carry the library crate's version; the receipt names this build.
                records.extend(claimed.iter().cloned().map(|mut record| {
                    record["checker_version"] = json!(crate::checker_version());
                    record
                }));
            }
            let (verdict, class) = match *status {
                Status::Skip => (Judged::NotApplicable, EvidenceClass::Unknown),
                Status::Skipped => (Judged::Skipped, EvidenceClass::Unknown),
                Status::Pass => (Judged::Pass, EvidenceClass::Unknown),
                Status::Advisory => (Judged::Advisory, EvidenceClass::Heuristic),
                Status::Inconclusive => (Judged::Inconclusive, EvidenceClass::Unknown),
                Status::Fail => (Judged::Fail, EvidenceClass::Unknown),
            };
            let mut record = Record::new(
                format!("validate {check}"),
                check,
                crate::checker_version(),
                verdict,
                class,
            );
            record.derived_from.geometry.clone_from(&geometry);
            record.environment = environment.clone();
            // Snapshot digests are always present, so this cannot be a MissingHash.
            // Keep the serialization policy centralized: an untraceable PASS is reported as
            // inconclusive by `push`, while FAIL records remain visible without hashes.
            if let Err(error) = push(&record, &mut records) {
                eprintln!("could not serialize validation record for {check}: {error}");
            }
        }
        records.extend(self.pending_records.iter().cloned());
        for record in &mut records {
            let env = &mut record["environment"];
            if env["openscad"].is_null() {
                env["openscad"] = json!(environment.openscad);
            }
            if env["libs_lock_sha256"].is_null() {
                env["libs_lock_sha256"] = json!(environment.libs_lock_sha256);
            }
        }
        records
    }

    fn finish(
        mut self,
        previous: Value,
        sources: Map<String, Value>,
        declarations: Map<String, Value>,
        other_failure: bool,
        rendered: Option<&[PathBuf]>,
    ) -> Outcome {
        let [skip, skipped, _, advisory, inconclusive, fail] = self.coverage;
        let suffix = if self.mode == "--all" {
            ""
        } else {
            ", single-part mode"
        };
        let judged_passes = self
            .announced
            .iter()
            .filter(|(check, status, _)| *status == Status::Pass && check != "receipt")
            .count();
        self.output.verdict = if fail > 0 || other_failure {
            Verdict::Fail
        } else if inconclusive > 0 {
            Verdict::Degraded("inconclusive".into())
        } else {
            Checked::new(judged_passes).map_or(Verdict::Done, Verdict::Pass)
        };
        let verdict = match self.output.verdict {
            Verdict::Pass(_) | Verdict::Done => "PASS",
            Verdict::Fail => "FAIL",
            _ => "INCONCLUSIVE",
        };
        let mode = self.mode.clone();
        if mode == "--all" {
            // The receipt check is part of the signed gate state on every successful run.
            self.announce("receipt", Status::Pass, "signed validation receipt written");
        }
        let pass = self.coverage[Status::Pass as usize];
        let libraries = env_gate::run(
            self.project,
            Some(self.openscad.clone()),
            env_gate::Mode::LibrariesJson,
        );
        let libraries = libraries
            .json
            .or_else(|| {
                libraries
                    .lines
                    .first()
                    .and_then(|line| serde_json::from_str(line).ok())
            })
            .unwrap_or_else(|| json!({}));
        let mut record = json!({
            "schema": 2, "when": validation_log::utc_timestamp(), "mode": mode, "verdict": verdict,
            "coverage": {"passed": pass, "failed": fail, "not_applicable": skip, "skipped": skipped, "inconclusive": inconclusive, "advisory": advisory},
            "sources": sources, "libs": libraries, "checks": self.checks,
        });
        let prior_locked = previous.get("limits_locked").and_then(Value::as_bool) == Some(true);
        let mut rendered_artifacts = None;
        if mode == "--all" {
            record["declarations"] = Value::Object(declarations);
            if let Some(paths) = rendered {
                match snapshot(self.project, paths.iter().cloned()) {
                    Ok(artifacts) => {
                        rendered_artifacts = Some(artifacts.clone());
                        record["rendered_stls"] = Value::Object(artifacts);
                    }
                    Err(error) => {
                        self.announce("receipt", Status::Inconclusive, &error);
                        if self.output.verdict.is_pass() || self.output.verdict == Verdict::Done {
                            self.output.verdict = Verdict::Degraded("receipt".into());
                            record["verdict"] = json!("INCONCLUSIVE");
                        }
                        record["checks"] = json!(self.checks);
                        record["coverage"]["inconclusive"] =
                            json!(self.coverage[Status::Inconclusive as usize]);
                    }
                }
            }
            record["skill"] = json!(checker_identity());
            record["defines"] = json!(user_validate_defines());
            // Requirement coverage reads verdicts only from signed records.
            record["records"] = json!(self.records(rendered_artifacts.as_ref()));
            record["limits_locked"] =
                json!(self.project.join("limits.lock").is_file() || prior_locked);
        } else if previous["mode"] == "--all" {
            let last_single = record;
            record = previous;
            if receipt_sign::assembly_refresh_required(&record) {
                record["assembly_refresh_required"] = json!(true);
            }
            record["last_single"] = last_single;
        } else {
            let mut merged = record["sources"].as_object().cloned().unwrap_or_default();
            if let Some(old) = previous["sources"].as_object() {
                for (file, digest) in old {
                    if !merged.contains_key(file)
                        && digest.as_str() == hash(&self.project.join(file)).as_deref()
                    {
                        merged.insert(file.clone(), digest.clone());
                    }
                }
            }
            record["sources"] = Value::Object(merged);
        }
        let receipt_path = self.build.join(".validation_state.json");
        if let Err(error) = guard_build_path(self.project, &receipt_path)
            .and_then(|()| write_receipt(&receipt_path, &record))
        {
            self.announce(
                "receipt",
                Status::Inconclusive,
                &format!("could not write a signed validation receipt: {error}"),
            );
            if self.output.verdict.is_pass() || self.output.verdict == Verdict::Done {
                self.output.verdict = Verdict::Degraded("receipt".into());
            }
        }
        self.attach_records(rendered_artifacts.as_ref());
        let total_s = self.run_started.elapsed().as_secs_f64();
        let render_total_s =
            nanos_to_s(crate::process::openscad_process_nanos() - self.render_nanos_at_run_start);
        let gates = self.gate_timings.iter().map(|(name, timing)| {
            (name.clone(), json!({"wall_s": timing.wall_s, "render_s": timing.render_s, "reused": timing.reused}))
        }).collect::<Map<String, Value>>();
        let slowest = self
            .gate_timings
            .iter()
            .max_by(|a, b| a.1.wall_s.total_cmp(&b.1.wall_s));
        if let Some(json) = self.output.json.as_mut() {
            json["timings"] =
                json!({"total_s": total_s, "render_total_s": render_total_s, "gates": gates});
        }
        // A conservative per-check dependency set: every announced check is tied to all
        // project sources/declarations and rendered meshes observed by this validate run.
        // This intentionally over-approximates dependencies so the plan cannot miss changes.
        let mut inputs = Map::new();
        let mut all_inputs = record["sources"].as_object().cloned().unwrap_or_default();
        if let Some(declarations) = record["declarations"].as_object() {
            all_inputs.extend(declarations.clone());
        }
        if let Some(artifacts) = rendered_artifacts.as_ref() {
            all_inputs.extend(artifacts.clone());
        }
        // `sources` can be narrowed to the checked/rendered part in some validate
        // paths. The plan is intentionally conservative: include every part's SCAD
        // include/use closure so changing a part can never leave a dependent check
        // looking reusable merely because its positioned STL was unavailable.
        let part_sources = files(&self.project.join("parts"), "scad");
        if let Ok(part_hashes) = snapshot(self.project, input_sources(self.project, &part_sources))
        {
            all_inputs.extend(part_hashes);
        }
        // Mesh-backed checks consume the positioned instances produced by `assembly`.
        // Tie every announced check to that exact mesh set and to the source closure
        // for each part represented by a positioned mesh. In particular motion-sweep
        // reads these meshes even though its verdict is announced as `mechanics`.
        let positioned = self.build.join("positioned");
        let positioned_stls = files(&positioned, "stl");
        if !positioned_stls.is_empty() {
            if let Ok(meshes) = snapshot(self.project, positioned_stls.iter().cloned()) {
                all_inputs.extend(meshes);
            }
            for source in positioned_part_sources(self.project, &positioned_stls, &self.model) {
                if let (Some(digest), Ok(relative)) =
                    (hash(&source), source.strip_prefix(self.project))
                {
                    all_inputs.insert(
                        relative.to_string_lossy().replace('\\', "/"),
                        Value::String(digest),
                    );
                }
            }
        }
        for name in [
            "libs.lock",
            "joints.json",
            "limits.lock",
            "attachments.json",
            "behavior.json",
            "loads.json",
        ] {
            let path = self.project.join(name);
            if let Some(digest) = hash(&path) {
                all_inputs.insert(name.into(), Value::String(digest));
            }
        }
        if let Ok(entries) = fs::read_dir(&self.build) {
            for entry in entries.flatten() {
                let path = entry.path();
                if path.extension().is_some_and(|ext| ext == "stl")
                    && let (Some(digest), Ok(relative)) =
                        (hash(&path), path.strip_prefix(self.project))
                {
                    all_inputs.insert(
                        relative.to_string_lossy().replace('\\', "/"),
                        Value::String(digest),
                    );
                }
            }
        }
        for (check, _, _) in &self.announced {
            inputs.insert(check.clone(), Value::Object(all_inputs.clone()));
        }
        if let Some(json) = self.output.json.as_mut() {
            json["inputs"] = Value::Object(inputs);
            json["scad_check_version"] = json!(crate::checker_version());
            json["openscad_version"] = json!(self.openscad_version);
            json["render_tool_failure"] = json!(self.render_tool_failure);
        }
        let [skip, skipped, pass, advisory, inconclusive, fail] = self.coverage;
        self.output.lines.push(format!("COVERAGE: {pass} passed, {fail} failed, {skip} not-applicable, {skipped} skipped, {inconclusive} inconclusive, {advisory} advisory ({} checks reported{suffix}).", pass + fail + skip + skipped + inconclusive + advisory));
        self.output.lines.push(format!(
            "render: {} of {} renders reused from cache (SCAD_NO_CACHE=1 renders all)",
            self.render_reused, self.render_total
        ));
        self.output.lines.push(format!(
            "checks: {} of {} verdicts reused from cache (SCAD_NO_CACHE=1 reruns all)",
            self.checker_reused, self.checker_total
        ));
        let (slow_name, slow_s) = slowest.map_or(("none", 0.0), |(name, timing)| {
            (name.as_str(), timing.wall_s)
        });
        self.output.lines.push(format!(
            "TIMINGS: total {total_s:.3} s, OpenSCAD processes {render_total_s:.3} s, slowest {slow_name} {slow_s:.3} s"
        ));
        self.output
            .lines
            .push("NEXT: scad-check check-rules --project-dir .".into());
        let (verdict, summary) = match self.output.verdict {
            Verdict::Pass(_) => (
                "PASS",
                format!(
                    "All executed checks passed ({pass} passed, {skip} not-applicable, {advisory} advisory)."
                ),
            ),
            Verdict::Done => ("PASS", "No checks were judged.".into()),
            Verdict::Fail => (
                "FAIL",
                "FAIL: at least one check above failed. See CHECK_RESULT lines for details.".into(),
            ),
            _ => (
                "INCONCLUSIVE",
                format!("NOT VERIFIED: {inconclusive} check(s) could not determine an answer."),
            ),
        };
        self.output.lines.push(summary);
        let exit = EXIT_MAP.code_for(&self.output.verdict);
        validation_log::log_run(
            "validate_scad_all",
            exit,
            &format!("scad-check validate {mode}"),
            verdict,
            self.project.to_str(),
        );
        self.output
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Rendered {
    Geometry,
    Empty,
    Library,
    Preview,
    Failure,
}

fn show_render_line(line: &str) -> bool {
    env::var("SCAD_VERBOSE").as_deref() == Ok("1")
        || ![
            "Geometries in cache",
            "Geometry cache size",
            "CGAL Polyhedrons in cache",
            "CGAL cache size",
            "Total rendering time",
            "Rendering Polygon Mesh",
            "Compiling design",
            "Parsing design",
            "Done.",
            "Top level object is a",
            "Status:",
            "Genus:",
            "Vertices:",
            "Facets:",
        ]
        .iter()
        .any(|prefix| line.trim_start().starts_with(prefix))
}

fn files(dir: &Path, extension: &str) -> Vec<PathBuf> {
    let mut paths: Vec<_> = fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|ext| ext == extension) && path.is_file())
        .collect();
    paths.sort();
    paths
}

/// Files scad-check writes into the project; as inputs they would stale their own receipt.
fn is_scad_check_output(name: &std::ffi::OsStr) -> bool {
    name == ".validation_state.json" || name == "approved.json"
}

fn tree_files(dir: &Path, extension: &str) -> Vec<PathBuf> {
    let build = build_directory(dir);
    let mut pending = vec![dir.to_path_buf()];
    let mut paths = Vec::new();
    while let Some(current) = pending.pop() {
        if current.file_name().is_some_and(|name| {
            name == "build"
                || name == ".git"
                || name == ".claude"
                || name == "node_modules"
                || name == "target"
                || name.to_string_lossy().starts_with("codex-")
        }) || current == build
        {
            continue;
        }
        for entry in fs::read_dir(current).into_iter().flatten().flatten() {
            let path = entry.path();
            if path.is_dir() {
                pending.push(path);
            } else if path
                .file_name()
                .is_none_or(|name| !is_scad_check_output(name))
                && path
                    .extension()
                    .is_some_and(|ext| ext.to_string_lossy().eq_ignore_ascii_case(extension))
            {
                paths.push(path);
            }
        }
    }
    paths.sort();
    paths
}

fn marker_value<'a>(text: &'a str, name: &str) -> Option<&'a str> {
    text.lines()
        .filter_map(|line| line.trim_start().strip_prefix("//"))
        .filter_map(|line| line.trim_start().split_once(':'))
        .find_map(|(label, value)| (label.trim_end() == name).then_some(value.trim()))
}

fn marker(text: &str, name: &str) -> bool {
    text.lines()
        .filter_map(|line| line.trim_start().strip_prefix("//"))
        .filter_map(|line| line.trim_start().strip_prefix(name))
        .any(|rest| {
            rest.is_empty() || rest.starts_with(':') || rest.starts_with(char::is_whitespace)
        })
}

fn valid_file_component(name: &str) -> bool {
    !name.is_empty() && name != "." && name != ".." && !name.contains(['/', '\\', ':', '\0'])
}

pub fn is_step_source(path: &Path) -> bool {
    path.extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| {
            extension.eq_ignore_ascii_case("step") || extension.eq_ignore_ascii_case("stp")
        })
}

fn step_companion(wrapper: &Path, name: &str) -> Option<PathBuf> {
    (valid_file_component(name) && is_step_source(Path::new(name)))
        .then(|| wrapper.with_file_name(name))
}

static STAGING_ID: AtomicU64 = AtomicU64::new(0);

fn staging_path(final_path: &Path) -> PathBuf {
    let stem = final_path.file_stem().unwrap_or_default().to_string_lossy();
    let ext = final_path.extension().unwrap_or_default().to_string_lossy();
    let id = STAGING_ID.fetch_add(1, Ordering::Relaxed);
    final_path.with_file_name(format!(".{stem}.{}.{id}.{ext}", std::process::id()))
}

fn render_parts_parallel(
    backend: &str,
    project: &Path,
    jobs: Vec<(PathBuf, PathBuf, Vec<String>)>,
    requested_workers: usize,
) -> BTreeMap<PathBuf, Result<(Rendered, String), String>> {
    if jobs.is_empty() {
        return BTreeMap::new();
    }
    let workers = requested_workers.max(1).min(jobs.len());
    let mut results = Vec::with_capacity(jobs.len());
    if workers == 1 {
        for (source, destination, defines) in jobs {
            let result = render(backend, project, &source, &destination, &defines, false)
                .map_err(|error| error.to_string());
            results.push((source, result));
        }
    } else {
        let mut batches = (0..workers).map(|_| Vec::new()).collect::<Vec<_>>();
        for (index, job) in jobs.into_iter().enumerate() {
            batches[index % workers].push(job);
        }
        std::thread::scope(|scope| {
            let handles = batches
                .into_iter()
                .map(|batch| {
                    scope.spawn(move || {
                        batch
                            .into_iter()
                            .map(|(source, destination, defines)| {
                                let result = render(
                                    backend,
                                    project,
                                    &source,
                                    &destination,
                                    &defines,
                                    false,
                                )
                                .map_err(|error| error.to_string());
                                (source, result)
                            })
                            .collect::<Vec<_>>()
                    })
                })
                .collect::<Vec<_>>();
            for handle in handles {
                if let Ok(batch) = handle.join() {
                    results.extend(batch);
                }
            }
        });
    }
    results.into_iter().collect()
}

fn render(
    backend: &str,
    project: &Path,
    source: &Path,
    dest: &Path,
    defines: &[String],
    __rewrite_preflight: bool,
) -> io::Result<(Rendered, String)> {
    guard_build_path(project, dest)?;
    // User supplied validate defines apply to every render, including auxiliary source renders.
    let user_defines = user_validate_defines();
    let effective_defines = user_defines
        .iter()
        .cloned()
        .chain(defines.iter().cloned())
        .collect::<Vec<_>>();
    let defines = effective_defines.as_slice();
    let cache_enabled = env::var("SCAD_NO_CACHE").as_deref() != Ok("1");
    let cache_file = render_record(dest);
    guard_build_path(project, &cache_file)?;
    let cache_key = render_cache_key(project, source, backend, defines);
    if cache_key.is_none() {
        render_cache_debug(|| format!("uncacheable {}", source.display()));
    }
    if cache_enabled
        && let Some(key) = cache_key.as_deref()
        && render_record_matches(&cache_file, key, dest)
    {
        let saved_log = fs::read_to_string(cache_file.with_extension("log")).unwrap_or_default();
        return Ok((Rendered::Geometry, format!("\u{0}CACHE_HIT\n{saved_log}")));
    }
    if let Some(parent) = dest.parent() {
        fs::create_dir_all(parent)?;
    }
    let staged = staging_path(dest);
    let mut command = Command::new(crate::process::openscad());
    command
        .current_dir(project)
        .arg(format!("--backend={backend}"))
        .args([
            "--hardwarnings",
            "--check-parameters=true",
            "--check-parameter-ranges=true",
        ]);
    for define in defines {
        command.arg("-D").arg(define);
    }
    let output = crate::process::run_with_timeout(
        command.arg("-o").arg(&staged).arg(source),
        crate::process::render_timeout(),
    )
    .map_err(|error| match error {
        crate::process::RunError::Io(error) => error,
        crate::process::RunError::TimedOut => {
            io::Error::new(io::ErrorKind::TimedOut, crate::process::timeout_message())
        }
    })?;
    if output.truncated {
        let _ = fs::remove_file(&staged);
        return Err(io::Error::other(format!(
            "OpenSCAD output exceeded the {} byte capture limit; render is incomplete",
            crate::process::MAX_PROCESS_OUTPUT
        )));
    }
    let mut log = format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let empty = log
        .to_ascii_lowercase()
        .contains("top level object is empty");
    // OpenSCAD uses exit 1 for model/assertion errors. Other non-zero exits and
    // signals indicate an external renderer/tool failure.
    #[cfg(unix)]
    let signaled = {
        use std::os::unix::process::ExitStatusExt;
        output.status.signal().is_some()
    };
    #[cfg(not(unix))]
    let signaled = false;
    let tool_failure = signaled
        || output
            .status
            .code()
            .is_some_and(|code| code != 0 && code != 1);
    if tool_failure {
        log.insert_str(0, "\u{0}TOOL_FAILURE\n");
    }
    if !empty
        && output.status.success()
        && fs::metadata(&staged).is_ok_and(|meta| meta.is_file() && meta.len() > 0)
    {
        if let Err(error) = fs::rename(&staged, dest) {
            let _ = fs::remove_file(&staged);
            return Err(error);
        }
        // Store only if the inputs did not change while OpenSCAD ran (key recomputed after it).
        let inputs_unchanged =
            cache_key.is_some() && cache_key == render_cache_key(project, source, backend, defines);
        if cache_enabled
            && inputs_unchanged
            && let Some(key) = cache_key
            && write_render_record(&cache_file, &key, dest)
        {
            let _ = fs::write(cache_file.with_extension("log"), &log);
        }
        return Ok((Rendered::Geometry, log));
    }
    let _ = fs::remove_file(&staged);
    let _ = fs::remove_file(dest);
    let status = if empty {
        Rendered::Empty
    } else {
        Rendered::Failure
    };
    Ok((status, log))
}

pub(crate) fn guard_build_path(project: &Path, path: &Path) -> io::Result<()> {
    let project = project.canonicalize()?;
    let build = build_directory(&project);
    let absolute = if path.is_absolute() {
        path.to_path_buf()
    } else {
        project.join(path)
    };
    if absolute
        .components()
        .any(|component| matches!(component, std::path::Component::ParentDir))
    {
        return Err(io::Error::other("build path contains a '..' component"));
    }
    let mut cursor = absolute.as_path();
    loop {
        if fs::symlink_metadata(cursor).is_ok_and(|metadata| metadata.file_type().is_symlink()) {
            return Err(io::Error::other("build path contains a symlink"));
        }
        if cursor.canonicalize().is_ok_and(|path| path == project) {
            break;
        }
        cursor = cursor
            .parent()
            .ok_or_else(|| io::Error::other("build path is outside the project root"))?;
    }
    let resolved_build = build.canonicalize().or_else(|_| {
        let mut existing = build.as_path();
        while !existing.exists() {
            existing = existing
                .parent()
                .ok_or_else(|| io::Error::other("invalid build path"))?;
        }
        existing.canonicalize()
    })?;
    if !resolved_build.starts_with(&project) {
        return Err(io::Error::other(
            "build path resolves outside the project root",
        ));
    }
    Ok(())
}

/// Render one part exactly as `assembly()` positions it, into the caller's scratch directory.
pub(crate) fn render_positioned_part(
    project: &Path,
    part: &str,
    parameter: &str,
    value: f64,
    destination: &Path,
) -> bool {
    let assembly = project.join("assembly.scad");
    let source = if assembly.is_file() {
        assembly
    } else {
        project.join("parts").join(format!("{part}.scad"))
    };
    if !source.is_file() {
        return false;
    }
    let defines = if source.file_name().is_some_and(|n| n == "assembly.scad") {
        vec![
            "MODE=\"part\"".to_owned(),
            format!("PART=\"{part}\""),
            format!("{parameter}={value:.12}"),
        ]
    } else {
        vec![format!("{parameter}={value:.12}")]
    };
    let backend = env_string("BACKEND", "Manifold");
    matches!(
        render(&backend, project, &source, destination, &defines, false),
        Ok((Rendered::Geometry, _))
    )
}

/// `include <f>` / `use <f>` anywhere on a line: OpenSCAD reads them after code too, so a line-start
/// match missed dependencies. A match in a comment that names no file only turns caching off.
/// Not `\b`: `h = 1.0include <f>` is an include too (a digit before the keyword).
const SCAD_DEPENDENCY: &str = r"(?:^|[^A-Za-z_$])(?:include|use)\s*<([^>]+)>";

/// Render cache record of `dest`: `.cache/<file name>` beside it, holding the cache key and the
/// SHA-256 of the mesh, so a replaced or truncated mesh is never reused.
pub(crate) fn render_record(dest: &Path) -> PathBuf {
    dest.parent()
        .unwrap_or(Path::new("."))
        .join(".cache")
        .join(dest.file_name().unwrap_or_default())
}

pub(crate) fn render_record_matches(record: &Path, key: &str, dest: &Path) -> bool {
    let Ok(saved) = fs::read_to_string(record) else {
        return false;
    };
    let Ok(value) = serde_json::from_str::<Value>(&saved) else {
        return false;
    };
    crate::receipt_sign::verify_value(&value)
        && value["key"].as_str() == Some(key)
        && fs::read(dest).is_ok_and(|bytes| {
            !bytes.is_empty()
                && value["mesh_hash"].as_str()
                    == Some(format!("{:x}", Sha256::digest(bytes)).as_str())
        })
}

pub(crate) fn write_render_record(record: &Path, key: &str, dest: &Path) -> bool {
    if let Some(parent) = record.parent() {
        let _ = fs::create_dir_all(parent);
    }
    fs::read(dest).is_ok_and(|bytes| {
        let mut value = json!({"key": key, "mesh_hash": format!("{:x}", Sha256::digest(bytes))});
        crate::receipt_sign::sign_value(&mut value, true)
            && serde_json::to_vec(&value)
                .is_ok_and(|serialized| fs::write(record, serialized).is_ok())
    })
}

pub(crate) fn render_cache_key(
    project: &Path,
    source: &Path,
    backend: &str,
    defines: &[String],
) -> Option<String> {
    render_cache_key_for_version(project, source, backend, defines, openscad_identity()?)
}

/// `--version` output plus the SHA-256 of the binary, so a different OpenSCAD at the same path
/// misses the caches even when it prints the same version. Computed once per process.
/// shortcut: hashes only the executable file, not the libraries it loads; hash those if a
/// library-only OpenSCAD update ever keeps both the version and the executable.
fn openscad_identity() -> Option<&'static [u8]> {
    static IDENTITY: std::sync::OnceLock<Option<Vec<u8>>> = std::sync::OnceLock::new();
    IDENTITY
        .get_or_init(|| {
            let exe = crate::process::openscad();
            let version = crate::process::run_with_timeout(
                Command::new(&exe).arg("--version"),
                crate::process::render_timeout(),
            )
            .ok()
            .filter(|output| output.status.success())?;
            let binary = fs::canonicalize(&exe)
                .and_then(fs::read)
                .unwrap_or_default();
            Some(
                [
                    version.stdout,
                    version.stderr,
                    Sha256::digest(binary).to_vec(),
                ]
                .concat(),
            )
        })
        .as_deref()
}

fn render_cache_key_for_version(
    project: &Path,
    source: &Path,
    backend: &str,
    defines: &[String],
    version: &[u8],
) -> Option<String> {
    // Same search order OpenSCAD uses: OPENSCADPATH, then the user and system library folders.
    let library_paths = crate::env_gate::library_roots(
        env::var_os("OPENSCADPATH").as_deref(),
        env::var_os("HOME").as_deref(),
    );
    render_cache_key_for_version_with_library_paths(
        project,
        source,
        backend,
        defines,
        version,
        &library_paths,
    )
}

/// Hashes `path` and the files it includes or uses (resolved locally, then in `library_paths`),
/// as length-prefixed path plus bytes, collecting their texts. None when a file cannot be read or
/// resolved.
fn scad_closure(
    path: &Path,
    library_paths: &[PathBuf],
    seen: &mut BTreeSet<PathBuf>,
    hash: &mut Sha256,
    texts: &mut Vec<(PathBuf, String)>,
) -> Option<()> {
    scad_closure_with_roles(
        path,
        true,
        false,
        library_paths,
        seen,
        hash,
        texts,
        &mut BTreeSet::new(),
        &mut BTreeSet::new(),
    )
}

/// `scad_closure` that also records which files OpenSCAD executes the top level of
/// (`include` from an executed file) and which are reached through `use`.
#[allow(clippy::too_many_arguments)]
fn scad_closure_with_roles(
    path: &Path,
    execute_top_level: bool,
    used_context: bool,
    library_paths: &[PathBuf],
    seen: &mut BTreeSet<PathBuf>,
    hash: &mut Sha256,
    texts: &mut Vec<(PathBuf, String)>,
    executed_top_level: &mut BTreeSet<PathBuf>,
    used_top_level: &mut BTreeSet<PathBuf>,
) -> Option<()> {
    // Resolve children from the lexical path: OpenSCAD does this for symlinked sources.
    let lexical_path = path.to_path_buf();
    let canonical_path = fs::canonicalize(path).ok()?;
    let newly_executed = execute_top_level && executed_top_level.insert(canonical_path.clone());
    let newly_used = used_context && used_top_level.insert(canonical_path.clone());
    let first_visit = seen.insert(canonical_path.clone());
    // A file first reached by `use` and later by `include` must be walked again, so that
    // the files it includes are marked as executed too (hashed only once).
    if !first_visit && !newly_executed && !newly_used {
        return Some(());
    }
    let bytes = fs::read(&lexical_path).ok()?;
    let text = String::from_utf8_lossy(&bytes).into_owned();
    if first_visit {
        texts.push((canonical_path.clone(), text.clone()));
        let path_bytes = canonical_path.to_string_lossy();
        if env::var("SCAD_DEBUG_RENDER_CACHE").as_deref() == Ok("1") {
            eprintln!(
                "RENDER_CACHE_INPUT {} {:x}",
                path_bytes,
                Sha256::digest(&bytes)
            );
        }
        hash.update((path_bytes.len() as u64).to_le_bytes());
        hash.update(path_bytes.as_bytes());
        hash.update((bytes.len() as u64).to_le_bytes());
        hash.update(&bytes);
    }
    let include = Regex::new(r"(?:^|[^A-Za-z_$])(include|use)\s*<([^>]+)>").ok()?;
    for capture in include.captures_iter(&text) {
        let relative = Path::new(capture.get(2)?.as_str());
        let local = lexical_path.parent()?.join(relative);
        let child = if local.is_file() {
            local
        } else {
            library_paths
                .iter()
                .map(|root| root.join(relative))
                .find(|candidate| candidate.is_file())?
        };
        scad_closure_with_roles(
            &child,
            execute_top_level && capture.get(1)?.as_str() == "include",
            used_context || capture.get(1)?.as_str() == "use",
            library_paths,
            seen,
            hash,
            texts,
            executed_top_level,
            used_top_level,
        )?;
    }
    Some(())
}

fn render_cache_key_for_version_with_library_paths(
    project: &Path,
    source: &Path,
    backend: &str,
    defines: &[String],
    version: &[u8],
    library_paths: &[PathBuf],
) -> Option<String> {
    let mut hash = Sha256::new();
    let mut texts = Vec::new();
    let mut executed_top_level = BTreeSet::new();
    let mut used_top_level = BTreeSet::new();
    scad_closure_with_roles(
        source,
        true,
        false,
        library_paths,
        &mut BTreeSet::new(),
        &mut hash,
        &mut texts,
        &mut executed_top_level,
        &mut used_top_level,
    )?;
    let dynamic_result = reachable_dynamic_input_with_use_assignments(
        &texts,
        library_paths,
        &executed_top_level,
        &used_top_level,
    );
    let dynamic = dynamic_result?;
    let define_files = defines
        .iter()
        .map(|define| (PathBuf::from("<define>"), define.clone()))
        .collect::<Vec<_>>();
    let define_roots = define_files.iter().map(|(path, _)| path.clone()).collect();
    let define_dynamic =
        reachable_dynamic_input_with_top_level(&define_files, library_paths, &define_roots)?;
    if dynamic || define_dynamic {
        return None;
    }
    hash.update(backend.as_bytes());
    for define in defines {
        // length prefix: ["W=1", "0"] and ["W=10"] must not share a key
        hash.update((define.len() as u64).to_le_bytes());
        hash.update(define.as_bytes());
    }
    for name in [
        "OPENSCAD_VERSION",
        "OPENSCAD",
        "OPENSCADPATH",
        "OPENSCAD_FONT_PATH",
    ] {
        hash.update(name.as_bytes());
        hash.update(env::var(name).unwrap_or_default().as_bytes());
    }
    hash.update(version);
    let _ = project;
    Some(format!("{:x}", hash.finalize()))
}

fn verdict_cache_key(name: &str, stl: &Path, source: &Path) -> Option<String> {
    verdict_cache_key_for_identity(name, stl, source, crate::build_identity()?)
}

/// Per-part verdict key: checker name, STL bytes, the SCAD include closure, every other file the
/// checker reads, the OpenSCAD identity and the checker build. Every field is length-prefixed.
fn verdict_cache_key_for_identity(
    name: &str,
    stl: &Path,
    source: &Path,
    identity: &str,
) -> Option<String> {
    fn field(hash: &mut Sha256, bytes: &[u8]) {
        hash.update((bytes.len() as u64).to_le_bytes());
        hash.update(bytes);
    }
    let mut hash = Sha256::new();
    field(&mut hash, name.as_bytes());
    field(&mut hash, &fs::read(stl).ok()?);
    fn source_hash(path: &Path, seen: &mut BTreeSet<PathBuf>, hash: &mut Sha256) -> Option<()> {
        let canonical = fs::canonicalize(path).ok()?;
        if !seen.insert(canonical.clone()) {
            return Some(());
        }
        let bytes = fs::read(&canonical).ok()?;
        field(hash, canonical.to_string_lossy().as_bytes());
        field(hash, &bytes);
        let text = String::from_utf8_lossy(&bytes);
        let re = Regex::new(SCAD_DEPENDENCY).ok()?;
        for capture in re.captures_iter(&text) {
            source_hash(
                &canonical.parent()?.join(capture.get(1)?.as_str()),
                seen,
                hash,
            )?;
        }
        Some(())
    }
    source_hash(source, &mut BTreeSet::new(), &mut hash)?;
    // Files a per-part checker reads beyond the STL and the SCAD include closure (bytes or absence):
    //   check_silhouette: each `// SILHOUETTE:` reference image, resolved as the checker does;
    //   check_sensitivity: every *.scad beside the part (dependent parts of a FAIL record);
    //   check_connectivity, check_dimensions, check_features, check_topology, check_proportions: none.
    let extra = match name {
        "check_silhouette" => check_silhouette::reference_paths(source),
        "check_sensitivity" => files(source.parent()?, "scad"),
        _ => Vec::new(),
    };
    field(&mut hash, &(extra.len() as u64).to_le_bytes());
    for path in extra {
        field(&mut hash, path.to_string_lossy().as_bytes());
        match fs::read(&path) {
            Ok(bytes) => {
                field(&mut hash, b"present");
                field(&mut hash, &bytes);
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => field(&mut hash, b"absent"),
            Err(_) => return None,
        }
    }
    // check_sensitivity and others render with OpenSCAD themselves
    field(&mut hash, openscad_identity().unwrap_or_default());
    field(&mut hash, identity.as_bytes());
    Some(format!("{:x}", hash.finalize()))
}

/// The BOSL2 that the motion sweep's OpenSCAD runs resolve (#109 item 4): `BOSL2/std.scad` and
/// `BOSL2/gears.scad` with every file they include, found as OpenSCAD searches (OPENSCADPATH, then
/// the library folders), plus OPENSCADPATH itself. None when BOSL2 is not found: no cache key.
fn bosl2_identity() -> Option<String> {
    let search = env::var_os("OPENSCADPATH");
    let library_paths =
        crate::env_gate::library_roots(search.as_deref(), env::var_os("HOME").as_deref());
    bosl2_identity_in(
        &library_paths,
        &search.unwrap_or_default().to_string_lossy(),
    )
}

fn bosl2_identity_in(library_paths: &[PathBuf], openscadpath: &str) -> Option<String> {
    let mut hash = Sha256::new();
    let mut seen = BTreeSet::new();
    for file in ["BOSL2/std.scad", "BOSL2/gears.scad"] {
        let path = library_paths
            .iter()
            .map(|root| root.join(file))
            .find(|path| path.is_file())?;
        scad_closure(&path, library_paths, &mut seen, &mut hash, &mut Vec::new())?;
    }
    hash.update((openscadpath.len() as u64).to_le_bytes());
    hash.update(openscadpath.as_bytes());
    Some(format!("{:x}", hash.finalize()))
}

fn assembly_cache_mesh_inputs(build: &Path, positioned: &[PathBuf]) -> Vec<PathBuf> {
    let mut paths = positioned.to_vec();
    // Both contact_geometry and assembly_sequence inspect build/*.stl to determine which
    // declared parts have already been built, in addition to the positioned meshes.
    paths.extend(
        fs::read_dir(build)
            .into_iter()
            .flatten()
            .flatten()
            .map(|entry| entry.path())
            .filter(|path| path.extension().is_some_and(|ext| ext == "stl")),
    );
    paths.sort();
    paths.dedup();
    paths
}

fn assembly_verdict_cache_key(
    name: &str,
    stls: &[PathBuf],
    inputs: &[PathBuf],
    knobs: &[(&str, String)],
) -> Option<String> {
    assembly_verdict_cache_key_for_version(name, stls, inputs, knobs, crate::build_identity()?)
}

/// Only settled verdicts are cached (#109 items 3, 8): never Usage, Inconclusive or Degraded, and
/// never an outcome with a step left unchecked because OpenSCAD timed out (a motion sweep FAIL
/// with a "NOT CHECKED: ... (OpenSCAD timed out)" note), since a rerun may complete that step.
fn cacheable_outcome(outcome: &Outcome) -> bool {
    matches!(
        outcome.verdict,
        Verdict::Pass(_) | Verdict::Done | Verdict::Fail | Verdict::NotApplicable(_)
    ) && !outcome
        .lines
        .iter()
        .chain(&outcome.stderr_lines)
        .any(|line| line.contains("timed out"))
}

fn assembly_verdict_cache_key_for_version(
    name: &str,
    stls: &[PathBuf],
    inputs: &[PathBuf],
    knobs: &[(&str, String)],
    version: &str,
) -> Option<String> {
    let mut hash = Sha256::new();
    hash.update(name.as_bytes());
    fn hash_files(paths: &[PathBuf], hash: &mut Sha256) -> Option<()> {
        let mut paths = paths.to_vec();
        paths.sort();
        paths.dedup();
        hash.update((paths.len() as u64).to_le_bytes());
        for path in paths {
            let name = path.to_string_lossy();
            hash.update((name.len() as u64).to_le_bytes());
            hash.update(name.as_bytes());
            if path.exists() {
                let bytes = fs::read(&path).ok()?;
                hash.update(b"present");
                hash.update((bytes.len() as u64).to_le_bytes());
                hash.update(bytes);
            } else {
                // Optional declarations (e.g. assembly.json or attachments.json) are read
                // as absent by these checkers. Their absence is a real input state; if one
                // later appears the key changes. Required STL inputs are separately hashed
                // below and still make the whole key unavailable when missing.
                hash.update(b"absent");
            }
        }
        Some(())
    }
    // Assembly checks read positioned STL meshes and declaration/source files. Specifically:
    // collisions reads joints.json; contact_geometry reads joints.json, attachments.json,
    // behavior.json and printable part SCAD markers; assembly_sequence reads assembly.json;
    // motion_sweep reads joints.json (including motions, step/range, drivers and contacts).
    // The caller supplies these per checker; root build STLs are also supplied where the
    // checker's built-part discovery reads them.
    if stls.iter().any(|path| !path.is_file()) {
        return None;
    }
    hash.update(b"positioned-stls");
    hash_files(stls, &mut hash)?;
    hash.update(b"declarations-and-source-inputs");
    hash_files(inputs, &mut hash)?;
    let mut knobs = knobs.to_vec();
    knobs.sort_by(|left, right| left.0.cmp(right.0));
    for (name, value) in knobs {
        hash.update((name.len() as u64).to_le_bytes());
        hash.update(name.as_bytes());
        hash.update((value.len() as u64).to_le_bytes());
        hash.update(value.as_bytes());
    }
    hash.update((version.len() as u64).to_le_bytes());
    hash.update(version.as_bytes());
    Some(format!("{:x}", hash.finalize()))
}

fn outcome_to_json(outcome: &Outcome) -> Value {
    let verdict = match &outcome.verdict {
        Verdict::Pass(count) => json!(["passed", count.get().to_string()]),
        Verdict::Done => json!(["done", ""]),
        Verdict::Fail => json!(["fail", ""]),
        Verdict::Degraded(v) => json!(["degraded", v]),
        Verdict::Inconclusive(v) => json!(["inconclusive", v]),
        Verdict::NotApplicable(v) => json!(["not_applicable", v]),
        Verdict::Usage(v) => json!(["usage", v]),
    };
    json!({"verdict": verdict, "lines": outcome.lines, "stderr": outcome.stderr_lines, "json": outcome.json})
}

fn outcome_from_json(value: Option<&Value>) -> Option<Outcome> {
    let value = value?;
    let parts = value.get("verdict")?.as_array()?;
    let kind = parts.first()?.as_str()?;
    let detail = parts.get(1)?.as_str()?.to_owned();
    let verdict = match kind {
        "passed" => Verdict::Pass(scad_core::Checked::new(detail.parse().ok()?)?),
        "done" if detail.is_empty() => Verdict::Done,
        "fail" => Verdict::Fail,
        "degraded" => Verdict::Degraded(detail),
        "inconclusive" => Verdict::Inconclusive(detail),
        "not_applicable" => Verdict::NotApplicable(detail),
        "usage" => Verdict::Usage(detail),
        _ => return None,
    };
    Some(Outcome {
        verdict,
        lines: value
            .get("lines")?
            .as_array()?
            .iter()
            .map(|line| line.as_str().map(str::to_owned))
            .collect::<Option<Vec<_>>>()?,
        stderr_lines: value
            .get("stderr")?
            .as_array()?
            .iter()
            .map(|line| line.as_str().map(str::to_owned))
            .collect::<Option<Vec<_>>>()?,
        json: match value.get("json")? {
            Value::Null => None,
            other => Some(other.clone()),
        },
    })
}

#[cfg(test)]
fn has_dynamic_render_input(text: &str) -> bool {
    ["rands", "text", "textmetrics", "import", "surface"]
        .iter()
        .any(|name| Regex::new(&format!(r"\b{name}\s*\(")).is_ok_and(|regex| regex.is_match(text)))
}

// Returns true when dynamic input is reachable from project-owned top-level code.
// Parsing is deliberately conservative: malformed declarations or unbalanced braces disable caching.
#[cfg(test)]
fn reachable_dynamic_input(files: &[(PathBuf, String)], library_paths: &[PathBuf]) -> Option<bool> {
    let top_level = files.iter().map(|(path, _)| path.clone()).collect();
    reachable_dynamic_input_with_top_level(files, library_paths, &top_level)
}

fn reachable_dynamic_input_with_top_level(
    files: &[(PathBuf, String)],
    library_paths: &[PathBuf],
    top_level_files: &BTreeSet<PathBuf>,
) -> Option<bool> {
    reachable_dynamic_input_with_use_assignments(
        files,
        library_paths,
        top_level_files,
        &BTreeSet::new(),
    )
}

fn reachable_dynamic_input_with_use_assignments(
    files: &[(PathBuf, String)],
    library_paths: &[PathBuf],
    top_level_files: &BTreeSet<PathBuf>,
    used_files: &BTreeSet<PathBuf>,
) -> Option<bool> {
    use std::collections::HashMap;
    use std::sync::{LazyLock, Mutex};
    // One validate renders several parts over the same library closure; analyse each closure once.
    static MEMO: LazyLock<Mutex<HashMap<String, Option<bool>>>> = LazyLock::new(Default::default);
    let mut key = Sha256::new();
    for (path, text) in files {
        key.update(path.to_string_lossy().as_bytes());
        key.update((text.len() as u64).to_le_bytes());
        key.update(text.as_bytes());
        key.update([u8::from(top_level_files.contains(path))]);
        key.update([u8::from(used_files.contains(path))]);
    }
    let key = format!("{:x}", key.finalize());
    if let Some(hit) = MEMO.lock().ok().and_then(|memo| memo.get(&key).copied()) {
        return hit;
    }
    let result =
        reachable_dynamic_input_uncached(files, library_paths, top_level_files, used_files);
    if let Ok(mut memo) = MEMO.lock() {
        memo.insert(key, result);
    }
    result
}

/// `SCAD_DEBUG_RENDER_CACHE=1`: say why a render key is missing (`RENDER_CACHE_WHY <reason>`).
fn render_cache_debug(message: impl FnOnce() -> String) {
    if env::var("SCAD_DEBUG_RENDER_CACHE").as_deref() == Ok("1") {
        eprintln!("RENDER_CACHE_WHY {}", message());
    }
}

fn reachable_dynamic_input_uncached(
    files: &[(PathBuf, String)],
    _library_paths: &[PathBuf],
    top_level_files: &BTreeSet<PathBuf>,
    used_files: &BTreeSet<PathBuf>,
) -> Option<bool> {
    let mut definitions = std::collections::BTreeMap::<String, Vec<(String, String)>>::new();
    let mut roots = Vec::new();
    for (path, text) in files {
        let parsed = strip_scad_comments_and_strings(text)
            .and_then(|clean| split_scad_definitions_with_args(&clean));
        let Some((top, defs)) = parsed else {
            render_cache_debug(|| format!("unparseable {}", path.display()));
            return None;
        };
        // `include` executes library top-level code; `use` imports definitions only.
        if top_level_files.contains(path) {
            roots.push(top);
        } else if used_files.contains(path) {
            let assignments = used_file_top_level_assignments(&top)?;
            if !assignments.is_empty() {
                roots.push(assignments);
            }
        }
        for (name, arguments, body) in defs {
            // Same name in several files: inspect every overload/body conservatively.
            definitions
                .entry(name)
                .or_default()
                .push((arguments.clone(), format!("{arguments};\n{body}")));
        }
    }
    let mut pending = roots
        .into_iter()
        .map(|code| (code, std::collections::BTreeMap::new()))
        .collect::<Vec<_>>();
    let mut visited = BTreeSet::new();
    while let Some((code, environment)) = pending.pop() {
        let is_dynamic = dynamic_primitive_with_environment(&code, &environment)?;
        if is_dynamic {
            render_cache_debug(|| {
                format!(
                    "dynamic primitive in {}",
                    code.trim().chars().take(120).collect::<String>()
                )
            });
            return Some(true);
        }
        let call_sites = scad_call_sites(&code)?;
        // Let-bound function literals can call each other (`f = function(u) q(u)` beside
        // `q = function(u) ...`) and be passed on as arguments, so each body carries its
        // siblings' definitions (a closure) and is bound like a value.
        let mut local_functions = scad_local_function_values(&code)?;
        let siblings = local_functions
            .iter()
            .map(|(name, body)| format!(", {name} = function() {body}"))
            .collect::<String>();
        for body in local_functions.values_mut() {
            body.push(';');
            body.push_str(&siblings);
        }
        let mut environment = environment;
        for (name, body) in &local_functions {
            environment.insert(name.clone(), format!("__SCAD_FUNCTION_BODY__{body}"));
        }
        for (call, arguments, _call_start) in call_sites {
            if call == "function" {
                continue;
            }
            if guarded_undefined_function_call(&code, _call_start, &call, &arguments, &environment)?
            {
                continue;
            }
            // Predicate guards can be shadowed, reassigned, or combined with other conditions.
            // Keep their branches reachable instead of inferring a value from a partial parse.
            if is_scad_builtin(&call) && !definitions.contains_key(&call) {
                continue;
            }
            if let Some(function_body) = local_functions.get(&call) {
                let mut next_environment = environment.clone();
                next_environment.insert(
                    call.clone(),
                    format!("__SCAD_FUNCTION_BODY__{function_body}"),
                );
                if visited.insert((format!("__local_{call}"), next_environment.clone())) {
                    pending.push((function_body.clone(), next_environment));
                }
            }
            let mut target = call.as_str();
            let mut resolved_literal = local_functions.contains_key(&call);
            if let Some(value) = environment.get(&call) {
                if let Some(function_body) = value.strip_prefix("__SCAD_FUNCTION_BODY__")
                    && visited.insert((format!("__local_{call}"), environment.clone()))
                {
                    pending.push((function_body.to_owned(), environment.clone()));
                }
                resolved_literal = value.starts_with("__SCAD_FUNCTION_BODY__");
                if let Some(function_name) = value.strip_prefix("__SCAD_FUNCTION_NAME__") {
                    target = function_name;
                } else if !value.starts_with("__SCAD_FUNCTION_BODY__")
                    && !definitions.contains_key(&call)
                {
                    // A formal parameter invocation with no statically resolved function value
                    // may call any function in the closure.
                    render_cache_debug(|| {
                        format!("call through unresolved function value {call}()")
                    });
                    return Some(true);
                }
            }
            let Some(overloads) = definitions.get(target) else {
                if !resolved_literal && !is_scad_builtin(target) {
                    render_cache_debug(|| format!("unresolved call {target}()"));
                    return Some(true);
                }
                continue;
            };
            for (parameters, body) in overloads {
                let next_environment = bind_scad_arguments(parameters, &arguments, &environment);
                let state = (target.to_owned(), next_environment.clone());
                if visited.insert(state) {
                    pending.push((body.clone(), next_environment));
                }
            }
        }
    }
    Some(false)
}

fn used_file_top_level_assignments(top: &str) -> Option<String> {
    let dependencies = Regex::new(r"(?:include|use)\s*<[^>]+>").ok()?;
    let text = dependencies.replace_all(top, " ");
    let assignment = Regex::new(r"^\s*\$?[A-Za-z_]\w*\s*=(?:[^=]|$)").ok()?;
    let mut out = String::new();
    let mut start = 0;
    while start < text.len() {
        if text[start..].trim().is_empty() {
            break;
        }
        let end = find_scad_statement_end(&text, start)?;
        let statement = &text[start..end];
        if !statement.trim().is_empty() && assignment.is_match(statement) {
            out.push_str(statement);
            out.push(';');
        }
        start = end + 1;
    }
    Some(out)
}

fn bind_scad_arguments(
    parameters: &str,
    arguments: &str,
    caller: &std::collections::BTreeMap<String, String>,
) -> std::collections::BTreeMap<String, String> {
    let mut bound = std::collections::BTreeMap::new();
    let params = top_level_args(parameters);
    let args = top_level_args(arguments);
    for parameter in &params {
        let (name, value) = named_scad_argument(parameter)
            .map(|(name, default)| {
                let value = if default.trim() == name {
                    "__SCAD_UNKNOWN__".to_owned()
                } else {
                    resolve_scad_value(default.trim(), caller)
                };
                (name, value)
            })
            .unwrap_or_else(|| (parameter.trim(), "__SCAD_UNDEF__".to_owned()));
        bound.insert(name.to_owned(), value);
    }
    let mut positional = 0;
    for argument in args {
        if let Some((name, value)) = named_scad_argument(argument) {
            bound.insert(
                name.trim().to_owned(),
                resolve_scad_value(value.trim(), caller),
            );
        } else if let Some(parameter) = params.get(positional) {
            let name = named_scad_argument(parameter).map_or(parameter.trim(), |(name, _)| name);
            bound.insert(name.to_owned(), resolve_scad_value(argument, caller));
            positional += 1;
        }
    }
    bound.retain(|name, value| {
        matches!(
            name.as_str(),
            "style" | "texture" | "func" | "fn" | "f" | "callback" | "predicate"
        ) || value.starts_with("__SCAD_FUNCTION_BODY__")
    });
    bound
}

fn named_scad_argument(argument: &str) -> Option<(&str, &str)> {
    let eq = argument.find('=')?;
    if argument.as_bytes().get(eq + 1) == Some(&b'=')
        || (eq > 0 && matches!(argument.as_bytes()[eq - 1], b'=' | b'<' | b'>' | b'!'))
    {
        return None;
    }
    let name = argument[..eq].trim();
    Regex::new(r"^\$?[A-Za-z_]\w*$")
        .ok()?
        .is_match(name)
        .then_some((name, &argument[eq + 1..]))
}

fn guarded_undefined_function_call(
    code: &str,
    call_start: usize,
    call_name: &str,
    arguments: &str,
    environment: &std::collections::BTreeMap<String, String>,
) -> Option<bool> {
    let args = top_level_args(arguments);
    let parameter = args.get(1).map_or(call_name, |arg| arg.trim());
    if environment.get(parameter).map(String::as_str) != Some("__SCAD_UNDEF__") {
        return Some(false);
    }
    let prefix = &code[..call_start];
    let guard = Regex::new(&format!(
        r"\b(is_func|is_def|is_undef)\s*\(\s*{}\s*\)\s*\?",
        regex::escape(parameter)
    ))
    .ok()?;
    let Some(captures) = guard.captures_iter(prefix).last() else {
        return Some(false);
    };
    let predicate = captures.get(1)?.as_str();
    let guard_end = captures.get(0)?.end();
    let before_guard = prefix[..captures.get(0)?.start()].trim_end();
    if before_guard.ends_with("||") || before_guard.ends_with("&&") || before_guard.ends_with('!') {
        return Some(false);
    }
    let in_false_arm = prefix[guard_end..].contains(':');
    if (predicate == "is_undef") != in_false_arm {
        return Some(false);
    }
    let body = code.split_once(';').map_or(code, |(_, body)| body);
    let reassigned = Regex::new(&format!(r"\b{}\s*=(?:[^=]|$)", regex::escape(parameter))).ok()?;
    let safe = !reassigned.is_match(body);
    Some(safe)
}

fn resolve_scad_value(
    value: &str,
    environment: &std::collections::BTreeMap<String, String>,
) -> String {
    let value = value.trim();
    if let Some(body) = scad_function_literal_body(value) {
        return format!("__SCAD_FUNCTION_BODY__{body}");
    }
    if value == "undef" {
        return "__SCAD_UNDEF__".to_owned();
    }
    environment.get(value).cloned().unwrap_or_else(|| {
        if value.starts_with("__SCAD_STRING_")
            || value.parse::<f64>().is_ok()
            || matches!(value, "true" | "false" | "undef")
        {
            value.to_owned()
        } else if Regex::new(r"^[A-Za-z_][A-Za-z0-9_]*$")
            .is_ok_and(|identifier| identifier.is_match(value))
        {
            format!("__SCAD_FUNCTION_NAME__{value}")
        } else {
            "__SCAD_UNKNOWN__".to_owned()
        }
    })
}

fn scad_function_literal_body(value: &str) -> Option<&str> {
    let value = value.strip_prefix("function")?.trim_start();
    if !value.starts_with('(') {
        return None;
    }
    let close = matching_delimiter(value, 0, b'(', b')')?;
    let body = value[close + 1..].trim_start();
    (!body.is_empty()).then_some(body)
}

fn scad_local_function_values(text: &str) -> Option<std::collections::BTreeMap<String, String>> {
    let re = Regex::new(r"\b([A-Za-z_][A-Za-z0-9_]*)\s*=\s*[^,\n]*?function\s*\(").ok()?;
    let mut values = std::collections::BTreeMap::new();
    for capture in re.captures_iter(text) {
        let full = capture.get(0)?;
        let name = capture.get(1)?.as_str();
        let open = full.end() - 1;
        let close = matching_delimiter(text, open, b'(', b')')?;
        let body_start = close + 1;
        let body_end = find_scad_expression_end(text, body_start)?;
        let body = text[body_start..body_end].trim();
        // Two literals bound to one name: keep both bodies so neither can hide a call.
        values
            .entry(name.to_owned())
            .and_modify(|bodies: &mut String| {
                bodies.push_str(";\n");
                bodies.push_str(body);
            })
            .or_insert_with(|| body.to_owned());
    }
    Some(values)
}

fn find_scad_expression_end(text: &str, start: usize) -> Option<usize> {
    let mut parens = 0usize;
    let mut brackets = 0usize;
    let mut braces = 0usize;
    for (index, byte) in text.bytes().enumerate().skip(start) {
        match byte {
            b'(' => parens += 1,
            b')' if parens == 0 && brackets == 0 && braces == 0 => return Some(index),
            b')' => parens = parens.checked_sub(1)?,
            b'[' => brackets += 1,
            b']' => brackets = brackets.checked_sub(1)?,
            b'{' => braces += 1,
            b'}' if parens == 0 && brackets == 0 && braces == 0 => return Some(index),
            b'}' => braces = braces.checked_sub(1)?,
            b',' if parens == 0 && brackets == 0 && braces == 0 => return Some(index),
            _ => {}
        }
    }
    Some(text.len())
}

fn dynamic_primitive_with_environment(
    text: &str,
    environment: &std::collections::BTreeMap<String, String>,
) -> Option<bool> {
    if SCAD_DYNAMIC.is_match(text) {
        return Some(true);
    }
    let random_style_guard =
        Regex::new(r"\bstyle\s*==\s*(__SCAD_STRING_72616e646f6d__)\s*&&\s*$").ok()?;
    let style_reassign = Regex::new(
        r"(?:^|[;{}])\s*(?:let\s*\([^)]*\bstyle\s*=|for\s*\(\s*style\s*=|\$?style\s*=(?:[^=]|$))",
    )
    .ok()?;
    for matched in SCAD_RANDS.find_iter(text) {
        let open = matched.end() - 1;
        let close = matching_delimiter(text, open, b'(', b')')?;
        let parts = top_level_args(&text[open + 1..close]);
        // A numeric literal only: Rust also parses `inf`/`nan`, which are SCAD variable names.
        let literal = |value: &str| {
            let value = value.trim();
            value.parse::<f64>().is_ok()
                && value
                    .bytes()
                    .all(|b| b.is_ascii_digit() || b".eE+-".contains(&b))
        };
        let seeded = parts.get(3).is_some_and(|seed| literal(seed));
        if seeded {
            continue;
        }
        let prefix = &text[..matched.start()];
        // Definition parameter defaults are prepended to the body for dynamic-call analysis;
        // they are declarations, not assignments that mutate the guarded value.
        let body = text.split_once('\n').map_or(text, |(_, body)| body);
        let style_reassigned = style_reassign.is_match(body);
        let guarded_random = !style_reassigned
            && random_style_guard.find(prefix).is_some_and(|matched| {
                matched.start() == 0
                    || !matches!(prefix.as_bytes()[matched.start() - 1], b'$' | b'_')
            });
        if guarded_random
            && environment.get("style").is_some_and(|value| {
                value.starts_with("__SCAD_STRING_") && value != "__SCAD_STRING_72616e646f6d__"
            })
        {
            continue;
        }
        return Some(true);
    }
    Some(false)
}

fn is_scad_builtin(name: &str) -> bool {
    matches!(
        name,
        "abs"
            | "acos"
            | "asin"
            | "assert"
            | "atan"
            | "atan2"
            | "children"
            | "chr"
            | "circle"
            | "color"
            | "concat"
            | "cos"
            | "cross"
            | "cube"
            | "cylinder"
            | "difference"
            | "echo"
            | "else"
            | "exp"
            | "for"
            | "function"
            | "group"
            | "if"
            | "import"
            | "intersection"
            | "intersection_for"
            | "is_bool"
            | "is_function"
            | "is_func"
            | "is_def"
            | "is_list"
            | "is_num"
            | "is_string"
            | "is_undef"
            | "len"
            | "let"
            | "linear_extrude"
            | "ln"
            | "log"
            | "lookup"
            | "max"
            | "min"
            | "mirror"
            | "module"
            | "multmatrix"
            | "minkowski"
            | "norm"
            | "offset"
            | "ord"
            | "parent_module"
            | "polygon"
            | "polyhedron"
            | "pow"
            | "projection"
            | "rands"
            | "render"
            | "resize"
            | "rotate"
            | "rotate_extrude"
            | "round"
            | "scale"
            | "search"
            | "sign"
            | "sin"
            | "sphere"
            | "square"
            | "sqrt"
            | "str"
            | "surface"
            | "tan"
            | "text"
            | "textmetrics"
            | "translate"
            | "union"
            | "version"
            | "version_num"
            | "each"
            | "floor"
            | "ceil"
            | "fill"
            | "hull"
            | "roof"
            | "is_finite"
            | "is_integer"
            | "is_vector"
    )
}

fn scad_call_sites(text: &str) -> Option<Vec<(String, String, usize)>> {
    let re = &*SCAD_CALL;
    let mut calls = Vec::new();
    for capture in re.captures_iter(text) {
        let matched = capture.get(0)?;
        let open = matched.end() - 1;
        let close = matching_delimiter(text, open, b'(', b')')?;
        calls.push((
            capture[1].to_owned(),
            text[open + 1..close].to_owned(),
            matched.start(),
        ));
    }
    Some(calls)
}

fn strip_scad_comments_and_strings(text: &str) -> Option<String> {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    let mut block = false;
    while i < bytes.len() {
        if bytes[i] == b'<' {
            let line_start = text[..i].rfind('\n').map_or(0, |index| index + 1);
            let prefix = &text[line_start..i];
            if (prefix.contains("include") || prefix.contains("use"))
                && let Some(relative_end) = text[i + 1..].find('>')
            {
                let end = i + relative_end + 2;
                out.extend_from_slice(&bytes[i..end]);
                i = end;
                continue;
            }
        }
        if block {
            if i + 1 < bytes.len() && bytes[i] == b'*' && bytes[i + 1] == b'/' {
                out.extend_from_slice(b"  ");
                i += 2;
                block = false;
            } else {
                out.push(if bytes[i] == b'\n' { b'\n' } else { b' ' });
                i += 1;
            }
            continue;
        }
        if bytes[i] == b'"' {
            let start = i + 1;
            i = start;
            let mut escaped = false;
            let mut escape_seen = false;
            let mut value = Vec::new();
            while i < bytes.len() {
                let byte = bytes[i];
                if escaped {
                    value.push(byte);
                    escaped = false;
                } else if byte == b'\\' {
                    escaped = true;
                    escape_seen = true;
                } else if byte == b'"' {
                    break;
                } else {
                    value.push(byte);
                }
                i += 1;
            }
            if i == bytes.len() {
                return None;
            }
            if escape_seen {
                // `"r\x61ndom"` is "random": an escaped string's value is unknown, never a literal.
                out.extend_from_slice(b"__SCAD_ESCAPED_STRING__");
            } else {
                out.extend_from_slice(b"__SCAD_STRING_");
                for byte in value {
                    out.extend_from_slice(format!("{byte:02x}").as_bytes());
                }
                out.extend_from_slice(b"__");
            }
            i += 1;
            continue;
        }
        if bytes[i] == b'/' && i + 1 < bytes.len() && bytes[i + 1] == b'*' {
            out.extend_from_slice(b"  ");
            i += 2;
            block = true;
            continue;
        }
        if bytes[i] == b'/' && i + 1 < bytes.len() && bytes[i + 1] == b'/' {
            while i < bytes.len() && bytes[i] != b'\n' {
                out.push(b' ');
                i += 1;
            }
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    (!block).then(|| String::from_utf8(out).ok()).flatten()
}

#[cfg(test)]
fn split_scad_definitions(text: &str) -> Option<(String, Vec<(String, String)>)> {
    let (top, defs) = split_scad_definitions_with_args(text)?;
    Some((
        top,
        defs.into_iter()
            .map(|(name, _, body)| (name, body))
            .collect(),
    ))
}

type ScadDefinition = (String, String, String);

fn split_scad_definitions_with_args(text: &str) -> Option<(String, Vec<ScadDefinition>)> {
    let mut delimiters = Vec::new();
    for byte in text.bytes() {
        match byte {
            b'(' | b'[' | b'{' => delimiters.push(byte),
            b')' if delimiters.pop()? != b'(' => return None,
            b']' if delimiters.pop()? != b'[' => return None,
            b'}' if delimiters.pop()? != b'{' => return None,
            _ => {}
        }
    }
    if !delimiters.is_empty() {
        return None;
    }
    let re = Regex::new(r"\b(module|function)\s+([A-Za-z0-9_]+)\s*\(").ok()?;
    let mut top = String::new();
    let mut defs = Vec::new();
    let mut last = 0;
    for cap in re.captures_iter(text) {
        let start = cap.get(0)?.start();
        // A definition nested inside one already taken stays part of its parent's body (scanned with it).
        if start < last {
            continue;
        }
        let open = text[cap.get(0)?.end() - 1..].find('(')? + cap.get(0)?.end() - 1;
        let close = matching_delimiter(text, open, b'(', b')')?;
        let after_args = text[close + 1..].trim_start();
        let body_start = text.len() - after_args.len();
        let arguments = text[open + 1..close].to_owned();
        let (body, end) = if cap.get(1)?.as_str() == "function" {
            let equals = text[body_start..].strip_prefix('=')?;
            let expression_start = body_start + 1 + (equals.len() - equals.trim_start().len());
            let end = find_scad_statement_end(text, expression_start)?;
            (text[expression_start..end].to_owned(), end)
        } else if after_args.starts_with('{') {
            let end = matching_delimiter(text, body_start, b'{', b'}')?;
            (text[body_start + 1..end].to_owned(), end)
        } else {
            // `module m() cube(1);` has a single statement as its body.
            let mut end = find_scad_statement_end(text, body_start)?;
            let tail = text[end + 1..].trim_start();
            if tail.starts_with("else") {
                let else_start = text.len() - tail.len() + "else".len();
                end = find_scad_statement_end(text, else_start)?;
            }
            let block = usize::from(text.as_bytes()[end] == b'}');
            (text[body_start..end + block].to_owned(), end)
        };
        top.push_str(&text[last..start]);
        defs.push((cap[2].to_owned(), arguments, body));
        last = end + 1;
    }
    top.push_str(&text[last..]);
    Some((top, defs))
}
fn find_scad_statement_end(text: &str, start: usize) -> Option<usize> {
    let bytes = text.as_bytes();
    let mut parens = 0usize;
    let mut brackets = 0usize;
    let mut braces = 0usize;
    for (index, byte) in bytes.iter().enumerate().skip(start) {
        match byte {
            b'(' => parens += 1,
            b')' => parens = parens.checked_sub(1)?,
            b'[' => brackets += 1,
            b']' => brackets = brackets.checked_sub(1)?,
            b'{' => braces += 1,
            b'}' => {
                braces = braces.checked_sub(1)?;
                // `attachable() { ... }` is a whole statement: a child block ends it, no `;`.
                if braces == 0 && parens == 0 && brackets == 0 {
                    return Some(index);
                }
            }
            b';' if parens == 0 && brackets == 0 && braces == 0 => return Some(index),
            _ => {}
        }
    }
    None
}
fn matching_delimiter(text: &str, start: usize, open: u8, close: u8) -> Option<usize> {
    let mut depth = 0;
    for (i, b) in text.as_bytes().iter().enumerate().skip(start) {
        if *b == open {
            depth += 1;
        } else if *b == close {
            depth -= 1;
            if depth == 0 {
                return Some(i);
            }
            if depth < 0 {
                return None;
            }
        }
    }
    None
}
pub(crate) static FILE_CALL: std::sync::LazyLock<Regex> =
    std::sync::LazyLock::new(|| crate::static_regex(r"\b(?:import|surface)\s*\("));
/// Like `FILE_CALL`, but also matches a comment between the name and the bracket.
pub(crate) static MAYBE_CALL: std::sync::LazyLock<Regex> =
    std::sync::LazyLock::new(|| crate::static_regex(r"\b(?:import|surface)\s*[(/]"));
pub(crate) static SCAD_CALL: std::sync::LazyLock<Regex> =
    std::sync::LazyLock::new(|| crate::static_regex(r"\b([A-Za-z0-9_]+)\s*\("));
pub(crate) static SCAD_DYNAMIC: std::sync::LazyLock<Regex> =
    std::sync::LazyLock::new(|| crate::static_regex(r"\b(?:import|surface|text|textmetrics)\s*\("));
pub(crate) static SCAD_RANDS: std::sync::LazyLock<Regex> =
    std::sync::LazyLock::new(|| crate::static_regex(r"\brands\s*\("));
/// Split call arguments at top-level commas only (`max(a, b)` stays one argument).
fn top_level_args(args: &str) -> Vec<&str> {
    if args.trim().is_empty() {
        return Vec::new();
    }
    let (mut depth, mut start, mut out) = (0i32, 0, Vec::new());
    for (i, b) in args.bytes().enumerate() {
        match b {
            b'(' | b'[' | b'{' => depth += 1,
            b')' | b']' | b'}' => depth -= 1,
            b',' if depth == 0 => {
                out.push(args[start..i].trim());
                start = i + 1;
            }
            _ => {}
        }
    }
    out.push(args[start..].trim());
    out
}

#[cfg(test)]
fn dynamic_primitive(text: &str) -> Option<bool> {
    if SCAD_DYNAMIC.is_match(text) {
        return Some(true);
    }
    for m in SCAD_RANDS.find_iter(text) {
        let open = m.end() - 1;
        let close = matching_delimiter(text, open, b'(', b')')?;
        let parts = top_level_args(&text[open + 1..close]);
        // A numeric literal only: Rust also parses `inf`/`nan`, which are SCAD variable names.
        let literal = |value: &str| {
            let value = value.trim();
            value.parse::<f64>().is_ok()
                && value
                    .bytes()
                    .all(|b| b.is_ascii_digit() || b".eE+-".contains(&b))
        };
        let seeded = parts.get(3).is_some_and(|seed| literal(seed));
        if !seeded {
            return Some(true);
        }
    }
    Some(false)
}

#[cfg(test)]
#[allow(clippy::items_after_test_module)]
mod lock_boundary_tests {
    use super::lock_project;
    use std::fs;

    #[cfg(unix)]
    #[test]
    fn a_symlinked_lock_file_is_refused_and_nothing_is_created_through_it() {
        let base = std::env::temp_dir().join(format!(
            "scad-lock-boundary-{}-{}",
            std::process::id(),
            scad_core::unique_suffix()
        ));
        let project = base.join("project");
        assert!(fs::create_dir_all(&project).is_ok());
        let target = base.join("created_through_link");
        assert!(std::os::unix::fs::symlink(&target, project.join(".scad-check.lock")).is_ok());
        let refused = lock_project(&project).err().map(|e| e.kind());
        assert_eq!(refused, Some(std::io::ErrorKind::InvalidInput));
        assert!(!target.exists());
        let _ = fs::remove_dir_all(&base);
    }

    // Negative control: without a link the lock is taken and the file is created inside.
    #[test]
    fn a_regular_lock_file_is_created_and_locked() {
        let project = std::env::temp_dir().join(format!(
            "scad-lock-regular-{}-{}",
            std::process::id(),
            scad_core::unique_suffix()
        ));
        assert!(fs::create_dir_all(&project).is_ok());
        assert!(lock_project(&project).is_ok());
        assert!(project.join(".scad-check.lock").is_file());
        let _ = fs::remove_dir_all(&project);
    }

    // F-06: hashing a FIFO (for example a `loads.json` made with mkfifo) must not block.
    #[cfg(unix)]
    #[test]
    fn hash_of_a_fifo_is_none_and_does_not_block_while_a_regular_file_is_hashed() {
        let dir = std::env::temp_dir().join(format!(
            "scad-hash-fifo-{}-{}",
            std::process::id(),
            scad_core::unique_suffix()
        ));
        assert!(fs::create_dir_all(&dir).is_ok());
        let fifo = dir.join("loads.json");
        let made = std::process::Command::new("mkfifo").arg(&fifo).status();
        assert!(made.is_ok_and(|s| s.success()));
        assert_eq!(super::hash(&fifo), None);
        let regular = dir.join("plain.json");
        assert!(fs::write(&regular, b"{}").is_ok());
        assert!(super::hash(&regular).is_some());
        let _ = fs::remove_dir_all(&dir);
    }
}

#[cfg(test)]
#[allow(clippy::items_after_test_module)]
mod render_cache_tests {
    use super::{
        Rendered, assembly_verdict_cache_key_for_version, cacheable_outcome,
        has_dynamic_render_input, outcome_from_json, outcome_to_json, positioned_part_sources,
        render, render_cache_key_for_version, verdict_cache_key,
    };
    use scad_core::{Checked, Outcome, Verdict};
    use serde_json::{Value, json};
    use std::fs;
    use std::path::PathBuf;

    #[test]
    fn positioned_mesh_dependencies_include_each_part_and_its_include_closure() {
        let project = std::env::temp_dir().join(format!(
            "scad-positioned-inputs-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(project.join("parts")).unwrap();
        let project = fs::canonicalize(project).unwrap();
        fs::write(
            project.join("parts/pinion.scad"),
            "use <gear_common.scad>\ncube(1);",
        )
        .unwrap();
        fs::write(project.join("parts/gear_common.scad"), "module gear() {}\n").unwrap();
        let meshes = vec![project.join("build/positioned/pinion.stl")];

        let part_id = scad_core::model::PartId("pinion".into());
        let model = scad_core::model::Model {
            parts: vec![scad_core::model::Part {
                id: part_id.clone(),
                scad: PathBuf::from("parts/pinion.scad"),
                material: None,
            }],
            instances: vec![scad_core::model::Instance {
                id: scad_core::model::InstanceId("pinion".into()),
                part: Some(part_id),
                stl: PathBuf::from("build/positioned/pinion.stl"),
            }],
            ..Default::default()
        };
        let sources = positioned_part_sources(&project, &meshes, &model);
        assert!(sources.contains(&fs::canonicalize(project.join("parts/pinion.scad")).unwrap()));
        assert!(
            sources.contains(&fs::canonicalize(project.join("parts/gear_common.scad")).unwrap())
        );
        fs::remove_dir_all(project).unwrap();
    }

    #[test]
    fn dynamic_openscad_inputs_disable_render_caching() {
        for expression in [
            "rands(1, 2, 3)",
            "text(\"X\")",
            "textmetrics(\"X\")",
            "import(\"mesh.stl\")",
            "surface(\"heightmap.dat\")",
        ] {
            assert!(has_dynamic_render_input(expression), "{expression}");
        }
        assert!(!has_dynamic_render_input("cube(10);"));
    }

    #[test]
    fn nested_definitions_do_not_panic_and_stay_in_the_parent_body() {
        let text = "module outer() { function inner(x) = x; module deep() { rands(0,1,1); } deep(); }\nouter();\n";
        let (top, defs) = super::split_scad_definitions(text).expect("parses");
        assert_eq!(defs.len(), 1, "{defs:?}");
        assert!(top.contains("outer();"));
        assert!(defs[0].1.contains("rands(0,1,1)"));
    }

    #[test]
    fn rands_seed_is_the_fourth_top_level_argument() {
        assert_eq!(
            super::dynamic_primitive("x = rands(0, max(a, b), 3);"),
            Some(true)
        );
        assert_eq!(
            super::dynamic_primitive("x = rands(0, max(a, b), 3, 42);"),
            Some(false)
        );
        assert_eq!(
            super::dynamic_primitive("x = rands(0, 1, 3, seed_value = 7);"),
            Some(true)
        );
    }

    #[test]
    fn library_top_level_dynamic_code_is_reachable() {
        let lib: PathBuf = "/lib/l.scad".into();
        let files = vec![
            (
                "/p/part.scad".into(),
                "include <l.scad>\ncube(1);\n".to_owned(),
            ),
            (lib.clone(), "jitter = rands(0, 1, 1);\n".to_owned()),
        ];
        assert_eq!(
            super::reachable_dynamic_input(&files, &["/lib".into()]),
            Some(true)
        );
    }

    #[test]
    fn braceless_module_body_ends_at_its_statement() {
        let text = "module a() cube(1);\nmodule b() { rands(0,1,1); }\na();\n";
        let (top, defs) = super::split_scad_definitions(text).expect("parses");
        assert_eq!(defs.len(), 2, "{defs:?}");
        assert!(
            !defs[0].1.contains("rands"),
            "a's body swallowed b: {defs:?}"
        );
        assert!(top.contains("a();"));
    }

    #[test]
    fn reachable_dynamic_analysis_follows_calls_and_ignores_comments_and_seeded_rands() {
        let paths = [];
        for expression in [
            "rands(0,1,1)[0]",
            "text(\"x\")",
            "textmetrics(\"x\")",
            "import(\"mesh.stl\")",
            "surface(\"heightmap.dat\")",
        ] {
            for source in [
                format!("echo({expression});"),
                format!("module wrapper() {{ echo({expression}); }} wrapper();"),
            ] {
                assert_eq!(
                    super::reachable_dynamic_input(&[("p.scad".into(), source.clone())], &paths),
                    Some(true),
                    "dynamic primitive must disable caching: {source}"
                );
            }
        }
        assert_eq!(
            super::reachable_dynamic_input(
                &[("p.scad".into(), "// rands(1,2,3)\ncube(1);".into())],
                &paths
            ),
            Some(false)
        );
        assert_eq!(
            super::reachable_dynamic_input(&[("p.scad".into(), "module broken( {".into())], &paths),
            None,
            "parse failures must disable caching"
        );
        assert_eq!(
            super::reachable_dynamic_input(
                &[(
                    "p.scad".into(),
                    "module a(){b();} module b(){rands(0,1,3);} a();".into()
                )],
                &paths
            ),
            Some(true),
            "a project call must follow module A to module B to rands"
        );
        assert_eq!(
            super::reachable_dynamic_input(&[("p.scad".into(), "rands(0,1,3,42);".into())], &paths),
            Some(false)
        );
        assert_eq!(
            super::reachable_dynamic_input(
                &[(
                    "p.scad".into(),
                    "function a() = b(); function b() = rands(0,1,3); a();".into()
                )],
                &paths
            ),
            Some(true),
            "expression-bodied functions participate in reachability"
        );
        let library = std::env::temp_dir().join("scad-cache-analysis-library");
        assert_eq!(
            super::reachable_dynamic_input(
                &[
                    (
                        library.join("lib.scad"),
                        "module label(){text(\"hi\");}".into()
                    ),
                    ("p.scad".into(), "cube(1);".into())
                ],
                &[library]
            ),
            Some(false)
        );
        assert_eq!(
            super::reachable_dynamic_input(
                &[("p.scad".into(), "// rands(0,1,3)\ncube(1);".into())],
                &paths
            ),
            Some(false),
            "comments do not introduce calls"
        );
    }

    #[test]
    fn use_assignments_are_checked_as_reachable_and_include_top_level_runs() {
        let project: PathBuf = "/p/part.scad".into();
        let library: PathBuf = "/lib/l.scad".into();
        let files = vec![
            (project.clone(), "use <l.scad>\ncube(1);".to_owned()),
            (library.clone(), "jitter = rands(0,1,1);".to_owned()),
        ];
        let only_project = std::collections::BTreeSet::from([project.clone(), library.clone()]);
        assert_eq!(
            super::reachable_dynamic_input_with_use_assignments(
                &files,
                &[],
                &only_project,
                &std::collections::BTreeSet::from([library.clone()]),
            ),
            Some(true),
            "used-file assignments are evaluated when an imported definition runs"
        );
        let included = std::collections::BTreeSet::from([project, library]);
        assert_eq!(
            super::reachable_dynamic_input_with_top_level(&files, &[], &included),
            Some(true),
            "include executes top-level code from the library"
        );
    }

    #[test]
    fn bosl_style_default_makes_random_only_rands_unreachable_but_unknown_style_does_not() {
        let project: PathBuf = "/p/part.scad".into();
        let gear: PathBuf = "/lib/gears.scad".into();
        let skin: PathBuf = "/lib/skin.scad".into();
        let files = vec![
            (
                project.clone(),
                "use <gears.scad>\nmodule pinion(){ spur_gear(); } pinion();".into(),
            ),
            (
                gear,
                "function spur_gear(style=\"default\") = linear_sweep(style=style);".into(),
            ),
            (
                skin,
                "function linear_sweep(style=\"default\") = vnf_vertex_array(style=style);\
                 function vnf_vertex_array(style=\"default\") = style==\"random\" && rands(0,1,1)[0];"
                    .into(),
            ),
        ];
        let top = std::collections::BTreeSet::from([project.clone()]);
        assert_eq!(
            super::reachable_dynamic_input_with_top_level(&files, &[], &top),
            Some(false),
            "the default style proves the random branch cannot execute"
        );

        let mut unknown_style = files;
        unknown_style[0].1 =
            "use <gears.scad>\nmodule pinion(style){ spur_gear(style=style); } pinion(style=mode);"
                .into();
        assert_eq!(
            super::reachable_dynamic_input_with_top_level(&unknown_style, &[], &top),
            Some(true),
            "an unresolved style must keep the dynamic branch reachable"
        );
    }

    #[test]
    fn function_literal_values_do_not_hide_dynamic_calls() {
        let paths = [];
        assert_eq!(
            super::reachable_dynamic_input(
                &[(
                    "p.scad".into(),
                    "function apply(f,x)=f(x); cube(apply(function(x) x+1, 1));".into()
                )],
                &paths,
            ),
            Some(false),
            "a statically supplied function literal is resolved instead of treated as an unknown target"
        );
        assert_eq!(
            super::reachable_dynamic_input(
                &[(
                    "p.scad".into(),
                    "function invoke(fn) = fn(1); invoke(function(x) rands(0,1,1)[0]);".into(),
                )],
                &paths,
            ),
            Some(true),
            "a dynamic call inside a passed function literal remains reachable"
        );
        assert_eq!(
            super::reachable_dynamic_input(
                &[(
                    "p.scad".into(),
                    "module invoke(fn){ fn(); } invoke(callback);".into()
                )],
                &paths,
            ),
            Some(true),
            "an unresolved function value is treated as reaching everything"
        );
    }

    #[test]
    fn malformed_delimiters_and_unclosed_strings_disable_render_caching() {
        for text in ["cube(1); }", "module m(){ cube(1);", "echo(\"rands(0,1,1);"] {
            assert_eq!(
                super::reachable_dynamic_input(&[("p.scad".into(), text.into())], &[]),
                None,
                "ambiguous input must keep the conservative default: {text}"
            );
        }
        assert_eq!(
            super::reachable_dynamic_input(
                &[("p.scad".into(), "echo(\"rands(0,1,1)\"); cube(1);".into())],
                &[],
            ),
            Some(false),
            "primitive names inside strings do not count as calls"
        );
    }

    #[test]
    fn audited_dynamic_cache_edges_are_conservative() {
        for source in [
            "module part(h=rands(5,10,1)[0]) cube(h); part();",
            "function height(h=jitter())=h; function jitter()=rands(0,1,1)[0]; cube(height());",
            "module part(flag=false) if(flag) cube(1); else rnd(); part(); function rnd()=rands(0,1,1)[0];",
            "module 2d_noise() cube(rands(0,1,1)[0]); 2d_noise();",
            "echo(rands(0,1,1,seed_value=7));",
            "echo(rands(0,1,1,1==1));",
            "module random(style=\"default\") { if ($style==\"random\" && true) rands(0,1,1); } random();",
            "module random(style=\"default\") { style=\"random\"; if (style==\"random\" && true) rands(0,1,1); } random();",
            "module random(style=style) { if (style==\"random\" && true) rands(0,1,1); } random();",
            "module random(style=\"r\\x61ndom\") { if (style==\"random\" && true) rands(0,1,1); } random();",
        ] {
            assert_eq!(
                super::reachable_dynamic_input(&[("p.scad".into(), source.into())], &[]),
                Some(true),
                "{source}"
            );
        }
        assert_eq!(
            super::reachable_dynamic_input(&[("p.scad".into(), "cube(1);".into())], &[]),
            Some(false)
        );
        assert_eq!(
            super::reachable_dynamic_input(
                &[(
                    "p.scad".into(),
                    "function is_nan(x)=(x!=x); cube(is_nan(1));".into()
                )],
                &[],
            ),
            Some(false),
            "a function parameter and parenthesized body do not form a call to the parameter"
        );
        assert_eq!(
            super::reachable_dynamic_input(
                &[("p.scad".into(), "function pick(l,f)=is_func(f)?_with_func(l,f):_without_func(l); function _with_func(l,f)=f(l[0]); function _without_func(l)=l[0]; echo(pick([1],undef));".into())],
                &[],
            ),
            Some(false),
            "literal undef plus a whole is_func ternary makes its function-valued branch unreachable"
        );
    }

    #[test]
    fn library_cache_tracks_closure_and_reachable_dynamic_module_use()
    -> Result<(), Box<dyn std::error::Error>> {
        let root = std::env::temp_dir().join(format!("render-key-{}", scad_core::unique_suffix()));
        let project = root.join("project");
        let library_root = root.join("libraries");
        let library = library_root.join("Fake");
        fs::create_dir_all(&project)?;
        fs::create_dir_all(&library)?;
        let source = project.join("model.scad");
        let libfile = library.join("random.scad");
        fs::write(&source, "use <Fake/random.scad>\ncube(1);\n")?;
        fs::write(
            &libfile,
            "module a() { b(); } module b() { x = rands(0,1,1)[0]; cube(x); } module label(){text(\"unused\");}\n",
        )?;
        let paths = [library_root.clone()];
        let key = super::render_cache_key_for_version_with_library_paths(
            &project,
            &source,
            "Manifold",
            &[],
            b"test",
            &paths,
        );
        assert!(key.is_some(), "unused rands module in library is cacheable");
        fs::write(&source, "use <Fake/random.scad>\na();\n")?;
        assert!(
            super::render_cache_key_for_version_with_library_paths(
                &project,
                &source,
                "Manifold",
                &[],
                b"test",
                &paths,
            )
            .is_none(),
            "transitive call to random module is uncacheable"
        );
        fs::write(&source, "use <Fake/random.scad>\ncube(1);\n")?;
        fs::write(
            &libfile,
            "module a() { b(); } module b() { x = rands(0,1,1)[0]; cube(x); } module label(){text(\"unused\");} // changed\n",
        )?;
        assert_ne!(
            key,
            super::render_cache_key_for_version_with_library_paths(
                &project,
                &source,
                "Manifold",
                &[],
                b"test",
                &paths,
            )
        );
        // OpenSCAD resolves the including directory first, then library roots in order.
        fs::create_dir_all(project.join("Fake"))?;
        fs::write(project.join("Fake/random.scad"), "module a(){}\n")?;
        let local_first = super::render_cache_key_for_version_with_library_paths(
            &project,
            &source,
            "Manifold",
            &[],
            b"test",
            &paths,
        );
        fs::write(&libfile, "changed in path entry\n")?;
        assert_eq!(
            local_first,
            super::render_cache_key_for_version_with_library_paths(
                &project,
                &source,
                "Manifold",
                &[],
                b"test",
                &paths,
            ),
            "a local include shadows library path entries"
        );
        fs::write(&source, "use <Absent/missing.scad>\ncube(1);\n")?;
        assert!(
            super::render_cache_key_for_version_with_library_paths(
                &project,
                &source,
                "Manifold",
                &[],
                b"test",
                &paths,
            )
            .is_none(),
            "unresolved include must disable caching"
        );
        fs::remove_dir_all(root)?;
        Ok(())
    }

    #[test]
    fn cached_checker_outcome_round_trips_all_output_fields() {
        let expected = Outcome::new(Verdict::Inconclusive("gauge".into()), vec!["line".into()])
            .with_stderr(vec!["detail".into()]);
        let encoded = outcome_to_json(&expected);
        assert_eq!(outcome_from_json(Some(&encoded)), Some(expected));
    }

    #[test]
    fn cached_passed_and_done_round_trip_and_invalid_counts_miss() {
        let passed = Outcome::new(
            Verdict::Pass(scad_core::Checked::new(7).unwrap()),
            Vec::new(),
        );
        let done = Outcome::new(Verdict::Done, Vec::new());
        assert_eq!(
            outcome_from_json(Some(&outcome_to_json(&passed))),
            Some(passed)
        );
        assert_eq!(outcome_from_json(Some(&outcome_to_json(&done))), Some(done));
        for count in ["", "0", "-1", "abc"] {
            let broken =
                json!({"verdict": ["passed", count], "lines": [], "stderr": [], "json": null});
            assert!(outcome_from_json(Some(&broken)).is_none(), "{broken}");
        }
        let legacy_json = json!({"verdict": ["pass", ""], "lines": [], "stderr": [], "json": null});
        assert!(outcome_from_json(Some(&legacy_json)).is_none());
        for invalid in [
            json!({"verdict": ["pass", "unexpected"], "lines": [], "stderr": [], "json": null}),
            json!({"verdict": ["passed", "0"], "lines": [], "stderr": [], "json": null}),
        ] {
            assert!(outcome_from_json(Some(&invalid)).is_none(), "{invalid}");
        }
        let malformed_done =
            json!({"verdict": ["done", "cached detail"], "lines": [], "stderr": [], "json": null});
        assert!(outcome_from_json(Some(&malformed_done)).is_none());
    }

    #[test]
    fn assembly_verdict_key_changes_for_declarations_mesh_bytes_and_version() {
        let project = std::env::temp_dir().join(format!(
            "scad-assembly-key-{}-{}",
            std::process::id(),
            scad_core::unique_suffix()
        ));
        fs::create_dir_all(&project).unwrap();
        let mesh = project.join("build/positioned/pinion.stl");
        let joints = project.join("joints.json");
        let behavior = project.join("behavior.json");
        fs::create_dir_all(mesh.parent().unwrap()).unwrap();
        fs::write(&mesh, b"mesh-a").unwrap();
        fs::write(&joints, b"{\"motion\":[]}").unwrap();
        fs::write(&behavior, b"{\"poses\":[]}").unwrap();
        let key = |version| {
            assembly_verdict_cache_key_for_version(
                "motion_sweep",
                std::slice::from_ref(&mesh),
                &[joints.clone(), behavior.clone()],
                &[("step", "none".into())],
                version,
            )
        };
        let initial = key("1.8.0").unwrap();
        assert_ne!(initial, key("1.8.1").unwrap(), "version edits must miss");
        fs::write(&joints, b"{\"motion\":[1]}").unwrap();
        assert_ne!(
            initial,
            key("1.8.0").unwrap(),
            "declaration edits must miss"
        );
        fs::write(&joints, b"{\"motion\":[]}").unwrap();
        fs::write(&behavior, b"{\"poses\":[1]}").unwrap();
        assert_ne!(initial, key("1.8.0").unwrap(), "behavior edits must miss");
        fs::write(&behavior, b"{\"poses\":[]}").unwrap();
        fs::write(&mesh, b"mesh-b").unwrap();
        assert_ne!(initial, key("1.8.0").unwrap(), "mesh edits must miss");
        let _ = fs::remove_dir_all(project);
    }

    #[test]
    fn assembly_verdict_key_is_order_independent_and_missing_inputs_disable_it() {
        let project = std::env::temp_dir().join(format!(
            "scad-assembly-key-order-{}-{}",
            std::process::id(),
            scad_core::unique_suffix()
        ));
        fs::create_dir_all(&project).unwrap();
        let a = project.join("a.stl");
        let b = project.join("b.stl");
        let declaration = project.join("behavior.json");
        fs::write(&a, b"a").unwrap();
        fs::write(&b, b"b").unwrap();
        fs::write(&declaration, b"{}").unwrap();
        let first = assembly_verdict_cache_key_for_version(
            "contact_geometry",
            &[a.clone(), b.clone()],
            std::slice::from_ref(&declaration),
            &[],
            "1.8.0",
        );
        let reversed = assembly_verdict_cache_key_for_version(
            "contact_geometry",
            &[b, a],
            std::slice::from_ref(&declaration),
            &[],
            "1.8.0",
        );
        assert_eq!(first, reversed);
        assert!(
            assembly_verdict_cache_key_for_version(
                "contact_geometry",
                &[project.join("missing.stl")],
                &[],
                &[],
                "1.8.0",
            )
            .is_none()
        );
        let _ = fs::remove_dir_all(project);
    }

    #[test]
    fn assembly_cache_never_persists_inconclusive_outcomes() {
        use scad_core::{Checked, Outcome, Verdict};
        assert!(!cacheable_outcome(&Outcome::new(
            Verdict::Inconclusive("timeout".into()),
            vec!["timed out".into()]
        )));
        assert!(cacheable_outcome(&Outcome::new(
            Verdict::Pass(Checked::new(1).unwrap()),
            vec!["PASS".into()]
        )));
        assert!(cacheable_outcome(&Outcome::new(
            Verdict::Fail,
            vec!["FAIL".into()]
        )));
        assert!(cacheable_outcome(&Outcome::new(
            Verdict::NotApplicable("none".into()),
            Vec::new()
        )));
    }

    #[test]
    fn assembly_cache_accepts_counted_and_done_outcomes() {
        use scad_core::{Checked, Outcome, Verdict};

        assert!(cacheable_outcome(&Outcome::new(
            Verdict::Pass(Checked::new(1).unwrap()),
            vec!["PASS".into()]
        )));
        assert!(cacheable_outcome(&Outcome::new(Verdict::Done, Vec::new())));
    }

    #[test]
    fn fail_record_with_missing_geometry_hash_stays_fail_in_cached_outcome() {
        use scad_core::{
            Outcome, Verdict,
            record::{EvidenceClass, Geometry, Judged, Record},
        };
        let mut record = Record::new(
            "collision pair",
            "collisions",
            "1.8.0",
            Judged::Fail,
            EvidenceClass::Measured,
        );
        record.derived_from.geometry.push(Geometry {
            path: "build/positioned/pinion.stl".into(),
            sha256: None,
            repaired: false,
        });
        let mut records = Vec::new();
        assert_eq!(scad_core::record::push(&record, &mut records), Ok(()));
        let mut outcome = Outcome::new(Verdict::Fail, vec!["FAIL: collision".into()]);
        outcome.json = Some(json!({"records": records}));
        assert!(cacheable_outcome(&outcome));
        let restored = outcome_from_json(Some(&outcome_to_json(&outcome))).unwrap();
        assert_eq!(restored.verdict, Verdict::Fail);
        let restored_json = restored.json.unwrap();
        assert_eq!(restored_json["records"][0]["verdict"], "FAIL");
        assert_eq!(
            restored_json["records"][0]["derived_from"]["geometry"][0]["sha256"],
            Value::Null
        );
    }

    #[test]
    fn include_after_use_still_runs_the_nested_include_top_level()
    -> Result<(), Box<dyn std::error::Error>> {
        // lib.scad is reached first by `use` (top level not run), then by `include` (run); the file it
        // includes must count as executed too, or its top-level rands() would be cached.
        let root = std::env::temp_dir().join(format!(
            "render-key-use-include-{}-{}",
            std::process::id(),
            scad_core::unique_suffix()
        ));
        fs::create_dir_all(&root)?;
        let source = root.join("model.scad");
        fs::write(&source, "use <lib.scad>\ninclude <lib.scad>\ncube(1);\n")?;
        fs::write(
            root.join("lib.scad"),
            "include <noise.scad>\nmodule m() { cube(1); }\n",
        )?;
        fs::write(root.join("noise.scad"), "jitter = rands(0, 1, 1)[0];\n")?;
        let key = render_cache_key_for_version(&root, &source, "Manifold", &[], b"OpenSCAD test");
        let _ = fs::remove_dir_all(&root);
        assert!(
            key.is_none(),
            "top-level rands() reached through include was cached"
        );
        Ok(())
    }

    #[test]
    fn render_key_tracks_defines_dependencies_and_version() -> Result<(), Box<dyn std::error::Error>>
    {
        let root = std::env::temp_dir().join(format!("render-key-{}", std::process::id()));
        fs::create_dir_all(&root)?;
        let source = root.join("model.scad");
        let include = root.join("dims.scad");
        fs::write(&source, "include <dims.scad>\ncube(W);\n")?;
        fs::write(&include, "W=10;\n")?;
        let key = render_cache_key_for_version(
            &root,
            &source,
            "Manifold",
            &["W=10".into()],
            b"OpenSCAD test",
        )
        .ok_or("key was unexpectedly unavailable")?;
        let define_change = render_cache_key_for_version(
            &root,
            &source,
            "Manifold",
            &["W=11".into()],
            b"OpenSCAD test",
        )
        .ok_or("key was unexpectedly unavailable")?;
        let version_change = render_cache_key_for_version(
            &root,
            &source,
            "Manifold",
            &["W=10".into()],
            b"OpenSCAD next",
        )
        .ok_or("key was unexpectedly unavailable")?;
        assert_ne!(key, define_change);
        assert_ne!(key, version_change);
        let split_define = render_cache_key_for_version(
            &root,
            &source,
            "Manifold",
            &["W=1".into(), "0".into()],
            b"OpenSCAD test",
        )
        .ok_or("key was unexpectedly unavailable")?;
        assert_ne!(
            key, split_define,
            "[\"W=1\", \"0\"] must not share the key of [\"W=10\"]"
        );
        fs::write(&include, "W=12;\n")?;
        let dependency_change = render_cache_key_for_version(
            &root,
            &source,
            "Manifold",
            &["W=10".into()],
            b"OpenSCAD test",
        )
        .ok_or("key was unexpectedly unavailable")?;
        assert_ne!(key, dependency_change);
        fs::write(&include, "W=rands(1,2,3)[0];\n")?;
        assert!(
            render_cache_key_for_version(
                &root,
                &source,
                "Manifold",
                &["W=10".into()],
                b"OpenSCAD test",
            )
            .is_none()
        );
        assert!(
            render_cache_key_for_version(
                &root,
                &source,
                "Manifold",
                &["h=rands(5,10,1)[0]".into()],
                b"OpenSCAD test",
            )
            .is_none(),
            "dynamic -D values disable the key"
        );
        let _ = fs::remove_dir_all(root);
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn symlinked_source_resolves_relative_include_from_link_directory()
    -> Result<(), Box<dyn std::error::Error>> {
        let root =
            std::env::temp_dir().join(format!("render-symlink-{}", scad_core::unique_suffix()));
        let target = root.join("target");
        let link_dir = root.join("link");
        fs::create_dir_all(&target)?;
        fs::create_dir_all(&link_dir)?;
        let real_source = target.join("model.scad");
        let linked_source = link_dir.join("model.scad");
        fs::write(&real_source, "include <dims.scad>\ncube(W);\n")?;
        fs::write(target.join("dims.scad"), "W=2;\n")?;
        fs::write(link_dir.join("dims.scad"), "W=10;\n")?;
        std::os::unix::fs::symlink(&real_source, &linked_source)?;
        let key = || {
            super::render_cache_key_for_version_with_library_paths(
                &link_dir,
                &linked_source,
                "Manifold",
                &[],
                b"test",
                &[],
            )
        };
        let first = key().ok_or("symlink include key missing")?;
        fs::write(link_dir.join("dims.scad"), "W=11;\n")?;
        assert_ne!(first, key().ok_or("second symlink key missing")?);
        fs::remove_dir_all(root)?;
        Ok(())
    }

    /// H3 attack 3: the same source rendered to the same mesh path with a changed `-D` value must
    /// render again: the fresh mesh FAILs its declared bbox where the cached one PASSed.
    #[test]
    fn changed_define_is_a_render_cache_miss() -> Result<(), Box<dyn std::error::Error>> {
        if std::env::var_os("OPENSCAD").is_none() || std::env::var_os("SCAD_NO_CACHE").is_some() {
            return Ok(());
        }
        let root = std::env::temp_dir().join(format!(
            "render-define-{}-{}",
            std::process::id(),
            scad_core::unique_suffix()
        ));
        fs::create_dir_all(&root)?;
        let source = root.join("plate.scad");
        let dest = root.join("build/plate.stl");
        fs::write(
            &source,
            "// EXPECTED_BBOX: [20, 10, 5]\nW = 20;\ncube([W, 10, 5]);\n",
        )?;
        let pass = ["W=20".to_owned()];
        let verdict =
            || crate::dimensions::run(&dest, &source, None, None, None, None, None, 0.005);
        let (cold, _) = render("Manifold", &root, &source, &dest, &pass, false)?;
        assert!(matches!(cold, Rendered::Geometry));
        let (_, warm) = render("Manifold", &root, &source, &dest, &pass, false)?;
        assert!(
            warm.starts_with("\u{0}CACHE_HIT\n"),
            "warm render was not a cache hit"
        );
        assert!(verdict().verdict.is_pass());
        let (changed, log) = render("Manifold", &root, &source, &dest, &["W=30".into()], false)?;
        assert!(matches!(changed, Rendered::Geometry));
        assert!(
            !log.starts_with("\u{0}CACHE_HIT\n"),
            "changed -D served from the cache"
        );
        assert_eq!(verdict().verdict, Verdict::Fail);
        let _ = fs::remove_dir_all(root);
        Ok(())
    }

    #[test]
    fn verdict_key_tracks_mesh_and_scad_dependencies() -> Result<(), Box<dyn std::error::Error>> {
        let root = std::env::temp_dir().join(format!("verdict-key-{}", std::process::id()));
        fs::create_dir_all(&root)?;
        let source = root.join("part.scad");
        let include = root.join("dims.scad");
        let stl = root.join("part.stl");
        fs::write(&source, "include <dims.scad>\ncube(W);\n")?;
        fs::write(&include, "W=10;\n")?;
        fs::write(&stl, b"mesh one")?;
        let first =
            verdict_cache_key("check_dimensions", &stl, &source).ok_or("missing initial key")?;
        fs::write(&include, "W=11;\n")?;
        let second =
            verdict_cache_key("check_dimensions", &stl, &source).ok_or("missing dependency key")?;
        assert_ne!(first, second);
        fs::write(&include, "W=10;\n")?;
        fs::write(&stl, b"mesh two")?;
        let third =
            verdict_cache_key("check_dimensions", &stl, &source).ok_or("missing mesh key")?;
        assert_ne!(first, third);
        let _ = fs::remove_dir_all(root);
        Ok(())
    }

    fn scratch(label: &str) -> PathBuf {
        let root = std::env::temp_dir().join(format!(
            "scad-109-{label}-{}-{}",
            std::process::id(),
            scad_core::unique_suffix()
        ));
        fs::create_dir_all(&root).unwrap();
        fs::canonicalize(root).unwrap()
    }

    /// Writes `files` (relative path, text) into a fresh directory and returns the render key of
    /// `main.scad` there, with no library paths. Used by the audit reproducers below.
    fn audit_key(label: &str, files: &[(&str, &str)], defines: &[&str]) -> Option<String> {
        let root = scratch(&format!("audit-{label}"));
        for (path, text) in files {
            let path = root.join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        }
        let defines = defines.iter().map(|d| (*d).to_owned()).collect::<Vec<_>>();
        let key = super::render_cache_key_for_version_with_library_paths(
            &root,
            &root.join("main.scad"),
            "Manifold",
            &defines,
            b"audit",
            &[],
        );
        let _ = fs::remove_dir_all(root);
        key
    }

    fn assert_uncached(label: &str, files: &[(&str, &str)]) {
        assert!(
            audit_key(label, files, &[]).is_none(),
            "{label}: a reachable dynamic primitive was cached: {files:?}"
        );
    }

    #[test]
    fn audit_item_01_used_file_top_level_assignments_disable_cache() {
        assert_uncached(
            "A1",
            &[
                ("main.scad", "use <lib.scad>\npart();\n"),
                (
                    "lib.scad",
                    "h = rands(5,10,1)[0];\nmodule part() { cube([10,10,h]); }\n",
                ),
            ],
        );
        assert_uncached(
            "A2",
            &[
                ("main.scad", "use <lib.scad>\ncube([10,10,height()]);\n"),
                (
                    "lib.scad",
                    "include <config.scad>\nfunction height() = h;\n",
                ),
                ("config.scad", "h = rands(5,10,1)[0];\n"),
            ],
        );
    }

    #[test]
    fn audit_item_02_default_parameter_expressions_are_scanned() {
        assert_uncached(
            "B",
            &[(
                "main.scad",
                "module part(h = rands(5,10,1)[0]) { cube([10,10,h]); }\npart();\n",
            )],
        );
        assert_uncached(
            "B2",
            &[(
                "main.scad",
                "function jitter() = rands(5,10,1)[0];\nfunction height(h = jitter()) = h;\ncube([10,10,height()]);\n",
            )],
        );
    }

    #[test]
    fn audit_item_03_undef_guards_skip_only_exact_whole_conditions() {
        assert_uncached(
            "D",
            &[(
                "main.scad",
                "function rnd() = rands(5,10,1)[0];\nfunction pick(f) = is_undef(f) ? rnd() : f;\ncube([10,10,pick(undef)]);\n",
            )],
        );
        assert_uncached(
            "D2",
            &[(
                "main.scad",
                "function rnd() = rands(5,10,1)[0];\nfunction pick(f) = is_undef(f) ? rnd() : f;\noverride = undef;\ncube([10,10,pick(override)]);\n",
            )],
        );
        assert_uncached(
            "E",
            &[(
                "main.scad",
                "function rnd() = rands(5,10,1)[0];\nfunction pick(f, force=false) = force || is_undef(f) ? rnd() : f;\ncube([10,10,pick(7, force=true)]);\n",
            )],
        );
        assert_uncached(
            "V",
            &[(
                "main.scad",
                "function jit() = rands(5,10,1)[0];\nmodule part(texture) {\n  texture = is_undef(texture) ? \"rough\" : texture;\n  h = !is_undef(texture) ? jit() : 3;\n  cube([10,10,h]);\n}\npart();\n",
            )],
        );
    }

    #[test]
    fn audit_item_04_random_style_guard_is_not_fooled() {
        assert_uncached(
            "G",
            &[(
                "main.scad",
                "module part(style=\"default\", wild=false) {\n  style = wild ? \"random\" : style;\n  h = (style == \"random\" && rands(0,1,1)[0] < 0.5) ? 5 : 8;\n  cube([10,10,h]);\n}\npart(wild=true);\n",
            )],
        );
        assert_uncached(
            "S",
            &[(
                "main.scad",
                "module part(style=\"default\") {\n  for (style = [\"random\"]) cube([10,10,(style == \"random\" && rands(0,1,1)[0] < 0.5) ? 5 : 8]);\n}\npart();\n",
            )],
        );
        assert_uncached(
            "X",
            &[(
                "main.scad",
                "style = \"random\";\nmodule inner(style=style) { cube([10,10,(style == \"random\" && rands(0,1,1)[0] < 0.5) ? 5 : 8]); }\nmodule outer(style=\"default\") { inner(); }\nouter();\n",
            )],
        );
        assert_uncached(
            "Q",
            &[(
                "main.scad",
                "module part(style=\"default\", substyle=\"random\") {\n  h = (substyle == \"random\" && rands(0,1,1)[0] < 0.5) ? 5 : 8;\n  cube([10,10,h]);\n}\npart();\n",
            )],
        );
        assert_uncached(
            "K",
            &[(
                "main.scad",
                "module part(style=\"default\") {\n  h = (style == \"random\" && rands(0,1,1)[0] < 0.5) ? 5 : 8;\n  cube([10,10,h]);\n}\npart(style=\"r\\x61ndom\");\n",
            )],
        );
    }

    #[test]
    fn audit_item_05_comparisons_and_comprehensions_are_positional_arguments() {
        assert_uncached(
            "F",
            &[(
                "main.scad",
                "function rnd() = rands(5,10,1)[0];\nfunction h(pts, f) = is_def(f) ? rnd() : 1;\nfunction is_def(x) = !is_undef(x);\ncube([10,10,h([for (i=[0:1]) i], 3)]);\n",
            )],
        );
        assert_uncached(
            "F2",
            &[(
                "main.scad",
                "function h(ok, style=\"default\") = (style == \"random\" && rands(0,1,1)[0] < 0.5) ? 5 : 8;\ncube([10,10,h(1 <= 2, \"random\")]);\n",
            )],
        );
    }

    #[test]
    fn audit_item_06_braceless_else_bodies_and_digit_led_names_are_definitions() {
        assert_uncached(
            "W",
            &[
                ("main.scad", "use <lib.scad>\npart();\n"),
                (
                    "lib.scad",
                    "module rnd() { cube([10,10,rands(5,10,1)[0]]); }\nmodule part(flag=false) if (flag) cube(1); else rnd();\n",
                ),
            ],
        );
        assert_uncached(
            "C",
            &[
                (
                    "main.scad",
                    "use <lib.scad>\nlinear_extrude(1) 2d_noise();\n",
                ),
                (
                    "lib.scad",
                    "module 2d_noise() { square(rands(5,10,1)[0]); }\n",
                ),
            ],
        );
    }

    #[test]
    fn audit_item_07_function_value_does_not_hide_a_module_of_the_same_name() {
        assert_uncached(
            "H",
            &[(
                "main.scad",
                "module foo() { cube([10,10,rands(5,10,1)[0]]); }\nfoo = function(x) x;\nfoo();\n",
            )],
        );
    }

    #[test]
    fn audit_item_08_only_a_literal_fourth_positional_argument_seeds_rands() {
        assert_uncached(
            "I",
            &[("main.scad", "cube([10,10,rands(5,10,seed_value=1)[0]]);\n")],
        );
        assert_uncached(
            "I2",
            &[(
                "main.scad",
                "INF = 1/0;\ncube([10,10,rands(5,10,1,INF)[0]]);\n",
            )],
        );
        assert_uncached(
            "I3",
            &[("main.scad", "cube([10,10,rands(5,10,1,inf)[0]]);\n")],
        );
        assert!(
            audit_key("I4", &[("main.scad", "cube(rands(1,2,1,42)[0]);\n")], &[]).is_some(),
            "a literal seed is deterministic and stays cacheable"
        );
    }

    #[test]
    fn audit_item_09_double_slash_inside_an_include_path_is_not_a_comment() {
        assert_uncached(
            "L",
            &[
                (
                    "main.scad",
                    "include <sub//inc.scad> cube([w,10,rands(5,10,1)[0]]);\n",
                ),
                ("sub/inc.scad", "w = 10;\n"),
            ],
        );
    }

    #[test]
    fn audit_item_10_include_directly_after_a_digit_is_followed() {
        assert_uncached(
            "M",
            &[
                (
                    "main.scad",
                    "h = 1.0include <tail.scad>\ncube([10,10,h]);\n",
                ),
                ("tail.scad", "+ rands(5,10,1)[0];\n"),
            ],
        );
    }

    #[test]
    fn audit_item_12_dynamic_define_values_disable_cache() {
        let files = [("main.scad", "h = 1;\ncube([10,10,h]);\n")];
        assert!(audit_key("O-static", &files, &["h=2"]).is_some());
        assert!(audit_key("O", &files, &["h=rands(5,10,1)[0]"]).is_none());
        let project_call = [(
            "main.scad",
            "function jitter() = rands(5,10,1)[0];\nh = 1;\ncube([10,10,h]);\n",
        )];
        assert!(
            audit_key("O2", &project_call, &["h=jitter()"]).is_none(),
            "a define calling a project function that reaches rands() was cached"
        );
    }

    #[test]
    fn audit_item_14_render_key_fields_are_length_prefixed() {
        // Without length prefixes path "<dir>/p" + bytes "11;cube(1);" and path "<dir>/p1" +
        // bytes "1;cube(1);" hash the same byte stream.
        let root = scratch("render-prefix");
        fs::write(root.join("p"), "11;cube(1);").unwrap();
        fs::write(root.join("p1"), "1;cube(1);").unwrap();
        let key = |name: &str| {
            super::render_cache_key_for_version_with_library_paths(
                &root,
                &root.join(name),
                "Manifold",
                &[],
                b"audit",
                &[],
            )
            .unwrap()
        };
        assert_ne!(key("p"), key("p1"));
        let _ = fs::remove_dir_all(root);
    }

    /// Item 15: BOSL2 8bf2408 (the CI pin) ends files with `module projection(cut) attachable()
    /// { ... }`: a braceless body that is one call with a child block and no `;`. The splitter
    /// returned None for shapes2d/shapes3d, so every BOSL2 part was uncached on CI.
    #[test]
    fn audit_item_15_braceless_body_with_child_block_parses_and_stays_sound() {
        let lib = "module wrap() children();\nmodule projection(cut) wrap() {\n  _projection(cut=cut) children();\n  union(){}\n}\n";
        let main = "use <lib.scad>\nprojection() cube(1);\n";
        let mut files = vec![("main.scad", main), ("lib.scad", lib)];
        assert!(
            audit_key("15-ok", &files, &[]).is_none(),
            "_projection is unknown here and must stay conservative"
        );
        let lib = "module wrap() children();\nmodule projection(cut) wrap() {\n  cube(1);\n  union(){}\n}\n";
        files[1].1 = lib;
        assert!(
            audit_key("15-ok2", &files, &[]).is_some(),
            "block-bodied module must parse"
        );
        let lib = "module wrap() children();\nmodule projection(cut) wrap() {\n  surface(\"a.png\");\n}\n";
        files[1].1 = lib;
        assert!(audit_key("15-dyn", &files, &[]).is_none());
        // A used file's top-level assignment after a block statement is still evaluated.
        assert_uncached(
            "15-assign",
            &[
                ("main.scad", "use <lib.scad>\npart();\n"),
                (
                    "lib.scad",
                    "if (true) { echo(1); }\nh = rands(5,10,1)[0];\nmodule part() cube(h);\n",
                ),
            ],
        );
    }

    /// Item 15, second cause: BOSL2 8bf2408 `_attach_sweep_coord_bounds()` binds
    /// `q = function(u) ...` and `f = function(u) ...*q(u)...` in one `let` and passes `f` on;
    /// `q()` was an unresolved call, so every BOSL2 render was uncached on CI.
    #[test]
    fn let_bound_function_literals_resolve_each_other() {
        let source = |q: &str| {
            format!(
                "function roots(f, a) = f(a);\nfunction b(k) = let(q=function(u) {q}, f=function(u) k*q(u)) roots(f, 1);\ncube(b(2));\n"
            )
        };
        let clean = source("u*u");
        assert!(audit_key("let-ok", &[("main.scad", &clean)], &[]).is_some());
        let dynamic = source("u*rands(0,1,1)[0]");
        assert_uncached("let-dyn", &[("main.scad", &dynamic)]);
        let shadowed = "function b(k) = let(q=function(u) rands(0,1,1)[0], q=function(u) u) q(k);\ncube(b(2));\n";
        assert_uncached("let-twice", &[("main.scad", shadowed)]);
    }

    #[test]
    fn audit_builtins_hull_fill_roof_and_safe_code_stay_cacheable() {
        for (label, text) in [
            ("Y", "hull() { cube(1); translate([2,0,0]) cube(1); }\n"),
            ("fill", "fill() square(1);\n"),
            ("roof", "roof() square(1);\n"),
            ("k1", "cube(rands(1,2,1,42)[0]); // text(\"x\")\n"),
            ("k2", "echo(\"text(\\\"a\\\") import(x)\"); cube(1);\n"),
            (
                "k3",
                "function f(style=\"default\") = style == \"random\" && rands(0,1,1)[0] < 2 ? 1 : 2; cube(f());\n",
            ),
            ("k4", "module unused() { text(\"a\"); } cube(1);\n"),
        ] {
            assert!(
                audit_key(label, &[("main.scad", text)], &[]).is_some(),
                "{label}: deterministic source lost its cache key: {text}"
            );
        }
    }

    fn validation(project: &std::path::Path) -> super::Validation<'_> {
        super::Validation {
            project,
            model: scad_core::model::Model::default(),
            build: project.join("build"),
            openscad: "openscad".into(),
            backend: "Manifold".into(),
            mode: "--all".into(),
            output: Outcome::new(Verdict::Pass(Checked::new(1).unwrap()), Vec::new()),
            coverage: [0; 6],
            cascade: false,
            rejected_by: None,
            checks: serde_json::Map::new(),
            declaration_errors: Vec::new(),
            meshes: crate::mesh_assets::MeshAssets::default(),
            step_directory: None,
            step_unavailable: false,
            pre_rendered: std::collections::BTreeMap::new(),
            render_tool_failure: false,
            render_total: 0,
            render_reused: 0,
            checker_total: 0,
            checker_reused: 0,
            pending_records: Vec::new(),
            announced: Vec::new(),
            openscad_version: None,
            assembly_sequence_seconds: 0,
            run_started: std::time::Instant::now(),
            gate_started: std::time::Instant::now(),
            render_nanos_at_run_start: 0,
            render_nanos_at_gate_start: 0,
            gate_timings: std::collections::BTreeMap::new(),
            reused_at_gate_start: 0,
        }
    }

    #[test]
    fn validation_finish_reports_two_judged_passes_and_preserves_fail_precedence() {
        let root = scratch("validation-checked-count");
        let mut run = validation(&root);
        run.mode = "single-part mode".into();
        run.announce("first", super::Status::Pass, "");
        run.announce("second", super::Status::Pass, "");
        let result = run.finish(
            Value::Null,
            serde_json::Map::new(),
            serde_json::Map::new(),
            false,
            None,
        );
        assert_eq!(result.verdict, Verdict::Pass(Checked::new(2).unwrap()));

        let mut failed_run = validation(&root);
        failed_run.mode = "single-part mode".into();
        failed_run.announce("first", super::Status::Pass, "");
        failed_run.announce("second", super::Status::Pass, "");
        failed_run.announce("failure", super::Status::Fail, "");
        let failed = failed_run.finish(
            Value::Null,
            serde_json::Map::new(),
            serde_json::Map::new(),
            false,
            None,
        );
        assert_eq!(failed.verdict, Verdict::Fail);
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn receipt_write_failure_degrades_done_validation() {
        let root = scratch("validation-done-receipt-failure");
        fs::create_dir_all(root.join("build/.validation_state.json")).unwrap();
        let result = validation(&root).finish(
            Value::Null,
            serde_json::Map::new(),
            serde_json::Map::new(),
            false,
            None,
        );
        assert_eq!(result.verdict, Verdict::Degraded("receipt".into()));
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn finish_reports_pass_and_done_summaries_and_snapshot_failure_downgrades_pass() {
        let root = scratch("validation-verdict-summary");
        let mut passing = validation(&root);
        passing.mode = "single-part mode".into();
        passing.announce("dimensions", super::Status::Pass, "measured");
        let passed = passing.finish(
            Value::Null,
            serde_json::Map::new(),
            serde_json::Map::new(),
            false,
            None,
        );
        assert_eq!(passed.verdict, Verdict::Pass(Checked::new(1).unwrap()));
        assert!(
            passed
                .lines
                .iter()
                .any(|line| line.starts_with("All executed checks passed (1 passed"))
        );

        let empty = validation(&root);
        let done = empty.finish(
            Value::Null,
            serde_json::Map::new(),
            serde_json::Map::new(),
            false,
            None,
        );
        assert_eq!(done.verdict, Verdict::Done);
        assert!(
            done.lines
                .iter()
                .any(|line| line == "No checks were judged.")
        );

        let mut snapshot_failed = validation(&root);
        snapshot_failed.announce("dimensions", super::Status::Pass, "measured");
        let failed_snapshot = snapshot_failed.finish(
            Value::Null,
            serde_json::Map::new(),
            serde_json::Map::new(),
            false,
            Some(&[root.join("missing-render.stl")]),
        );
        assert_eq!(failed_snapshot.verdict, Verdict::Degraded("receipt".into()));
        assert!(
            failed_snapshot
                .lines
                .iter()
                .any(|line| { line.contains("receipt") && line.contains("INCONCLUSIVE") })
        );
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn line_failure_is_kept_alongside_claimed_pass_records() {
        let root = scratch("line-status-record");
        let mut run = validation(&root);
        run.announced.push((
            "dimensions".into(),
            super::Status::Fail,
            vec![json!({"id":"formula measurement","check":"dimensions","verdict":"PASS","evidence_class":"MEASURED"})],
        ));
        let records = run.records(None);
        assert!(
            records
                .iter()
                .any(|r| r["id"] == "validate dimensions" && r["verdict"] == "FAIL")
        );
        assert!(
            records
                .iter()
                .any(|r| r["id"] == "formula measurement" && r["verdict"] == "PASS")
        );
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn missing_assembly_announces_mechanics_once_after_cascade_skip() {
        let root = scratch("missing-assembly-mechanics");
        fs::create_dir_all(&root).unwrap();
        fs::write(root.join("joints.json"), r#"{"motion":[{"id":"slide"}]}"#).unwrap();
        let mut run = validation(&root);
        run.cascade = true;
        run.reject_expensive("dimensions", "cheap check failed");
        run.assembly(&[], 0);
        let mechanics = run
            .announced
            .iter()
            .filter(|(check, _, _)| check == "mechanics")
            .collect::<Vec<_>>();
        assert_eq!(mechanics.len(), 1);
        assert!(mechanics[0].1 == super::Status::Skipped);
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn empty_motion_values_are_not_declared_motion() {
        let root = scratch("empty-motion-values");
        fs::create_dir_all(&root).unwrap();
        for motion in ["null", "false", "[]", "{}", "\"\"", "0"] {
            fs::write(root.join("joints.json"), format!("{{\"motion\":{motion}}}")).unwrap();
            assert!(!super::motion_declared(&root), "motion={motion}");
        }
        for motion in ["true", "[0]", "{\"id\":\"slide\"}", "\"slide\"", "1"] {
            fs::write(root.join("joints.json"), format!("{{\"motion\":{motion}}}")).unwrap();
            assert!(super::motion_declared(&root), "motion={motion}");
        }
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn cascade_rejection_keeps_the_first_cheap_failure_and_logs_it_once() {
        let root = scratch("first-cascade-rejection");
        let mut run = validation(&root);
        run.cascade = true;
        run.reject_expensive("dimensions", "cheap part check failed");
        run.reject_expensive("collisions", "collision check failed");
        assert_eq!(
            run.rejected_by.as_ref().map(|(check, _)| check.as_str()),
            Some("dimensions")
        );
        assert_eq!(
            run.output
                .lines
                .iter()
                .filter(|line| line.starts_with("VARIANT_REJECTED "))
                .count(),
            1
        );
        assert!(run.output.lines[0].contains("rejected by dimensions:"));
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn receipt_source_closure_tracks_inline_include_import_and_surface() {
        let root = scratch("source-closure");
        fs::create_dir_all(root.join("parts")).unwrap();
        let main = root.join("parts/main.scad");
        fs::write(
            &main,
            "cube(1); include <helper.scad>; import(\"mesh.stl\"); surface(file=\"slice.dat\");\n",
        )
        .unwrap();
        for file in ["helper.scad", "mesh.stl", "slice.dat"] {
            fs::write(root.join("parts").join(file), "input\n").unwrap();
        }
        for file in ["UPPER.STL", "model.CSG"] {
            fs::write(root.join("parts").join(file), "input\n").unwrap();
        }
        for extension in ["stl", "csg"] {
            let files = super::tree_files(&root, extension);
            assert!(files.iter().any(|path| path.file_name().unwrap()
                == if extension == "stl" {
                    "UPPER.STL"
                } else {
                    "model.CSG"
                }));
        }
        let closure = super::input_sources(&root, std::slice::from_ref(&main));
        assert_eq!(closure.len(), 4);
        assert!(closure.contains(&main.canonicalize().unwrap()));
        for file in ["helper.scad", "mesh.stl", "slice.dat"] {
            assert!(
                closure.contains(&root.join("parts").join(file).canonicalize().unwrap()),
                "{file}"
            );
        }
        fs::create_dir_all(root.join("nested/specs")).unwrap();
        fs::create_dir_all(root.join("codex-fixtures/input")).unwrap();
        fs::create_dir_all(root.join("build")).unwrap();
        fs::write(root.join("nested/specs/limits.json"), "{}\n").unwrap();
        fs::write(root.join("codex-fixtures/input/never-read.json"), "{}\n").unwrap();
        fs::write(root.join("build/.validation_state.json"), "{}\n").unwrap();
        let json_files = super::tree_files(&root, "json");
        assert!(json_files.contains(&root.join("nested/specs/limits.json")));
        assert!(
            !json_files
                .iter()
                .any(|path| path.starts_with(root.join("codex-fixtures")))
        );
        assert!(
            !json_files
                .iter()
                .any(|path| path.ends_with(".validation_state.json"))
        );
        for excluded in [".claude", "node_modules", "target"] {
            fs::create_dir_all(root.join(excluded)).unwrap();
            fs::write(root.join(excluded).join("ignored.json"), "{}\n").unwrap();
        }
        let json_files = super::tree_files(&root, "json");
        assert!(json_files.iter().all(|path| {
            ![".claude", "node_modules", "target"]
                .iter()
                .any(|excluded| path.starts_with(root.join(excluded)))
        }));
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn receipt_source_closure_parses_import_arguments_and_external_paths() {
        let root = scratch("source-closure-arguments");
        fs::create_dir_all(root.join("parts")).unwrap();
        let main = root.join("parts/main.scad");
        let external = root.with_extension("shared.scad");
        fs::write(&external, "cube(1);\n").unwrap();
        fs::write(
            &main,
            format!(
                "import(\"a.stl\", convexity=3); import(file=\"b.stl\", center=true); include <../../{}>;\n",
                external.file_name().unwrap().to_string_lossy()
            ),
        )
        .unwrap();
        for file in ["a.stl", "b.stl"] {
            fs::write(root.join("parts").join(file), "mesh\n").unwrap();
        }
        let closure = super::input_sources(&root, std::slice::from_ref(&main));
        for path in [
            main,
            root.join("parts/a.stl"),
            root.join("parts/b.stl"),
            external,
        ] {
            assert!(
                closure.contains(&path.canonicalize().unwrap()),
                "{}",
                path.display()
            );
        }
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn receipt_source_snapshot_tracks_scad_libraries_from_text_lock_and_includes() {
        let root = scratch("library-source-closure");
        let library_root = root.join("openscad-libraries");
        fs::create_dir_all(root.join("parts")).unwrap();
        fs::create_dir_all(library_root.join("BOSL2/submodules")).unwrap();
        fs::write(root.join("parts/main.scad"), "include <BOSL2/std.scad>\n").unwrap();
        fs::write(root.join("libs.lock"), "BOSL2 2.0.782\n").unwrap();
        fs::write(library_root.join("BOSL2/std.scad"), "module std() {}\n").unwrap();
        fs::write(
            library_root.join("BOSL2/submodules/math.scad"),
            "function helper() = 1;\n",
        )
        .unwrap();
        let files = super::library_sources_from_roots(
            &std::collections::BTreeSet::from(["BOSL2".to_owned()]),
            &[library_root.join("BOSL2").parent().unwrap().to_path_buf()],
        );
        assert_eq!(files.len(), 2);
        assert!(files.contains(&library_root.join("BOSL2/std.scad")));
        assert!(files.contains(&library_root.join("BOSL2/submodules/math.scad")));
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn snapshot_key_hash_resolves_library_keys_against_library_roots() {
        let root = scratch("library-snapshot-key");
        let project = root.join("project");
        let library_root = root.join("libraries");
        fs::create_dir_all(&project).unwrap();
        fs::create_dir_all(library_root.join("BOSL2/submodules")).unwrap();
        let library_file = library_root.join("BOSL2/submodules/math.scad");
        fs::write(&library_file, "function helper() = 1;\n").unwrap();
        let digest = super::hash(&library_file).unwrap();
        assert_eq!(
            super::snapshot_key_hash(
                &project,
                std::slice::from_ref(&library_root),
                "lib:BOSL2/submodules/math.scad"
            ),
            Some(digest.clone())
        );
        fs::write(&library_file, "function helper() = 2;\n").unwrap();
        assert_ne!(
            super::snapshot_key_hash(
                &project,
                std::slice::from_ref(&library_root),
                "lib:BOSL2/submodules/math.scad"
            ),
            Some(digest)
        );
        let _ = fs::remove_dir_all(root);
    }

    // #109 item 5: the per-part key holds the build identity and reads no source tree at run time.
    #[test]
    fn per_part_key_is_keyed_by_the_build_identity() {
        let root = scratch("build-identity");
        let source = root.join("part.scad");
        let stl = root.join("part.stl");
        fs::write(&source, "cube(1);\n").unwrap();
        fs::write(&stl, b"mesh").unwrap();
        let key =
            |identity| super::verdict_cache_key_for_identity("check_a", &stl, &source, identity);
        assert_ne!(
            key("gaaaa"),
            key("gbbbb"),
            "another build reused the verdict"
        );
        assert_eq!(
            verdict_cache_key("check_a", &stl, &source),
            key(crate::build_identity().unwrap())
        );
        let _ = fs::remove_dir_all(root);
    }

    // #109 item 4: the motion sweep key holds the BOSL2 that OpenSCAD resolves.
    #[test]
    fn bosl2_identity_tracks_resolved_library_files_and_openscadpath() {
        let root = scratch("bosl2");
        let (first, second) = (root.join("first"), root.join("second"));
        fs::create_dir_all(first.join("BOSL2")).unwrap();
        fs::create_dir_all(second.join("BOSL2")).unwrap();
        fs::write(
            first.join("BOSL2/std.scad"),
            "include <BOSL2/version.scad>\n",
        )
        .unwrap();
        fs::write(
            first.join("BOSL2/version.scad"),
            "BOSL_VERSION = [2,0,1];\n",
        )
        .unwrap();
        fs::write(
            first.join("BOSL2/gears.scad"),
            "function gear_dist() = 1;\n",
        )
        .unwrap();
        let roots = vec![first.clone(), second.clone()];
        let id = || super::bosl2_identity_in(&roots, "first").unwrap();
        let initial = id();
        fs::write(
            first.join("BOSL2/version.scad"),
            "BOSL_VERSION = [2,0,2];\n",
        )
        .unwrap();
        assert_ne!(
            initial,
            id(),
            "an included BOSL2 file edit reused the sweep"
        );
        let edited = id();
        fs::write(
            first.join("BOSL2/gears.scad"),
            "function gear_dist() = 2;\n",
        )
        .unwrap();
        assert_ne!(edited, id(), "a gears.scad edit reused the sweep");
        assert_ne!(id(), super::bosl2_identity_in(&roots, "other").unwrap());
        // An earlier search root shadowing gears.scad resolves to a different file.
        let resolved = id();
        fs::write(second.join("BOSL2/gears.scad"), "x = 1;\n").unwrap();
        let shadowed = vec![second.clone(), first.clone()];
        assert_ne!(Some(resolved), super::bosl2_identity_in(&shadowed, "first"));
        assert_eq!(super::bosl2_identity_in(&[root.join("none")], ""), None);
        let _ = fs::remove_dir_all(root);
    }

    // #109 item 1: the version term of both verdict caches is this build, not the library's 0.1.0.
    #[test]
    fn cache_version_term_is_the_build_identity_not_the_library_version() {
        let root = scratch("identity");
        let stl = root.join("a.stl");
        fs::write(&stl, b"mesh").unwrap();
        let current =
            super::assembly_verdict_cache_key("collisions", std::slice::from_ref(&stl), &[], &[]);
        assert!(current.is_some());
        assert_ne!(
            current,
            assembly_verdict_cache_key_for_version(
                "collisions",
                &[stl],
                &[],
                &[],
                env!("CARGO_PKG_VERSION")
            ),
            "a new checker build must not reuse verdicts keyed by the constant library version"
        );
        let _ = fs::remove_dir_all(root);
    }

    // #109 item 2: the silhouette reference image is an input of check_silhouette.
    #[test]
    fn verdict_key_tracks_silhouette_reference_image() {
        let root = scratch("silhouette");
        let source = root.join("part.scad");
        let stl = root.join("part.stl");
        let reference = root.join("ref.pgm");
        fs::write(&source, "// SILHOUETTE: front ref.pgm >= 0.8\ncube(1);\n").unwrap();
        fs::write(&stl, b"mesh").unwrap();
        fs::write(&reference, b"P2 1 1 255 0\n").unwrap();
        let key = || verdict_cache_key("check_silhouette", &stl, &source).unwrap();
        let first = key();
        fs::write(&reference, b"P2 1 1 255 255\n").unwrap();
        let edited = key();
        assert_ne!(
            first, edited,
            "a changed reference image reused the verdict"
        );
        fs::remove_file(&reference).unwrap();
        let absent = key();
        assert_ne!(
            first, absent,
            "a deleted reference image reused the verdict"
        );
        assert_ne!(edited, absent);
        let _ = fs::remove_dir_all(root);
    }

    // #109 item 6: sensitivity FAIL records name dependent parts from every parts/*.scad.
    #[test]
    fn sensitivity_verdict_key_tracks_the_parts_folder() {
        let root = scratch("sensitivity");
        let source = root.join("a.scad");
        let sibling = root.join("b.scad");
        let stl = root.join("a.stl");
        fs::write(&source, "// SENSITIVE_TO: W\nW = 1;\ncube(1);\n").unwrap();
        fs::write(&sibling, "cube(1);\n").unwrap();
        fs::write(&stl, b"mesh").unwrap();
        let key = |name| verdict_cache_key(name, &stl, &source).unwrap();
        let (sensitivity, dimensions) = (key("check_sensitivity"), key("check_dimensions"));
        fs::write(&sibling, "cube(W);\n").unwrap();
        assert_ne!(sensitivity, key("check_sensitivity"), "sibling edit reused");
        fs::write(root.join("c.scad"), "cube(W);\n").unwrap();
        let added = key("check_sensitivity");
        fs::remove_file(root.join("c.scad")).unwrap();
        assert_ne!(added, key("check_sensitivity"), "new part file reused");
        assert_eq!(
            dimensions,
            key("check_dimensions"),
            "siblings are no dimensions input"
        );
        let _ = fs::remove_dir_all(root);
    }

    // #109 item 9: fields are length-prefixed, so a byte moving between them changes the key.
    #[test]
    fn verdict_key_fields_are_length_prefixed() {
        let root = scratch("prefix");
        let source = root.join("part.scad");
        fs::write(&source, "cube(1);\n").unwrap();
        let (one, two) = (root.join("one.stl"), root.join("two.stl"));
        fs::write(&one, b"Bmesh").unwrap();
        fs::write(&two, b"mesh").unwrap();
        assert_ne!(
            verdict_cache_key("check_a", &one, &source).unwrap(),
            verdict_cache_key("check_aB", &two, &source).unwrap()
        );
        let _ = fs::remove_dir_all(root);
    }

    // #109 item 8: a FAIL whose step was NOT CHECKED because OpenSCAD timed out is transient.
    #[test]
    fn cache_never_persists_an_outcome_with_a_timed_out_step() {
        let fail = Outcome::new(
            Verdict::Fail,
            vec![
                "FAIL: motion sweep".into(),
                "NOT CHECKED: centre distance a<->b -- gear_dist() unavailable (OpenSCAD timed out)"
                    .into(),
            ],
        );
        assert!(!cacheable_outcome(&fail));
        assert!(cacheable_outcome(&Outcome::new(
            Verdict::Fail,
            vec!["FAIL: motion sweep".into()]
        )));
    }

    // #109 item 3: per-part Usage / Inconclusive / Degraded outcomes are neither stored nor reused.
    #[test]
    fn per_part_cache_never_stores_or_reuses_transient_outcomes() {
        let root = scratch("transient");
        let source = root.join("part.scad");
        let stl = root.join("part.stl");
        fs::write(&source, "cube(1);\n").unwrap();
        fs::write(&stl, b"mesh").unwrap();
        let mut run = validation(&root);
        for (name, verdict) in [
            ("check_a", Verdict::Usage("reference not found".into())),
            ("check_b", Verdict::Inconclusive("gauge".into())),
            ("check_c", Verdict::Degraded("OpenSCAD timed out".into())),
        ] {
            let mut calls = 0;
            run.cached_checker(name, &stl, &source, || {
                calls += 1;
                Outcome::new(verdict.clone(), Vec::new())
            });
            run.cached_checker(name, &stl, &source, || {
                calls += 1;
                Outcome::new(Verdict::Pass(Checked::new(1).unwrap()), Vec::new())
            });
            assert_eq!(calls, 2, "{name}: {verdict:?} was reused");
        }
        // A planted transient entry under the right key is not served either.
        let key = verdict_cache_key("check_d", &stl, &source).unwrap();
        let id = format!(
            "{:x}",
            <sha2::Sha256 as sha2::Digest>::digest(stl.to_string_lossy().as_bytes())
        );
        let entry = root.join(format!("build/.cache/verdict/check_d_{id}.json"));
        fs::create_dir_all(entry.parent().unwrap()).unwrap();
        let usage = Outcome::new(Verdict::Usage("stale".into()), Vec::new());
        fs::write(
            &entry,
            serde_json::to_vec(&json!({"key": key, "outcome": outcome_to_json(&usage)})).unwrap(),
        )
        .unwrap();
        let mut ran = false;
        run.cached_checker("check_d", &stl, &source, || {
            ran = true;
            Outcome::new(Verdict::Pass(Checked::new(1).unwrap()), Vec::new())
        });
        assert!(ran, "a stored Usage outcome was reused");
        // Positive control: the PASS just stored is reused.
        let mut ran = false;
        run.cached_checker("check_d", &stl, &source, || {
            ran = true;
            Outcome::new(Verdict::Pass(Checked::new(1).unwrap()), Vec::new())
        });
        assert!(!ran, "PASS was not reused");
        let _ = fs::remove_dir_all(root);
    }

    // #109 item 9: an input edited while the checker runs (editor save) must not be stored under
    // the key computed before the run.
    #[test]
    fn per_part_cache_skips_the_store_when_inputs_change_during_the_check() {
        let root = scratch("race");
        let source = root.join("part.scad");
        let stl = root.join("part.stl");
        fs::write(&source, "cube(1);\n").unwrap();
        fs::write(&stl, b"mesh").unwrap();
        let mut run = validation(&root);
        run.cached_checker("check_dimensions", &stl, &source, || {
            fs::write(&source, "cube(2);\n").unwrap();
            Outcome::new(Verdict::Fail, vec!["FAIL: judged cube(2)".into()])
        });
        fs::write(&source, "cube(1);\n").unwrap();
        let mut ran = false;
        run.cached_checker("check_dimensions", &stl, &source, || {
            ran = true;
            Outcome::new(Verdict::Pass(Checked::new(1).unwrap()), Vec::new())
        });
        assert!(
            ran,
            "a verdict judged on edited inputs was stored under the old key"
        );
        let _ = fs::remove_dir_all(root);
    }
}

fn env_string(name: &str, fallback: &str) -> String {
    env::var(name)
        .ok()
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| fallback.into())
}

fn same_assembly_geometry(
    assets: &mut MeshAssets,
    assembly: &Path,
    positioned: &[PathBuf],
) -> io::Result<bool> {
    let full = assets.load(assembly)?;
    let full_prepared = assets.prepared(assembly, &full).map_err(io::Error::other)?;
    let expected = full.metrics();
    let expected_bounds = expected
        .bounds
        .ok_or_else(|| io::Error::other("empty assembly mesh"))?;
    for path in positioned {
        let part = assets.load(path)?;
        let measured = part.metrics();
        let bounds = measured
            .bounds
            .ok_or_else(|| io::Error::other("empty positioned mesh"))?;
        if !bounds
            .iter()
            .flatten()
            .zip(expected_bounds.iter().flatten())
            .all(|(a, b)| (a - b).abs() < 0.01)
        {
            continue;
        }
        let full_volume = expected.volume.abs();
        let part_volume = measured.volume.abs();
        let tolerance = 1e-6 * full_volume.max(part_volume).max(1.0);
        if (full_volume - part_volume).abs() > tolerance {
            continue;
        }
        let part_prepared = assets.prepared(path, &part).map_err(io::Error::other)?;
        let difference = scad_mesh::boolean::symmetric_difference_volume(
            &full_prepared,
            full_volume,
            &part_prepared,
            part_volume,
        )
        .map_err(|error| io::Error::other(error.to_string()))?;
        if difference.abs() <= tolerance {
            return Ok(true);
        }
    }
    Ok(false)
}

pub(crate) fn hash(path: &Path) -> Option<String> {
    // A FIFO or device would block here: it has no hash.
    let mut file = scad_mesh::open_regular(path).ok()?;
    let mut digest = Sha256::new();
    let mut buffer = [0; 32768];
    loop {
        let length = file.read(&mut buffer).ok()?;
        if length == 0 {
            return Some(format!("{:x}", digest.finalize()));
        }
        digest.update(&buffer[..length]);
    }
}

fn key(project: &Path, path: &Path) -> String {
    let path = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
    path.strip_prefix(project)
        .unwrap_or(&path)
        .to_string_lossy()
        .replace('\\', "/")
}

fn snapshot_key_hash(project: &Path, roots: &[PathBuf], name: &str) -> Option<String> {
    if let Some(relative) = name.strip_prefix("lib:") {
        return roots
            .iter()
            .map(|root| root.join(relative))
            .find(|path| path.is_file())
            .and_then(|path| hash(&path));
    }
    hash(&project.join(name))
}

fn snapshot(
    project: &Path,
    paths: impl IntoIterator<Item = PathBuf>,
) -> Result<Map<String, Value>, String> {
    paths
        .into_iter()
        .map(|path| {
            let name = key(project, &path);
            let digest = hash(&path).ok_or_else(|| format!("could not hash {name}"))?;
            Ok((name, Value::String(digest)))
        })
        .collect()
}

fn input_sources(project: &Path, chosen: &[PathBuf]) -> BTreeSet<PathBuf> {
    let mut pending = chosen.to_vec();
    let mut visited = BTreeSet::new();
    let include = Regex::new(r#"\b(?:use|include|import|surface)\s*(?:<\s*([^<>]+?)\s*>|[\"']([^\"']+)[\"']|\(\s*([^)]*?)\s*\))"#).ok();
    while let Some(path) = pending.pop() {
        let Ok(path) = canonical(&path) else {
            continue;
        };
        if !visited.insert(path.clone()) {
            continue;
        }
        if is_step_source(&path) {
            continue;
        }
        if let (Some(include), Some(parent), Ok(source)) =
            (&include, path.parent(), fs::read_to_string(&path))
        {
            if parent == project.join("parts")
                && let Some(name) = marker_value(&source, "STEP_SOURCE")
                && let Some(companion) = step_companion(&path, name)
            {
                pending.push(companion);
            }
            for capture in include.captures_iter(&source) {
                let raw = capture
                    .get(1)
                    .or_else(|| capture.get(2))
                    .or_else(|| capture.get(3))
                    .map(|m| m.as_str().trim());
                let Some(raw) = raw else { continue };
                let name = if capture.get(3).is_some() {
                    let args = top_level_args(raw);
                    args.iter()
                        .find_map(|arg| {
                            arg.trim()
                                .strip_prefix("file")
                                .and_then(|tail| tail.trim_start().strip_prefix('='))
                                .and_then(string_literal)
                        })
                        .or_else(|| args.first().and_then(|arg| string_literal(arg)))
                        .unwrap_or_default()
                } else {
                    raw.trim_matches(['\"', '\''])
                };
                if name.is_empty() {
                    continue;
                }
                let dependency = parent.join(name);
                if let Ok(dependency) = canonical(&dependency) {
                    pending.push(dependency);
                }
            }
        }
    }
    visited
}

/// True when an `import()` or `surface()` in `closure` reads a file that `closure` does not list:
/// its name is computed, the file is missing, or the source cannot be parsed.
fn reads_unlisted_file(closure: &BTreeSet<PathBuf>) -> bool {
    closure
        .iter()
        .filter(|path| {
            path.extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("scad"))
        })
        .any(|path| {
            let Ok(text) = fs::read_to_string(path) else {
                return true;
            };
            if !MAYBE_CALL.is_match(&text) {
                return false; // parsing a whole library on every run is slow
            }
            let Some(code) = strip_scad_comments_and_strings(&text) else {
                return true;
            };
            FILE_CALL.find_iter(&code).any(|call| {
                let open = call.end() - 1;
                let listed = matching_delimiter(&code, open, b'(', b')').and_then(|close| {
                    let args = top_level_args(&code[open + 1..close]);
                    let named = args.iter().find_map(|arg| {
                        let value = arg.strip_prefix("file")?.trim_start().strip_prefix('=')?;
                        Some(value.trim())
                    });
                    let hex = named
                        .or_else(|| args.first().copied())?
                        .strip_prefix("__SCAD_STRING_")?
                        .strip_suffix("__")?;
                    let bytes: Option<Vec<u8>> = (0..hex.len())
                        .step_by(2)
                        .map(|i| u8::from_str_radix(hex.get(i..i + 2)?, 16).ok())
                        .collect();
                    let file = path.parent()?.join(String::from_utf8(bytes?).ok()?);
                    canonical(&file).ok().filter(|file| closure.contains(file))
                });
                listed.is_none()
            })
        })
}

fn string_literal(value: &str) -> Option<&str> {
    let value = value.trim();
    let quote = value.as_bytes().first().copied()?;
    if !matches!(quote, b'\'' | b'"') {
        return None;
    }
    let end = value.as_bytes()[1..]
        .iter()
        .position(|byte| *byte == quote)?
        + 1;
    Some(&value[1..end])
}

fn positioned_part_sources(
    project: &Path,
    meshes: &[PathBuf],
    model: &scad_core::model::Model,
) -> BTreeSet<PathBuf> {
    let used_parts = meshes
        .iter()
        .filter_map(|mesh| {
            let instance_name = mesh.file_stem()?.to_str()?;
            model
                .instances
                .iter()
                .find(|instance| instance.id.0 == instance_name)
                .and_then(|instance| instance.part.as_ref())
                .and_then(|part_id| model.parts.iter().find(|part| part.id == *part_id))
                .map(|part| part.scad.clone())
        })
        .collect::<BTreeSet<_>>();
    let parts = used_parts
        .into_iter()
        .map(|source| {
            if source.is_absolute() {
                source
            } else {
                project.join(source)
            }
        })
        .filter(|source| source.is_file())
        .collect::<Vec<_>>();
    input_sources(project, &parts)
}

fn full_render_sources(project: &Path, parts: &[PathBuf]) -> Vec<PathBuf> {
    let mut sources = parts.to_vec();
    let assembly = project.join("assembly.scad");
    if assembly.is_file() {
        sources.push(assembly);
    }
    sources
}

fn full_source_snapshot(
    project: &Path,
    rendered_sources: &[PathBuf],
) -> Result<Map<String, Value>, String> {
    let mut candidates = rendered_sources.to_vec();
    candidates.extend(tree_files(project, "scad"));
    candidates.extend(tree_files(project, "md"));
    candidates.extend(
        ["libs.lock", "limits.lock"]
            .into_iter()
            .map(|name| project.join(name))
            .filter(|path| path.is_file()),
    );
    let libraries = library_sources(project);
    let roots = library_roots();
    let library_paths = input_sources(project, &libraries);
    let mut sources = input_sources(project, &candidates);
    // Only then: a preview or an export written next to the sources must not void the receipt.
    if reads_unlisted_file(&sources) || reads_unlisted_file(&library_paths) {
        for extension in OPENSCAD_IMPORT_EXTENSIONS {
            candidates.extend(tree_files(project, extension));
        }
        sources = input_sources(project, &candidates);
    }
    let mut result = snapshot(project, sources)?;
    for path in library_paths {
        let relative = roots
            .iter()
            .find_map(|root| path.strip_prefix(root).ok())
            .map(|relative| relative.to_string_lossy().replace('\\', "/"))
            .unwrap_or_else(|| path.to_string_lossy().replace('\\', "/"));
        let name = format!("lib:{relative}");
        let digest = hash(&path).ok_or_else(|| format!("could not hash {name}"))?;
        result.insert(name, Value::String(digest));
    }
    Ok(result)
}

fn declaration_input_paths(project: &Path) -> Vec<PathBuf> {
    let mut paths = tree_files(project, "json");
    paths.extend(tree_files(project, "md"));
    paths.extend(
        ["libs.lock", "limits.lock"]
            .into_iter()
            .map(|name| project.join(name))
            .filter(|path| path.is_file()),
    );
    // Empirical stackup distributions read arbitrary text files named by stackup.json.
    for config in tree_files(project, "json")
        .into_iter()
        .filter(|path| path.file_name().is_some_and(|name| name == "stackup.json"))
    {
        let Ok(bytes) = fs::read(&config) else {
            continue;
        };
        let Ok(value) = serde_json::from_slice::<Value>(&bytes) else {
            continue;
        };
        fn collect_samples(value: &Value, out: &mut Vec<String>) {
            match value {
                Value::Object(object) => {
                    if let Some(path) = object.get("samples_file").and_then(Value::as_str) {
                        out.push(path.to_owned());
                    }
                    for value in object.values() {
                        collect_samples(value, out);
                    }
                }
                Value::Array(values) => values.iter().for_each(|value| collect_samples(value, out)),
                _ => {}
            }
        }
        let mut samples = Vec::new();
        collect_samples(&value, &mut samples);
        if let Some(parent) = config.parent() {
            paths.extend(
                samples
                    .into_iter()
                    .map(|name| parent.join(name))
                    .filter(|path| path.is_file()),
            );
        }
    }
    paths.sort();
    paths.dedup();
    paths
}

fn library_roots() -> Vec<PathBuf> {
    let search = env::var_os("OPENSCADPATH");
    let home = env::home_dir();
    env_gate::library_roots(
        search.as_deref(),
        home.as_ref().map(|path| path.as_os_str()),
    )
    .into_iter()
    .filter_map(|root| canonical(&root).ok())
    .collect()
}

fn library_sources(project: &Path) -> Vec<PathBuf> {
    let library_path = Regex::new(r"(?:use|include)\s*<\s*([A-Za-z0-9_-]+)/[^<>]+>").ok();
    let direct_file = Regex::new(r"(?:use|include)\s*<\s*([A-Za-z0-9_.-]+\.scad)\s*>").ok();
    let mut libraries = BTreeSet::new();
    let mut direct_files = BTreeSet::new();
    for source in tree_files(project, "scad") {
        if let (Some(pattern), Ok(text)) = (&library_path, fs::read_to_string(&source)) {
            libraries.extend(
                pattern
                    .captures_iter(&text)
                    .filter_map(|capture| capture.get(1).map(|name| name.as_str().to_owned())),
            );
        }
        if let (Some(pattern), Ok(text)) = (&direct_file, fs::read_to_string(&source)) {
            direct_files.extend(
                pattern
                    .captures_iter(&text)
                    .filter_map(|capture| capture.get(1).map(|name| name.as_str().to_owned())),
            );
        }
    }
    if let Ok(lock) = fs::read_to_string(project.join("libs.lock")) {
        for line in lock.lines() {
            let mut fields = line
                .split('#')
                .next()
                .unwrap_or_default()
                .split_whitespace();
            if let Some(name) = fields.next()
                && fields.next().is_some()
            {
                libraries.insert(name.to_owned());
            }
        }
    }
    let roots = library_roots();
    let mut sources = library_sources_from_roots(&libraries, &roots);
    for root in roots {
        sources.extend(
            direct_files
                .iter()
                .map(|name| root.join(name))
                .filter(|path| path.is_file()),
        );
    }
    sources.sort();
    sources.dedup();
    sources
}

fn library_sources_from_roots(libraries: &BTreeSet<String>, roots: &[PathBuf]) -> Vec<PathBuf> {
    let mut resolved = Vec::new();
    for root in roots {
        for library in libraries {
            let directory = root.join(library);
            if directory.is_dir() {
                resolved.extend(tree_files(&directory, "scad"));
            }
        }
    }
    resolved.sort();
    resolved.dedup();
    resolved
}

fn trusted_rendered_stls(project: &Path, build: &Path) -> Result<Vec<PathBuf>, &'static str> {
    verified_receipt(project, build).map(|(_, paths)| paths)
}

/// The signed `--all` receipt, checked current against SCAD sources, project declarations and
/// rendered STLs, read under the build lock. Any doubt is an error (fail closed).
pub fn current_receipt(project: &Path) -> Result<Value, String> {
    let project = canonical(project).map_err(|_| "project directory is unavailable".to_owned())?;
    let build = build_directory(&project);
    if !build.is_dir() {
        return Err("no validation artifacts".into());
    }
    let _lock =
        lock_build(&project, &build).map_err(|_| "cannot lock validation artifacts".to_owned())?;
    verified_receipt(&project, &build)
        .map(|(record, _)| record)
        .map_err(str::to_owned)
}

/// Serialize validation and approval operations that read or replace project receipts.
///
/// A symlinked lock file (dangling or not) is refused with `ErrorKind::InvalidInput`: opening it
/// would create or lock a file outside the project.
pub fn lock_project(project: &Path) -> io::Result<File> {
    let path = project.join(".scad-check.lock");
    if fs::symlink_metadata(&path).is_ok_and(|meta| meta.file_type().is_symlink()) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("{} is a symlink", path.display()),
        ));
    }
    let lock = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(&path)?;
    lock.lock()?;
    Ok(lock)
}

pub(crate) fn verified_receipt(
    project: &Path,
    build: &Path,
) -> Result<(Value, Vec<PathBuf>), &'static str> {
    let record: Value = fs::read(build.join(".validation_state.json"))
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .filter(receipt_sign::verify)
        .ok_or("no signed validation receipt")?;
    if record["mode"] != "--all" || receipt_sign::assembly_refresh_required(&record) {
        return Err("a fresh full validation receipt is required");
    }
    if record["defines"]
        .as_array()
        .is_some_and(|defines| !defines.is_empty())
    {
        return Err("validation receipt used user supplied OpenSCAD defines");
    }
    let parts = files(&project.join("parts"), "scad");
    let sources = full_source_snapshot(project, &full_render_sources(project, &parts))
        .map_err(|_| "a SCAD source is unreadable")?;
    if record["sources"].as_object() != Some(&sources) {
        return Err("SCAD sources changed after full validation");
    }
    let declaration_paths = declaration_input_paths(project);
    let declarations =
        snapshot(project, declaration_paths).map_err(|_| "a project declaration is unreadable")?;
    if record["declarations"].as_object() != Some(&declarations) {
        return Err("project declarations changed after full validation");
    }
    let stls = record["rendered_stls"]
        .as_object()
        .filter(|entries| !entries.is_empty())
        .ok_or("full validation recorded no usable STL evidence")?;
    let mut paths = Vec::new();
    for (name, digest) in stls {
        let path = project.join(name);
        if path.parent() != Some(build)
            || path.extension().is_none_or(|ext| ext != "stl")
            || hash(&path)
                .as_deref()
                .is_none_or(|current| digest.as_str() != Some(current))
        {
            return Err("an STL changed or disappeared after full validation");
        }
        paths.push(path);
    }
    Ok((record, paths))
}

/// Read and measure the signed run's artifacts under the same lock as validation.
pub(crate) fn check_bores_from_receipt(project: &Path) -> Outcome {
    let unavailable = |reason| {
        Outcome::new(
            Verdict::Degraded("render evidence".into()),
            vec![format!(
                "INCONCLUSIVE bore reachability: {reason}. Run scad-check validate --all."
            )],
        )
    };
    let Ok(project) = canonical(project) else {
        return unavailable("project directory is unavailable");
    };
    let build = build_directory(&project);
    if !build.is_dir() {
        return unavailable("no validation artifacts");
    }
    let Ok(_lock) = lock_build(&project, &build) else {
        return unavailable("cannot lock validation artifacts");
    };
    match trusted_rendered_stls(&project, &build) {
        Ok(paths) => bore_reachability::run(&project.join("bores.json"), &paths),
        Err(reason) => unavailable(reason),
    }
}

fn canonical(path: &Path) -> io::Result<PathBuf> {
    path.canonicalize()
}

fn lock_build(project: &Path, build: &Path) -> io::Result<File> {
    guard_build_path(project, build)?;
    fs::create_dir_all(build)?;
    let lock = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(build.join(".validation-run.lock"))?;
    lock.lock()?;
    Ok(lock)
}

fn write_receipt(path: &Path, receipt: &Value) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let temp = staging_path(path);
    let result = (|| {
        fs::write(&temp, serde_json::to_vec(receipt)?)?;
        receipt_sign::sign(&temp)?;
        fs::rename(&temp, path)
    })();
    if result.is_err() {
        let _ = fs::remove_file(temp);
    }
    result
}

pub fn run(project: &Path, target: Option<&Path>) -> Outcome {
    if env::var_os("SCAD_GEOMETRY_STATS").is_some_and(|value| value == "1") {
        let (mut output, stats) =
            scad_mesh::geometry_stats::measure(|| run_validation(project, target));
        output.lines.push(format!(
            "GEOMETRY_STATS stl_loads={} stl_source_bytes={} decoded_mesh_bytes={} bvh_builds={}",
            stats.stl_loads, stats.stl_source_bytes, stats.decoded_mesh_bytes, stats.bvh_builds
        ));
        return output;
    }
    run_validation(project, target)
}

/// Run validation with user supplied OpenSCAD defines. The values are included in every render
/// command and cache key by `render`.
pub fn run_with_defines(
    project: &Path,
    target: Option<&Path>,
    defines: &[String],
) -> Result<Outcome, String> {
    run_with_options(project, target, defines, None, false)
}

/// Run validation with user defines and an isolated build directory.
pub fn run_with_options(
    project: &Path,
    target: Option<&Path>,
    defines: &[String],
    build_dir: Option<&Path>,
    cascade: bool,
) -> Result<Outcome, String> {
    let state = USER_VALIDATE_DEFINES.get_or_init(|| Mutex::new(Vec::new()));
    let previous = {
        let mut values = state.lock().map_err(|e| e.to_string())?;
        std::mem::replace(&mut *values, defines.to_vec())
    };
    #[cfg(test)]
    let _build_override = set_build_dir_override_for_test(build_dir.map(Path::to_path_buf));
    #[cfg(not(test))]
    let previous_build = {
        let build_state = USER_BUILD_OVERRIDE.get_or_init(|| Mutex::new(None));
        let mut value = build_state.lock().map_err(|e| e.to_string())?;
        std::mem::replace(&mut *value, build_dir.map(Path::to_path_buf))
    };
    let cascade_state = USER_VARIANT_CASCADE.get_or_init(|| Mutex::new(false));
    let previous_cascade = {
        let mut value = cascade_state.lock().map_err(|e| e.to_string())?;
        std::mem::replace(&mut *value, cascade)
    };
    let result = match canonical(project) {
        Ok(root) => validate_build_directory(&root).map(|()| run(project, target)),
        Err(error) => Err(format!("invalid project directory: {error}")),
    };
    *state.lock().map_err(|e| e.to_string())? = previous;
    #[cfg(not(test))]
    {
        *USER_BUILD_OVERRIDE
            .get_or_init(|| Mutex::new(None))
            .lock()
            .map_err(|e| e.to_string())? = previous_build;
    }
    *cascade_state.lock().map_err(|e| e.to_string())? = previous_cascade;
    result
}

pub(crate) fn build_directory(project: &Path) -> PathBuf {
    #[cfg(test)]
    let path = TEST_BUILD_OVERRIDE
        .with(|value| value.borrow().clone())
        .unwrap_or_else(|| PathBuf::from(env_string("BUILD_DIR", "build")));
    #[cfg(not(test))]
    let path = USER_BUILD_OVERRIDE
        .get()
        .and_then(|state| state.lock().ok().and_then(|value| value.clone()))
        .unwrap_or_else(|| PathBuf::from(env_string("BUILD_DIR", "build")));
    if path.is_absolute() {
        path
    } else {
        project.join(path)
    }
}

#[cfg(test)]
pub(crate) struct TestBuildDirOverrideGuard(Option<PathBuf>);

#[cfg(test)]
impl Drop for TestBuildDirOverrideGuard {
    fn drop(&mut self) {
        TEST_BUILD_OVERRIDE.with(|value| *value.borrow_mut() = self.0.take());
    }
}

#[cfg(test)]
pub(crate) fn set_build_dir_override_for_test(path: Option<PathBuf>) -> TestBuildDirOverrideGuard {
    let previous = TEST_BUILD_OVERRIDE.with(|value| value.replace(path));
    TestBuildDirOverrideGuard(previous)
}

#[cfg(test)]
mod build_dir_override_tests {
    use super::*;

    #[test]
    fn build_directory_override_is_local_to_the_test_thread() {
        let project = std::env::temp_dir().join("scad-build-override-thread-local");
        let _override = set_build_dir_override_for_test(Some(PathBuf::from("artifacts")));
        assert_eq!(build_directory(&project), project.join("artifacts"));

        let other_project = project.clone();
        let other_thread = std::thread::spawn(move || build_directory(&other_project));
        assert_eq!(other_thread.join().unwrap(), project.join("build"));
    }
}

fn validate_build_directory(project: &Path) -> Result<(), String> {
    let build = build_directory(project);
    let canonical_project = project.canonicalize().map_err(|error| error.to_string())?;
    if build
        .components()
        .any(|component| matches!(component, std::path::Component::ParentDir))
    {
        return Err("build directory cannot contain a '..' component".into());
    }
    let lexical_build = if build.is_absolute() {
        build.clone()
    } else {
        canonical_project.join(&build)
    };
    let mut cursor = lexical_build.as_path();
    loop {
        if fs::symlink_metadata(cursor).is_ok_and(|metadata| metadata.file_type().is_symlink()) {
            return Err("build directory cannot contain a symlink".into());
        }
        if cursor
            .canonicalize()
            .is_ok_and(|path| path == canonical_project)
        {
            break;
        }
        cursor = cursor.parent().ok_or("invalid build directory")?;
    }
    let mut existing = lexical_build.as_path();
    while !existing.exists() {
        existing = existing
            .parent()
            .ok_or("build directory has no existing parent")?;
    }
    if !existing
        .canonicalize()
        .map_err(|error| error.to_string())?
        .starts_with(&canonical_project)
    {
        return Err("build directory resolves outside the project root".into());
    }
    if lexical_build.exists() {
        let mut pending = vec![lexical_build.clone()];
        while let Some(directory) = pending.pop() {
            for entry in fs::read_dir(&directory).map_err(|error| error.to_string())? {
                let entry = entry.map_err(|error| error.to_string())?;
                let path = entry.path();
                let metadata = fs::symlink_metadata(&path).map_err(|error| error.to_string())?;
                if metadata.file_type().is_symlink() {
                    return Err("build directory cannot contain a symlink".into());
                }
                if metadata.is_dir() {
                    pending.push(path);
                }
            }
        }
    }
    Ok(())
}

fn run_validation(project: &Path, target: Option<&Path>) -> Outcome {
    let project = match canonical(project) {
        Ok(project) if project.is_dir() => project,
        _ => {
            return Outcome::new(
                Verdict::Usage("invalid project directory".into()),
                vec!["CHECK_RESULT env=FAIL".into()],
            )
            .with_stderr(vec![format!(
                "ERROR: project directory is unavailable: {}",
                project.display()
            )]);
        }
    };
    if let Err(error) = validate_build_directory(&project) {
        return Outcome::new(Verdict::Usage("invalid build directory".into()), Vec::new())
            .with_stderr(vec![format!("ERROR: {error}")]);
    }
    let _project_lock = match lock_project(&project) {
        Ok(lock) => lock,
        Err(error) if error.kind() == io::ErrorKind::InvalidInput => {
            return Outcome::new(Verdict::Usage("invalid lock file".into()), Vec::new())
                .with_stderr(vec![format!("ERROR: cannot lock project: {error}")]);
        }
        Err(error) => {
            return Outcome::new(
                Verdict::NotApplicable("not-checked".into()),
                vec![format!("cannot lock project: {error}")],
            );
        }
    };
    // Declaration-only budget checks precede every OpenSCAD process, including --version.
    let all = target.is_none();
    let parts = files(&project.join("parts"), "scad");
    let chosen = if let Some(target) = target {
        if target.extension().is_some_and(|ext| ext == "scad") {
            vec![project.join(target)]
        } else {
            let mut filename = target.as_os_str().to_os_string();
            filename.push(".scad");
            vec![project.join("parts").join(filename)]
        }
    } else {
        full_render_sources(&project, &parts)
    };
    let json_files = [
        "joints.json",
        "behavior.json",
        "attachments.json",
        "scad_tests.json",
        "acceptance.json",
        "budget.json",
        "loads.json",
        "dfm.json",
    ];
    // A declaration that is a FIFO or a device would block the first read: usage error.
    if let Some(name) = json_files
        .iter()
        .find(|name| scad_mesh::is_irregular_input(&project.join(name)))
    {
        return Outcome::new(Verdict::Usage(format!("invalid {name}")), Vec::new())
            .with_stderr(vec![format!("ERROR: {name} is not a regular file")]);
    }
    let budget_path = project.join("budget.json");
    let budget: crate::budget::Budget = if budget_path.exists() {
        match fs::read(&budget_path)
            .ok()
            .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok())
        {
            Some(value) => match crate::budget::Budget::from_value(&value) {
                Ok(budget) => budget,
                Err(reason) => {
                    return Outcome::new(Verdict::Usage("invalid budget.json".into()), Vec::new())
                        .with_stderr(vec![format!("ERROR: invalid budget.json: {reason}")]);
                }
            },
            None => {
                return Outcome::new(Verdict::Usage("invalid budget.json".into()), Vec::new())
                    .with_stderr(vec![
                        "ERROR: invalid budget.json: could not parse JSON".into(),
                    ]);
            }
        }
    } else {
        crate::budget::Budget::default()
    };
    let json_depth = json_files
        .iter()
        .filter_map(|name| fs::read(project.join(name)).ok())
        .filter_map(|bytes| serde_json::from_slice::<Value>(&bytes).ok())
        .map(|value| crate::budget::max_depth(&value, 0))
        .max()
        .unwrap_or(0);
    let motion_count = fs::read(project.join("joints.json"))
        .ok()
        .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok())
        .map(|value| crate::budget::motion_samples(&value))
        .unwrap_or(0);
    let early_limit = if chosen.len() > budget.parts {
        Some(("parts", budget.parts, chosen.len()))
    } else if json_depth > budget.json_nesting_depth {
        Some(("json_nesting_depth", budget.json_nesting_depth, json_depth))
    } else if motion_count > budget.motion_samples {
        Some(("motion_samples", budget.motion_samples, motion_count))
    } else {
        None
    };
    if let Some((name, limit, measured)) = early_limit {
        let detail = format!("{name} limit {limit} exceeded: measured count {measured}");
        let mut outcome = Outcome::new(
            Verdict::Degraded("inconclusive".into()),
            vec![
                "CHECK_RESULT budget=INCONCLUSIVE".into(),
                format!("  -> {detail}"),
            ],
        );
        let mut record = scad_core::record::Record::new(
            "validate budget",
            "budget",
            crate::checker_version(),
            scad_core::record::Judged::Inconclusive,
            scad_core::record::EvidenceClass::Estimated,
        );
        record.assumptions.push(detail);
        let mut records = Vec::new();
        let _ = scad_core::record::push(&record, &mut records);
        outcome.json = Some(json!({"records": records}));
        return outcome;
    }
    let validation_started = Instant::now();
    let render_nanos_at_run_start = crate::process::openscad_process_nanos();
    let openscad = crate::process::openscad().into_os_string();
    let mut gate = env_gate::run(&project, Some(openscad.clone()), env_gate::Mode::Check);
    if !gate.verdict.is_pass() {
        let mut result = gate;
        result.verdict = Verdict::Usage("environment".into());
        return result;
    }
    let openscad_version = match crate::process::run_with_timeout(
        Command::new(&openscad)
            .arg("--version")
            .current_dir(&project),
        crate::process::render_timeout(),
    ) {
        Ok(version) if version.status.success() => {
            let version = format!(
                "{}{}",
                String::from_utf8_lossy(&version.stdout),
                String::from_utf8_lossy(&version.stderr)
            );
            gate.lines.extend(version.lines().map(str::to_owned));
            version.lines().next().map(|line| line.trim().to_owned())
        }
        _ => {
            return Outcome::new(
                Verdict::Usage("OpenSCAD did not start".into()),
                vec!["CHECK_RESULT env=FAIL".into()],
            )
            .with_stderr(vec![format!(
                "ENV_FAIL: unable to run {} --version",
                openscad.to_string_lossy()
            )]);
        }
    };
    let environment_wall_s = validation_started.elapsed().as_secs_f64();
    let build = build_directory(&project);
    let _lock = match lock_build(&project, &build) {
        Ok(lock) => lock,
        Err(error) => {
            return Outcome::new(
                Verdict::Usage("build directory unavailable".into()),
                vec!["CHECK_RESULT env=FAIL".into()],
            )
            .with_stderr(vec![format!(
                "ERROR: could not lock {}: {error}",
                build.display()
            )]);
        }
    };
    let mode = target.map_or_else(
        || "--all".into(),
        |target| target.to_string_lossy().into_owned(),
    );
    let prior_path = build.join(".validation_state.json");
    let previous = fs::read(prior_path)
        .ok()
        .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok())
        .filter(receipt_sign::verify)
        .unwrap_or(Value::Null);
    let mut run = Validation {
        project: &project,
        model: crate::model::instances(&project, None),
        build,
        openscad: openscad.clone(),
        backend: env_string("BACKEND", "Manifold"),
        mode,
        output: gate,
        coverage: [0; 6],
        cascade: USER_VARIANT_CASCADE
            .get()
            .and_then(|v| v.lock().ok().map(|v| *v))
            .unwrap_or(false),
        rejected_by: None,
        checks: Map::from_iter([(
            "env".into(),
            json!({
                "status": "PASS", "version": crate::checker_version()
            }),
        )]),
        declaration_errors: Vec::new(),
        meshes: MeshAssets::default(),
        step_directory: None,
        step_unavailable: false,
        pre_rendered: BTreeMap::new(),
        render_tool_failure: false,
        render_total: 0,
        render_reused: 0,
        checker_total: 0,
        checker_reused: 0,
        pending_records: Vec::new(),
        assembly_sequence_seconds: budget.assembly_sequence_seconds,
        run_started: validation_started,
        gate_started: Instant::now(),
        render_nanos_at_run_start,
        render_nanos_at_gate_start: crate::process::openscad_process_nanos(),
        gate_timings: BTreeMap::from([(
            "env".into(),
            GateTiming {
                wall_s: environment_wall_s,
                ..GateTiming::default()
            },
        )]),
        reused_at_gate_start: 0,
        // env_gate printed its own CHECK_RESULT env=PASS line before this run started.
        announced: vec![("env".into(), Status::Pass, Vec::new())],
        openscad_version,
    };
    // The declaration-only checks above already ran before OpenSCAD was started.
    let mut budget_problem = None;
    let mut budget_unavailable = None;
    let mut csg_max_depth = 0usize;
    let mut csg_boolean_count = 0usize;
    for source in &chosen {
        let name = source.file_name().unwrap_or_default().to_string_lossy();
        let exported = Scratch::new()
            .map_err(|e| e.to_string())
            .and_then(|scratch| {
                let csg = scratch.join(format!("{name}.csg"));
                scratch
                    .export_csg(
                        source,
                        &csg,
                        &user_validate_defines(),
                        crate::process::render_timeout(),
                    )
                    .map_err(|error| match error {
                        crate::scad_render::RenderError::Io(e) => e.to_string(),
                        crate::scad_render::RenderError::TimedOut => {
                            crate::process::timeout_message()
                        }
                        crate::scad_render::RenderError::Failed(e) => e,
                    })?;
                let text = fs::read_to_string(&csg).map_err(|e| e.to_string())?;
                crate::budget::csg_stats(&text).map_err(|e| e.to_string())
            });
        let (depth, bools) = match exported {
            Ok(stats) => stats,
            Err(error) => {
                budget_unavailable
                    .get_or_insert_with(|| format!("CSG export for {name} unavailable: {error}"));
                continue;
            }
        };
        csg_max_depth = csg_max_depth.max(depth);
        csg_boolean_count = csg_boolean_count.saturating_add(bools);
        if depth > budget.csg_nesting_depth {
            budget_problem.get_or_insert_with(|| {
                format!(
                    "csg_nesting_depth limit {} exceeded: measured count {} in {name}",
                    budget.csg_nesting_depth, depth
                )
            });
        }
        if bools > budget.boolean_operations {
            budget_problem.get_or_insert_with(|| {
                format!(
                    "boolean_operations limit {} exceeded: measured count {} in {name}",
                    budget.boolean_operations, bools
                )
            });
        }
    }
    if budget_problem.is_none() {
        budget_problem = budget_unavailable;
    }
    let csg_unavailable = budget_problem
        .as_deref()
        .is_some_and(|detail| detail.starts_with("CSG export for "));
    if let Some(detail) = budget_problem {
        // A measured CSG limit breach takes precedence over unavailable exports from
        // other parts; either result stops before rendering.
        if detail.starts_with("CSG export for ") {
            let mut record = scad_core::record::Record::new(
                "validate budget",
                "budget",
                crate::checker_version(),
                scad_core::record::Judged::Inconclusive,
                scad_core::record::EvidenceClass::Estimated,
            );
            record.assumptions.push(detail.clone());
            let _ = scad_core::record::push(&record, &mut run.pending_records);
            run.announce("budget", Status::Inconclusive, &detail);
        } else {
            let msg = detail.clone();
            let mut outcome = Outcome::new(
                Verdict::Degraded("inconclusive".into()),
                vec![
                    "CHECK_RESULT budget=INCONCLUSIVE".into(),
                    format!("  -> {msg}"),
                ],
            );
            let record = scad_core::record::Record::new(
                "validate budget",
                "budget",
                crate::checker_version(),
                scad_core::record::Judged::Inconclusive,
                scad_core::record::EvidenceClass::Estimated,
            );
            let mut record = record;
            record.assumptions.push(detail.clone());
            let mut records = Vec::new();
            let _ = scad_core::record::push(&record, &mut records);
            outcome.json = Some(json!({"records": records}));
            return outcome;
        }
    }
    if !csg_unavailable {
        let mut budget_record = scad_core::record::Record::new(
            "validate budget",
            "budget",
            crate::checker_version(),
            scad_core::record::Judged::Pass,
            scad_core::record::EvidenceClass::Estimated,
        );
        budget_record.assumptions.push(format!(
        "OpenSCAD evaluated CSG counts: maximum nesting depth {csg_max_depth}; boolean operations {csg_boolean_count}; selected parts {}",
        chosen.len()
    ));
        let mut budget_records = Vec::new();
        let _ = scad_core::record::push(&budget_record, &mut budget_records);
        run.pending_records.extend(budget_records);
        run.announce(
            "budget",
            Status::Pass,
            "complexity is within configured limits",
        );
    }
    let sources = if all {
        full_source_snapshot(&project, &chosen)
    } else {
        let mut candidates = chosen.clone();
        let params = project.join("params.scad");
        if params.is_file() {
            candidates.push(params);
        }
        snapshot(&project, input_sources(&project, &candidates))
    };
    let declarations = snapshot(
        &project,
        if all {
            declaration_input_paths(&project)
        } else {
            Vec::new()
        },
    );
    let (sources, declarations) = match (sources, declarations) {
        (Ok(sources), Ok(declarations)) => (sources, declarations),
        (Err(error), _) | (_, Err(error)) => {
            run.announce("input_snapshot", Status::Fail, &error);
            run.output.verdict = Verdict::Fail;
            run.attach_records(None);
            return run.output;
        }
    };
    let wrappers = sources
        .keys()
        .map(|path| project.join(path))
        .filter(|path| {
            path.extension()
                .is_some_and(|extension| extension == "scad")
                && path
                    .parent()
                    .is_some_and(|parent| parent == project.join("parts"))
        })
        .collect::<Vec<_>>();
    let prepared = run.prepare_step_parts(&wrappers);
    let mut step_status = if prepared.is_empty() {
        Status::Skip
    } else if prepared.values().any(Option::is_none) {
        Status::Fail
    } else {
        Status::Pass
    };
    run.preflight(&parts, if all { &[] } else { &chosen });
    let render_jobs = chosen
        .iter()
        .filter(|source| {
            let assembly = source
                .file_name()
                .is_some_and(|name| name == "assembly.scad");
            let native = canonical(source).ok().and_then(|path| prepared.get(&path));
            !native.is_some_and(Option::is_none) && !(assembly && step_status > Status::Pass)
        })
        .filter_map(|source| {
            let name = source.with_extension("stl").file_name()?.to_owned();
            let destination = run.build.join(name);
            let mut defines = Vec::new();
            if let Some(directory) = &run.step_directory {
                let path = directory.to_string_lossy().replace('\\', "/");
                defines.push(format!(
                    "SCAD_STEP_DIR={}",
                    serde_json::to_string(&path).ok()?
                ));
            }
            Some((source.clone(), destination, defines))
        })
        .collect::<Vec<_>>();
    run.pre_rendered = render_parts_parallel(
        &run.backend,
        &project,
        render_jobs,
        crate::process::render_jobs(),
    );
    let mut render_failed = step_status > Status::Pass;
    let mut per_part = [Status::Skip; 7];
    let mut stls = Vec::new();
    let mut printable = 0;
    for source in &chosen {
        if !source.is_file() {
            run.output.stderr_lines.push(format!(
                "ERROR: {} not found",
                source.strip_prefix(&project).unwrap_or(source).display()
            ));
            render_failed = true;
            continue;
        }
        let assembly = source
            .file_name()
            .is_some_and(|name| name == "assembly.scad");
        let native = canonical(source).ok().and_then(|path| prepared.get(&path));
        if native.is_some_and(Option::is_none) || (assembly && step_status > Status::Pass) {
            continue;
        }
        let (rendered, mesh) = run.part(source, assembly, &mut per_part);
        let mut valid_native = true;
        if let Some(Some(native)) = native {
            let status = match (&rendered, &mesh) {
                (Rendered::Geometry, Some(output)) => {
                    run.absorb(crate::step::run(native, output), Status::Inconclusive)
                }
                _ => Status::Fail,
            };
            step_status = step_status.max(status);
            valid_native = status == Status::Pass;
        }
        render_failed |= rendered == Rendered::Failure;
        if rendered == Rendered::Geometry && valid_native {
            printable += usize::from(!assembly);
            stls.extend(mesh);
        }
    }
    let triangle_count = stls
        .iter()
        .map(|path| crate::budget::stl_triangles(path))
        .sum::<usize>();
    if triangle_count > budget.stl_triangles {
        let detail = format!(
            "stl_triangles limit {} exceeded: measured count {}",
            budget.stl_triangles, triangle_count
        );
        let mut outcome = Outcome::new(
            Verdict::Degraded("inconclusive".into()),
            vec![
                "CHECK_RESULT budget=INCONCLUSIVE".into(),
                format!("  -> {detail}"),
            ],
        );
        let mut record = scad_core::record::Record::new(
            "validate budget",
            "budget",
            crate::checker_version(),
            scad_core::record::Judged::Inconclusive,
            scad_core::record::EvidenceClass::Measured,
        );
        record.measured = Some(scad_core::record::Measured {
            value: triangle_count as f64,
            unit: "triangles".into(),
            uncertainty: None,
            limit: budget.stl_triangles as f64,
            sense: scad_core::record::Sense::AtMost,
        });
        record.derived_from.geometry = stls
            .iter()
            .filter_map(|path| {
                hash(path).map(|sha256| scad_core::record::Geometry {
                    path: path
                        .strip_prefix(&project)
                        .unwrap_or(path)
                        .display()
                        .to_string(),
                    sha256: Some(sha256),
                    repaired: false,
                })
            })
            .collect();
        let mut records = Vec::new();
        let _ = scad_core::record::push(&record, &mut records);
        outcome.json = Some(json!({"records": records}));
        return outcome;
    }
    run.announce("step", step_status, "");
    run.step_unavailable = step_status > Status::Pass;
    render_failed |= run.step_unavailable;
    if all {
        run.announce(
            "render",
            if render_failed {
                Status::Fail
            } else {
                Status::Pass
            },
            "",
        );
        if parts.is_empty() {
            run.output
                .stderr_lines
                .push("ERROR: no parts/*.scad (or parts/*.py) found under the project root -- NOTHING was rendered or checked. Either run this from the project root (the directory that contains parts/ and assembly.scad), or the project has no parts yet. Reporting this as a failure, because a green run that examined nothing is the one verdict worse than a red one.".into());
            if !project.join("parts").is_dir() && project.join("scad/parts").is_dir() {
                run.output.stderr_lines.push(
                    "  -> found scad/parts/ instead. validate_scad.sh operates on the project ROOT: cd scad && bash .../validate_scad.sh --all".into(),
                );
            }
        } else {
            per_part[0] = if render_failed {
                Status::Fail
            } else {
                per_part[0].max(Status::Pass)
            };
        }
    }
    run.announce(PART_CHECKS[0], per_part[0], "");
    if run.cascade
        && let Some((name, _)) = PART_CHECKS
            .into_iter()
            .zip(per_part)
            .find(|(name, status)| {
                matches!(*status, Status::Fail)
                    && matches!(
                        *name,
                        "dimensions" | "features" | "topology" | "connectivity"
                    )
            })
    {
        run.reject_expensive(name, "cheap per-part check failed");
    }
    if all {
        run.combined(&parts, &stls, printable);
    }
    for (name, status) in PART_CHECKS.into_iter().zip(per_part).skip(1) {
        run.announce(name, status, "");
    }
    if all {
        run.advisories(&stls);
    }
    let declaration_status = if run.declaration_errors.is_empty() {
        Status::Pass
    } else {
        Status::Fail
    };
    run.output.stderr_lines.append(&mut run.declaration_errors);
    run.announce("declarations", declaration_status, "");
    let new_inputs = all
        && (files(&project.join("parts"), "scad") != parts
            || files(&project, "json")
                .iter()
                .filter(|file| !file.file_name().is_some_and(is_scad_check_output))
                .any(|file| !declarations.contains_key(&key(&project, file))));
    let inputs_changed = new_inputs
        || sources.iter().chain(&declarations).any(|(file, expected)| {
            expected.as_str() != snapshot_key_hash(&project, &library_roots(), file).as_deref()
        });
    if inputs_changed {
        run.announce(
            "input_snapshot",
            Status::Fail,
            "one or more inputs changed during validation",
        );
    }
    let render_unavailable = render_failed || (all && parts.is_empty());
    run.finish(
        previous,
        sources,
        declarations,
        render_unavailable,
        (all && !render_unavailable && !inputs_changed).then_some(stls.as_slice()),
    )
}

#[cfg(all(test, unix))]
mod build_symlink_guard_tests {
    use super::*;
    use std::os::unix::fs::symlink;

    #[test]
    fn validate_refuses_symlinked_build_directory() {
        let root =
            std::env::temp_dir().join(format!("scad-build-guard-{}", scad_core::unique_suffix()));
        let outside = root.with_extension("outside");
        fs::create_dir_all(&root).unwrap();
        fs::create_dir_all(&outside).unwrap();
        symlink(&outside, root.join("build")).unwrap();
        let canonical_root = root.canonicalize().unwrap();
        assert!(validate_build_directory(&canonical_root).is_err());
        fs::remove_dir_all(root).unwrap();
        fs::remove_dir_all(outside).unwrap();
    }

    #[test]
    fn validate_refuses_parent_component_before_creating_escape_path() {
        let suffix = scad_core::unique_suffix();
        let root = std::env::temp_dir().join(format!("scad-build-parent-{suffix}"));
        fs::create_dir_all(&root).unwrap();
        let escape_name = format!("scad-escape-{suffix}");
        let escape = root.parent().unwrap().join(&escape_name);
        let project = root.canonicalize().unwrap();
        let override_path = PathBuf::from(format!("build/../../{escape_name}"));
        let result = run_with_options(&project, None, &[], Some(&override_path), false);
        assert!(result.is_err());
        assert!(!escape.exists());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn build_path_guard_refuses_any_path_outside_project_root() {
        let root =
            std::env::temp_dir().join(format!("scad-build-outside-{}", scad_core::unique_suffix()));
        fs::create_dir_all(root.join("build")).unwrap();
        let outside = root.with_extension("outside");
        fs::create_dir_all(&outside).unwrap();
        assert!(guard_build_path(&root, &outside.join("artifact.stl")).is_err());
        fs::remove_dir_all(root).unwrap();
        fs::remove_dir_all(outside).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn validate_refuses_symlinked_build_children() {
        use std::os::unix::fs::symlink;
        let root =
            std::env::temp_dir().join(format!("scad-build-child-{}", scad_core::unique_suffix()));
        let outside = root.with_extension("outside");
        fs::create_dir_all(root.join("build")).unwrap();
        fs::create_dir_all(&outside).unwrap();
        for child in [".cache", "verdict", "positioned", "variants"] {
            symlink(&outside, root.join("build").join(child)).unwrap();
            assert!(
                validate_build_directory(&root.canonicalize().unwrap()).is_err(),
                "{child}"
            );
            fs::remove_file(root.join("build").join(child)).unwrap();
        }
        assert_eq!(fs::read_dir(&outside).unwrap().count(), 0);
        fs::remove_dir_all(root).unwrap();
        fs::remove_dir_all(outside).unwrap();
    }
}
