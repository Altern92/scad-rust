use crate::{
    acceptance, assembly_sequence, attachment, bore_reachability, check_assumptions,
    check_connectivity, check_features, check_fits, check_joint_graph, check_limits,
    check_param_context, check_plan, check_proportions, check_relations, check_sensitivity,
    check_service_envelope, check_silhouette, check_stackup, check_topology, collisions,
    dimensions, env_gate, intake, margin_provenance, metal_strength, printability, receipt_sign,
    scad_lint, scad_render::Scratch, strength, subfeature_overlap, validation_log,
};
use regex::Regex;
use scad_core::{ExitMap, Outcome, Verdict};
use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeSet,
    env,
    ffi::OsString,
    fs::{self, File, OpenOptions},
    io,
    path::{Path, PathBuf},
    process::Command,
    sync::atomic::{AtomicU64, Ordering},
};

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

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Status {
    Skip,
    Pass,
    Advisory,
    Inconclusive,
    Fail,
}

impl Status {
    fn label(self) -> &'static str {
        match self {
            Self::Skip => "SKIP",
            Self::Pass => "PASS",
            Self::Advisory => "ADVISORY",
            Self::Inconclusive => "INCONCLUSIVE",
            Self::Fail => "FAIL",
        }
    }
}

struct Validation<'a> {
    project: &'a Path,
    build: PathBuf,
    openscad: OsString,
    backend: String,
    mode: String,
    output: Outcome,
    coverage: [usize; 5],
    declaration_errors: Vec<String>,
}

impl Validation<'_> {
    fn announce(&mut self, check: &str, status: Status, detail: &str) {
        let label = status.label();
        self.coverage[status as usize] += 1;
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
        let status = match outcome.verdict {
            Verdict::Pass if outcome.lines.iter().any(|line| line.starts_with("SKIP")) => {
                Status::Skip
            }
            Verdict::Pass => Status::Pass,
            Verdict::Degraded(_) | Verdict::Inconclusive(_) => degraded,
            Verdict::Fail | Verdict::Usage(_) => Status::Fail,
        };
        self.output.lines.extend(outcome.lines);
        self.output.stderr_lines.extend(outcome.stderr_lines);
        status
    }

    fn check(&mut self, name: &str, outcome: Outcome, degraded: Status) {
        let status = self.absorb(outcome, degraded);
        self.announce(name, status, "");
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
        let result = render(
            &self.openscad,
            &self.backend,
            self.project,
            source,
            destination,
            defines,
        );
        match result {
            Ok((rendered, log)) => {
                self.output.lines.extend(
                    log.lines()
                        .filter(|line| show_render_line(line))
                        .map(str::to_owned),
                );
                if matches!(rendered, Rendered::Failure) {
                    self.output
                        .stderr_lines
                        .push(format!("ERROR: render failed: {}", source.display()));
                }
                rendered
            }
            Err(error) => {
                self.output.stderr_lines.push(format!(
                    "ERROR: render failed for {}: {error}",
                    source.display()
                ));
                Rendered::Failure
            }
        }
    }

    fn preflight(&mut self, parts: &[PathBuf], extra: &[PathBuf]) {
        let project = self.project;
        let params = project.join("params.scad");
        if params.is_file() {
            let result = Scratch::new().and_then(|scratch| {
                let wrapper = scratch.join("preflight.scad");
                let include = params.to_string_lossy().replace('\\', "/");
                fs::write(&wrapper, format!("include <{include}>\ncube(1);\n"))?;
                Ok(self.render(&wrapper, &self.build.join(".analytic_check.stl"), &[]))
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
            Status::Skip,
        );
        self.check("limits", check_limits::check(project, true), Status::Skip);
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
        if !assembly {
            checks[0] =
                checks[0].max(self.absorb(check_connectivity::run(&stl, source), Status::Fail));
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
            ["EXPECTED_BBOX", "EXPECTED_VOLUME", "EXPECTED_MASS"]
                .iter()
                .any(|name| marker_value(&text, name).is_some())
                .then(|| dimensions::run(&stl, source, None, None, None, None, None, 0.005)),
            marker(&text, "EXPECTED_HOLE").then(|| check_features::run(&stl, source, 0.05)),
            marker(&text, "EXPECTED_THROUGH_HOLES").then(|| check_topology::run(&stl, source)),
            marker(&text, "SENSITIVE_TO").then(|| check_sensitivity::run(source, &stl)),
            marker(&text, "PROPORTION").then(|| check_proportions::run(source, &stl)),
            marker(&text, "SILHOUETTE").then(|| check_silhouette::run(source, &stl)),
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
        check: impl FnOnce(&Path, &[PathBuf]) -> Outcome,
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
            self.check(name, check(&path, stls), Status::Fail);
        }
    }

    fn subfeatures(&mut self, parts: &[PathBuf]) {
        let mut status = Status::Skip;
        let dir = self.build.join("subfeatures");
        let exempt = self.project.join("fusions.json");
        for part in parts {
            let text = fs::read_to_string(part).unwrap_or_default();
            let Some(names) = marker_value(&text, "SUBFEATURES") else {
                continue;
            };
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
                        "ERROR: declared subfeature {stem}/{name} rendered no geometry"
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
        self.announce("subfeature_overlap", status, "");
    }

    fn assembly(&mut self, parts: &[PathBuf], printable: usize) -> Vec<PathBuf> {
        let project = self.project;
        let joints = project.join("joints.json");
        let motion = fs::read(&joints)
            .ok()
            .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok())
            .and_then(|value| value.get("motion").cloned())
            .is_some_and(|motion| match motion {
                Value::Null | Value::Bool(false) => false,
                Value::Array(values) => !values.is_empty(),
                Value::Object(values) => !values.is_empty(),
                Value::String(value) => !value.is_empty(),
                Value::Number(value) => value.as_f64() != Some(0.0),
                Value::Bool(true) => true,
            });
        let directory = self.build.join("positioned");
        let assembly = project.join("assembly.scad");
        if !assembly.is_file() {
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
            return files(&directory, "stl");
        }

        // Never feed an earlier run's positioned parts into this run's checks.
        let mut paths = Vec::new();
        let mut removal_failed = false;
        for stale in files(&directory, "stl") {
            if let Err(error) = fs::remove_file(&stale) {
                self.output.stderr_lines.push(format!(
                    "ERROR: could not clear positioned mesh {}: {error}",
                    stale.display()
                ));
                removal_failed = true;
            }
        }
        let mut names: BTreeSet<String> = parts
            .iter()
            .filter_map(|path| path.file_stem()?.to_str().map(str::to_owned))
            .collect();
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
        for name in names {
            if !valid_file_component(&name) {
                continue;
            }
            let mesh = directory.join(format!("{name}.stl"));
            if matches!(
                self.render(
                    &assembly,
                    &mesh,
                    &["MODE=\"part\"".into(), format!("PART={}", json!(name))]
                ),
                Rendered::Geometry
            ) {
                paths.push(mesh);
            }
        }
        let assembly_stl = self.build.join("assembly.stl");
        let only_one = printable <= 1 && !motion;
        let problem = if removal_failed {
            Some("could not clear meshes from an earlier run")
        } else if paths.len() < 2 && !only_one {
            Some("fewer than two positioned parts rendered via MODE=part")
        } else if paths.len() > 1 && assembly_stl.is_file() {
            match same_assembly_extent(&assembly_stl, &paths) {
                Ok(false) => None,
                Ok(true) => Some(
                    "a positioned part has the assembly's bounding box; check the MODE/PART switch",
                ),
                Err(_) => Some("could not measure positioned mesh extents"),
            }
        } else {
            None
        };
        if let Some(detail) = problem {
            self.announce("collisions", Status::Inconclusive, detail);
            let bad_switch = detail.contains("bounding box") || detail.contains("extents");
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
        self.check(
            "collisions",
            collisions::run(&paths, 0.0, declared_contacts, false, 0.05, 0.2),
            Status::Fail,
        );
        if joints.is_file() || project.join("attachments.json").is_file() {
            let status = self.absorb(
                check_joint_graph::run(project, Some(&directory)),
                Status::Fail,
            );
            if status == Status::Skip {
                self.output
                    .lines
                    .push("CHECK_RESULT contact_geometry=SKIP".into());
            } else {
                self.announce("contact_geometry", status, "");
            }
        } else {
            self.output
                .lines
                .push("CHECK_RESULT contact_geometry=SKIP".into());
        }
        self.check(
            "assembly_sequence",
            assembly_sequence::run(project, Some(&directory), None, 0.05, 60.0),
            Status::Inconclusive,
        );
        self.check(
            "fits",
            check_fits::run(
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
            ),
            Status::Fail,
        );
        if motion {
            self.check(
                "mechanics",
                crate::motion_sweep::run(&joints, &paths, None, None),
                Status::Fail,
            );
        } else {
            self.announce("mechanics", Status::Skip, "no motion declared");
        }
        paths
    }

    fn combined(&mut self, parts: &[PathBuf], stls: &[PathBuf], printable: usize) {
        let project = self.project;
        self.check(
            "joints",
            check_joint_graph::run(project, None),
            Status::Fail,
        );
        let behavior = project.join("behavior.json");
        if behavior.is_file() {
            self.check(
                "behavior",
                crate::behavior::run(project, &behavior, &[]),
                Status::Fail,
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
            bore_reachability::run,
        );
        self.mesh_declaration(
            "attachment",
            "attachments.json",
            stls,
            Status::Inconclusive,
            attachment::run,
        );
        self.subfeatures(parts);
        let positioned = self.assembly(parts, printable);
        self.mesh_declaration(
            "fasteners",
            "fasteners.json",
            &positioned,
            Status::Inconclusive,
            |file, paths| crate::fasteners::run(project, file, paths),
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
        self.check(
            "strength",
            strength::run(project, &fasteners, &loads, &positioned),
            if inserts { Status::Fail } else { Status::Skip },
        );
        self.check(
            "stackup",
            check_stackup::run(project, &project.join("stackup.json")),
            Status::Skip,
        );
        self.check(
            "metal",
            metal_strength::run(project, &project.join("metal_loads.json")),
            Status::Skip,
        );
        self.check(
            "relations",
            check_relations::run(project, &project.join("relations.json")),
            Status::Skip,
        );
    }

    fn advisories(&mut self, stls: &[PathBuf]) {
        let project = self.project;
        let printable_meshes = stls
            .iter()
            .filter(|mesh| mesh.file_name().is_none_or(|name| name != "assembly.stl"));
        let checked_printability = printable_meshes.clone().next().is_some();
        for mesh in printable_meshes {
            self.absorb(
                printability::run(mesh, [0.0, 0.0, 1.0], 45.0, 0.4, None, 1500, 0.05),
                Status::Advisory,
            );
        }
        self.announce(
            "printability",
            if checked_printability {
                Status::Advisory
            } else {
                Status::Skip
            },
            "see the per-part printability findings",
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

    fn finish(
        mut self,
        previous: Value,
        sources: Map<String, Value>,
        declarations: Map<String, Value>,
        other_failure: bool,
    ) -> Outcome {
        let [skip, pass, advisory, inconclusive, fail] = self.coverage;
        let suffix = if self.mode == "--all" {
            ""
        } else {
            ", single-part mode"
        };
        self.output.verdict = if fail > 0 || other_failure {
            Verdict::Fail
        } else if inconclusive > 0 {
            Verdict::Degraded("inconclusive".into())
        } else {
            Verdict::Pass
        };
        let verdict = match self.output.verdict {
            Verdict::Pass => "PASS",
            Verdict::Fail => "FAIL",
            _ => "INCONCLUSIVE",
        };
        let mode = self.mode.clone();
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
            "when": validation_log::utc_timestamp(), "mode": mode, "verdict": verdict,
            "coverage": {"passed": pass, "failed": fail, "not_applicable": skip, "inconclusive": inconclusive, "advisory": advisory},
            "sources": sources, "libs": libraries,
        });
        let prior_locked = previous.get("limits_locked").and_then(Value::as_bool) == Some(true);
        if mode == "--all" {
            record["declarations"] = Value::Object(declarations);
            record["skill"] = json!(concat!("scad-rust-", env!("CARGO_PKG_VERSION")));
            record["limits_locked"] =
                json!(self.project.join("limits.lock").is_file() || prior_locked);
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
            if previous["mode"] == "--all" {
                let last_single = json!({"when": record["when"], "mode": mode, "verdict": verdict});
                record = previous;
                record["last_single"] = last_single;
            }
            record["sources"] = Value::Object(merged);
        }
        if let Err(error) = write_receipt(&self.build.join(".validation_state.json"), &record) {
            self.announce(
                "receipt",
                Status::Inconclusive,
                &format!("could not write a signed validation receipt: {error}"),
            );
            if self.output.verdict == Verdict::Pass {
                self.output.verdict = Verdict::Degraded("receipt".into());
            }
        }
        let [skip, pass, advisory, inconclusive, fail] = self.coverage;
        self.output.lines.push(format!("COVERAGE: {pass} passed, {fail} failed, {skip} not-applicable, {inconclusive} inconclusive, {advisory} advisory ({} checks reported{suffix}).", pass + fail + skip + inconclusive + advisory));
        self.output
            .lines
            .push("NEXT: scad-check check-rules --project-dir .".into());
        let (verdict, summary) = match self.output.verdict {
            Verdict::Pass => (
                "PASS",
                format!(
                    "All executed checks passed ({pass} passed, {skip} not-applicable, {advisory} advisory)."
                ),
            ),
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

static STAGING_ID: AtomicU64 = AtomicU64::new(0);

fn staging_path(final_path: &Path) -> PathBuf {
    let stem = final_path.file_stem().unwrap_or_default().to_string_lossy();
    let ext = final_path.extension().unwrap_or_default().to_string_lossy();
    let id = STAGING_ID.fetch_add(1, Ordering::Relaxed);
    final_path.with_file_name(format!(".{stem}.{}.{id}.{ext}", std::process::id()))
}

fn render(
    openscad: &OsString,
    backend: &str,
    project: &Path,
    source: &Path,
    dest: &Path,
    defines: &[String],
) -> io::Result<(Rendered, String)> {
    if let Some(parent) = dest.parent() {
        fs::create_dir_all(parent)?;
    }
    let staged = staging_path(dest);
    let mut command = Command::new(openscad);
    command
        .current_dir(project)
        .arg(format!("--backend={backend}"))
        .args([
            "--hardwarnings",
            "--check-parameters=true",
            "--check-parameter-ranges=true",
        ]);
    for define in defines {
        command.args(["-D", define]);
    }
    let output = command.arg("-o").arg(&staged).arg(source).output()?;
    let log = format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let empty = log
        .to_ascii_lowercase()
        .contains("top level object is empty");
    if !empty
        && output.status.success()
        && fs::metadata(&staged).is_ok_and(|meta| meta.is_file() && meta.len() > 0)
    {
        if let Err(error) = fs::rename(&staged, dest) {
            let _ = fs::remove_file(&staged);
            return Err(error);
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

fn env_string(name: &str, fallback: &str) -> String {
    env::var(name)
        .ok()
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| fallback.into())
}

fn same_assembly_extent(assembly: &Path, positioned: &[PathBuf]) -> io::Result<bool> {
    fn extent(mesh: &Path) -> io::Result<[f64; 3]> {
        let mesh = scad_mesh::load(mesh)?;
        let mut min = [f64::INFINITY; 3];
        let mut max = [f64::NEG_INFINITY; 3];
        for point in mesh.vertices {
            for axis in 0..3 {
                min[axis] = min[axis].min(point[axis]);
                max[axis] = max[axis].max(point[axis]);
            }
        }
        let size = std::array::from_fn(|axis| max[axis] - min[axis]);
        if size.iter().any(|value: &f64| !value.is_finite()) {
            return Err(io::Error::other("empty mesh"));
        }
        Ok(size)
    }
    let expected = extent(assembly)?;
    for path in positioned {
        let measured = extent(path)?;
        if expected
            .iter()
            .zip(measured)
            .all(|(a, b)| (a - b).abs() < 0.01)
        {
            return Ok(true);
        }
    }
    Ok(false)
}

fn hash(path: &Path) -> Option<String> {
    fs::read(path)
        .ok()
        .map(|bytes| format!("{:x}", Sha256::digest(bytes)))
}

fn key(project: &Path, path: &Path) -> String {
    path.strip_prefix(project)
        .unwrap_or(path)
        .to_string_lossy()
        .replace('\\', "/")
}

fn snapshot(project: &Path, paths: impl IntoIterator<Item = PathBuf>) -> Map<String, Value> {
    paths
        .into_iter()
        .filter_map(|path| Some((key(project, &path), Value::String(hash(&path)?))))
        .collect()
}

fn input_sources(project: &Path, chosen: &[PathBuf]) -> BTreeSet<PathBuf> {
    let mut pending = chosen.to_vec();
    let mut visited = BTreeSet::new();
    let include = Regex::new(r"(?m)^\s*(?:use|include)\s*<\s*([^<>]+?)\s*>").ok();
    while let Some(path) = pending.pop() {
        let Ok(path) = canonical(&path) else {
            continue;
        };
        if !visited.insert(path.clone()) {
            continue;
        }
        if let (Some(include), Some(parent), Ok(source)) =
            (&include, path.parent(), fs::read_to_string(&path))
        {
            for capture in include.captures_iter(&source) {
                let dependency = parent.join(&capture[1]);
                if let Ok(dependency) = canonical(&dependency)
                    && dependency.starts_with(project)
                {
                    pending.push(dependency);
                }
            }
        }
    }
    visited
}

fn canonical(path: &Path) -> io::Result<PathBuf> {
    let path = path.canonicalize()?;
    if cfg!(windows) {
        let value = path.to_string_lossy();
        if let Some(unc) = value.strip_prefix(r"\\?\UNC\") {
            return Ok(PathBuf::from(format!(r"\\{unc}")));
        }
        if let Some(disk) = value.strip_prefix(r"\\?\") {
            return Ok(PathBuf::from(disk));
        }
    }
    Ok(path)
}

fn lock_build(build: &Path) -> io::Result<File> {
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
    let openscad = env::var_os("OPENSCAD").unwrap_or_else(|| "openscad".into());
    let mut gate = env_gate::run(&project, Some(openscad.clone()), env_gate::Mode::Check);
    if gate.verdict != Verdict::Pass {
        let mut result = gate;
        result.verdict = Verdict::Usage("environment".into());
        return result;
    }
    match Command::new(&openscad)
        .arg("--version")
        .current_dir(&project)
        .output()
    {
        Ok(version) if version.status.success() => {
            let version = format!(
                "{}{}",
                String::from_utf8_lossy(&version.stdout),
                String::from_utf8_lossy(&version.stderr)
            );
            gate.lines.extend(version.lines().map(str::to_owned));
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
    }
    let build = project.join(env_string("BUILD_DIR", "build"));
    let _lock = match lock_build(&build) {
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
    let all = target.is_none();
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
        build,
        openscad,
        backend: env_string("BACKEND", "Manifold"),
        mode,
        output: gate,
        coverage: [0; 5],
        declaration_errors: Vec::new(),
    };
    let parts = files(&project.join("parts"), "scad");
    let mut chosen = if let Some(target) = target {
        if target.extension().is_some_and(|ext| ext == "scad") {
            vec![project.join(target)]
        } else {
            let mut filename = target.as_os_str().to_os_string();
            filename.push(".scad");
            vec![project.join("parts").join(filename)]
        }
    } else {
        parts.clone()
    };
    let assembly = project.join("assembly.scad");
    if all && assembly.is_file() {
        chosen.push(assembly);
    }
    let mut source_candidates = chosen.clone();
    source_candidates.extend(
        [project.join("params.scad"), project.join("layout.scad")]
            .into_iter()
            .filter(|path| path.is_file()),
    );
    let mut sources = snapshot(&project, input_sources(&project, &source_candidates));
    let mut declarations = if all {
        snapshot(&project, files(&project, "json"))
    } else {
        Map::new()
    };
    run.preflight(&parts, if all { &[] } else { &chosen });
    let mut render_failed = false;
    let mut per_part = [Status::Skip; 7];
    let mut stls = Vec::new();
    let mut printable = 0;
    for source in &chosen {
        let assembly = source
            .file_name()
            .is_some_and(|name| name == "assembly.scad");
        let (rendered, mesh) = run.part(source, assembly, &mut per_part);
        render_failed |= rendered == Rendered::Failure;
        if rendered == Rendered::Geometry {
            printable += usize::from(!assembly);
            stls.extend(mesh);
        }
    }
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
                .push("ERROR: no parts/*.scad found under the project root".into());
        } else {
            per_part[0] = if render_failed {
                Status::Fail
            } else {
                per_part[0].max(Status::Pass)
            };
        }
    }
    run.announce(PART_CHECKS[0], per_part[0], "");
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
    let prior_count = sources.len() + declarations.len();
    let new_inputs = all
        && (files(&project.join("parts"), "scad") != parts
            || files(&project, "json")
                .iter()
                .any(|file| !declarations.contains_key(&key(&project, file))));
    sources.retain(|file, expected| expected.as_str() == hash(&project.join(file)).as_deref());
    declarations.retain(|file, expected| expected.as_str() == hash(&project.join(file)).as_deref());
    if new_inputs || sources.len() + declarations.len() != prior_count {
        run.announce(
            "input_snapshot",
            Status::Fail,
            "one or more inputs changed during validation",
        );
    }
    run.finish(
        previous,
        sources,
        declarations,
        render_failed || (all && parts.is_empty()),
    )
}
