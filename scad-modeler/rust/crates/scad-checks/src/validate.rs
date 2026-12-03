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
use scad_core::{ExitMap, Outcome, Verdict};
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
    checks: Map<String, Value>,
    declaration_errors: Vec<String>,
    meshes: MeshAssets,
    step_directory: Option<PathBuf>,
    step_unavailable: bool,
    pre_rendered: BTreeMap<PathBuf, Result<(Rendered, String), String>>,
}

/// Positioned meshes this validate run rendered from assembly.scad (one file name per line).
const RENDERED_MANIFEST: &str = ".rendered-by-validate";

impl Validation<'_> {
    fn announce(&mut self, check: &str, status: Status, detail: &str) {
        let label = status.label();
        self.coverage[status as usize] += 1;
        self.checks.insert(
            check.into(),
            json!({"status": label, "version": env!("CARGO_PKG_VERSION")}),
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
        let status = match outcome.verdict {
            Verdict::Pass => Status::Pass,
            Verdict::NotApplicable(_) => Status::Skip,
            Verdict::Inconclusive(reason) if reason == "gauge" => Status::Inconclusive,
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
        self.render_source(source, destination, defines, false)
    }

    fn render_source(
        &mut self,
        source: &Path,
        destination: &Path,
        defines: &[String],
        rewrite_preflight: bool,
    ) -> Rendered {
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
                for stale in [&artifact, &self.build.join(&filename)] {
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
            let connectivity = shared.map_or_else(
                || check_connectivity::run(&stl, source),
                |mesh| check_connectivity::run_with_mesh(&stl, source, mesh),
            );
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
                shared.map_or_else(
                    || dimensions::run(&stl, source, None, None, None, None, None, 0.005),
                    |mesh| {
                        dimensions::run_with_mesh(
                            &stl, source, None, None, None, None, None, 0.005, mesh,
                        )
                    },
                )
            }),
            has_features.then(|| {
                shared.map_or_else(
                    || check_features::run(&stl, source, 0.05),
                    |mesh| check_features::run_with_mesh(&stl, source, 0.05, mesh),
                )
            }),
            has_topology.then(|| {
                shared.map_or_else(
                    || check_topology::run(&stl, source),
                    |mesh| check_topology::run_with_mesh(&stl, source, mesh),
                )
            }),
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
        let collision_outcome = collisions::run_with_assets(
            &paths,
            0.0,
            declared_contacts,
            false,
            0.05,
            0.2,
            Some(&mut self.meshes),
        );
        self.check("collisions", collision_outcome, Status::Inconclusive);
        if joints.is_file() || project.join("attachments.json").is_file() {
            let outcome = check_joint_graph::run_with_assets(
                project,
                Some(&directory),
                Some(&mut self.meshes),
            );
            let status = self.absorb(outcome, Status::Fail);
            self.announce("contact_geometry", status, "");
        } else {
            self.announce("contact_geometry", Status::Skip, "");
        }
        let sequence_outcome = assembly_sequence::run_with_assets(
            project,
            Some(&directory),
            None,
            0.05,
            60.0,
            Some(&mut self.meshes),
        );
        self.check("assembly_sequence", sequence_outcome, Status::Inconclusive);
        let fits_outcome = check_fits::run_with_assets(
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
        );
        self.check("fits", fits_outcome, Status::Inconclusive);
        if motion {
            self.check(
                "mechanics",
                crate::motion_sweep::run(&joints, &paths, None, None),
                Status::Inconclusive,
            );
        } else {
            self.announce("mechanics", Status::Skip, "no motion declared");
        }
        paths
    }

    fn combined(&mut self, parts: &[PathBuf], stls: &[PathBuf], printable: usize) {
        let project = self.project;
        let joints_outcome =
            check_joint_graph::run_with_assets(project, None, Some(&mut self.meshes));
        self.check("joints", joints_outcome, Status::Fail);
        let behavior = project.join("behavior.json");
        if behavior.is_file() {
            self.check(
                "behavior",
                crate::behavior::run(project, &behavior, &[]),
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
        let outcome = strength::run_positioned(project, &fasteners, &loads, Some(&positioned));
        if inserts && matches!(outcome.verdict, Verdict::NotApplicable(_)) {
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
        self.check(
            "metal",
            metal_strength::run(project, &project.join("metal_loads.json")),
            Status::Inconclusive,
        );
        self.check(
            "dfm",
            metal_dfm::run_with_artifacts(&project.join("dfm.json"), &self.build, Some(stls)),
            Status::Inconclusive,
        );
        let fea_manifest = project.join("fea.json");
        if fea_manifest.is_file() {
            self.check(
                "fea",
                crate::fea::run_positioned(project, &self.build, &fea_manifest, Some(stls)),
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
                    Some(stls),
                ),
                Status::Inconclusive,
            );
        }
        let relations = check_relations::run_positioned(
            project,
            &project.join("relations.json"),
            Some(&positioned),
        );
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

    fn finish(
        mut self,
        previous: Value,
        sources: Map<String, Value>,
        declarations: Map<String, Value>,
        other_failure: bool,
        rendered: Option<&[PathBuf]>,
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
            "schema": 2, "when": validation_log::utc_timestamp(), "mode": mode, "verdict": verdict,
            "coverage": {"passed": pass, "failed": fail, "not_applicable": skip, "inconclusive": inconclusive, "advisory": advisory},
            "sources": sources, "libs": libraries, "checks": self.checks,
        });
        let prior_locked = previous.get("limits_locked").and_then(Value::as_bool) == Some(true);
        if mode == "--all" {
            record["declarations"] = Value::Object(declarations);
            if let Some(paths) = rendered {
                match snapshot(self.project, paths.iter().cloned()) {
                    Ok(artifacts) => record["rendered_stls"] = Value::Object(artifacts),
                    Err(error) => {
                        self.announce("receipt", Status::Inconclusive, &error);
                        if self.output.verdict == Verdict::Pass {
                            self.output.verdict = Verdict::Degraded("receipt".into());
                            record["verdict"] = json!("INCONCLUSIVE");
                        }
                        record["checks"] = json!(self.checks);
                        record["coverage"]["inconclusive"] =
                            json!(self.coverage[Status::Inconclusive as usize]);
                    }
                }
            }
            record["skill"] = json!(concat!("scad-rust-", env!("CARGO_PKG_VERSION")));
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
    rewrite_preflight: bool,
) -> io::Result<(Rendered, String)> {
    let mut alias = crate::windows_project_alias::ProjectAlias::new(project)?;
    let mapped_source = alias.map(source);
    let rewritten_source = if rewrite_preflight && alias.active() {
        let contents = fs::read_to_string(source)?;
        alias.scratch_source(&contents)?
    } else {
        None
    };
    let source = rewritten_source.as_deref().unwrap_or(&mapped_source);
    if let Some(parent) = dest.parent() {
        fs::create_dir_all(parent)?;
    }
    let staged = staging_path(dest);
    let mut command = Command::new(crate::process::openscad());
    command
        .current_dir(alias.project())
        .arg(format!("--backend={backend}"))
        .args([
            "--hardwarnings",
            "--check-parameters=true",
            "--check-parameter-ranges=true",
        ]);
    for define in defines {
        command.arg("-D");
        if alias.active() {
            command.arg(alias.rewrite_project_reference(define));
        } else {
            command.arg(define);
        }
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
        let common = scad_mesh::boolean::intersection_prepared(&full_prepared, &part_prepared)
            .map_err(|error| io::Error::other(error.to_string()))?;
        if (full_volume + part_volume - 2.0 * common.metrics().volume.abs()).abs() <= tolerance {
            return Ok(true);
        }
    }
    Ok(false)
}

fn hash(path: &Path) -> Option<String> {
    let mut file = File::open(path).ok()?;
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
    path.strip_prefix(project)
        .unwrap_or(path)
        .to_string_lossy()
        .replace('\\', "/")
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
    let include = Regex::new(r"(?m)^\s*(?:use|include)\s*<\s*([^<>]+?)\s*>").ok();
    while let Some(path) = pending.pop() {
        let Ok(path) = canonical(&path) else {
            continue;
        };
        if !path.starts_with(project) || !visited.insert(path.clone()) {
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
    candidates.extend(
        [project.join("params.scad"), project.join("layout.scad")]
            .into_iter()
            .filter(|path| path.is_file()),
    );
    snapshot(project, input_sources(project, &candidates))
}

fn trusted_rendered_stls(project: &Path, build: &Path) -> Result<Vec<PathBuf>, &'static str> {
    let record: Value = fs::read(build.join(".validation_state.json"))
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .filter(receipt_sign::verify)
        .ok_or("no signed validation receipt")?;
    if record["mode"] != "--all" || receipt_sign::assembly_refresh_required(&record) {
        return Err("a fresh full validation receipt is required");
    }
    let parts = files(&project.join("parts"), "scad");
    let sources = full_source_snapshot(project, &full_render_sources(project, &parts))
        .map_err(|_| "a SCAD source is unreadable")?;
    if record["sources"].as_object() != Some(&sources) {
        return Err("SCAD sources changed after full validation");
    }
    let declarations = snapshot(project, files(project, "json"))
        .map_err(|_| "a project declaration is unreadable")?;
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
    Ok(paths)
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
    let build = project.join(env_string("BUILD_DIR", "build"));
    if !build.is_dir() {
        return unavailable("no validation artifacts");
    }
    let Ok(_lock) = lock_build(&build) else {
        return unavailable("cannot lock validation artifacts");
    };
    match trusted_rendered_stls(&project, &build) {
        Ok(paths) => bore_reachability::run(&project.join("bores.json"), &paths),
        Err(reason) => unavailable(reason),
    }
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
    let openscad = crate::process::openscad().into_os_string();
    let mut gate = env_gate::run(&project, Some(openscad.clone()), env_gate::Mode::Check);
    if gate.verdict != Verdict::Pass {
        let mut result = gate;
        result.verdict = Verdict::Usage("environment".into());
        return result;
    }
    match crate::process::run_with_timeout(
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
        openscad: openscad.clone(),
        backend: env_string("BACKEND", "Manifold"),
        mode,
        output: gate,
        coverage: [0; 5],
        checks: Map::from_iter([(
            "env".into(),
            json!({
                "status": "PASS", "version": env!("CARGO_PKG_VERSION")
            }),
        )]),
        declaration_errors: Vec::new(),
        meshes: MeshAssets::default(),
        step_directory: None,
        step_unavailable: false,
        pre_rendered: BTreeMap::new(),
    };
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
            files(&project, "json")
        } else {
            Vec::new()
        },
    );
    let (sources, declarations) = match (sources, declarations) {
        (Ok(sources), Ok(declarations)) => (sources, declarations),
        (Err(error), _) | (_, Err(error)) => {
            run.announce("input_snapshot", Status::Fail, &error);
            run.output.verdict = Verdict::Fail;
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
                .any(|file| !declarations.contains_key(&key(&project, file))));
    let inputs_changed = new_inputs
        || sources
            .iter()
            .chain(&declarations)
            .any(|(file, expected)| expected.as_str() != hash(&project.join(file)).as_deref());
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
