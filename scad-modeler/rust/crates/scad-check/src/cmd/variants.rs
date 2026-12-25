//! Full-factorial parameter grid validation.
use crate::output::CliOutput;
use clap::Args;
use scad_checks::{requirements, validate};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{collections::BTreeMap, fs, path::PathBuf};

pub(crate) const EXIT_MAP: scad_core::ExitMap = scad_core::ExitMap {
    pass: 0,
    fail: 3,
    degraded: None,
    usage: 4,
    extra: &[("inconclusive", 5)],
};

#[derive(Debug, Args)]
pub(crate) struct Variants {
    #[arg(long)]
    project: PathBuf,
    #[arg(long, required_unless_present = "sample", conflicts_with_all = ["sample", "seed", "budget"])]
    grid: Option<PathBuf>,
    #[arg(long, value_parser = ["lhs"], requires_all = ["seed", "budget"], conflicts_with = "grid")]
    sample: Option<String>,
    #[arg(long, requires = "sample", conflicts_with = "grid")]
    ranges: Option<PathBuf>,
    #[arg(long, requires = "sample")]
    seed: Option<u64>,
    #[arg(long, requires = "sample")]
    budget: Option<usize>,
    #[arg(long)]
    out: Option<PathBuf>,
    #[arg(long)]
    no_cascade: bool,
}

fn grid_values(value: &Value) -> Result<Vec<BTreeMap<String, Value>>, String> {
    let params = value
        .get("params")
        .and_then(Value::as_object)
        .ok_or("grid requires an object named params")?;
    if params.is_empty() {
        return Err("grid params must not be empty".into());
    }
    let mut rows = vec![BTreeMap::new()];
    for (name, values) in params {
        super::validate::validate_define(&format!("{name}=0"))?;
        let values = values
            .as_array()
            .filter(|v| !v.is_empty())
            .ok_or_else(|| format!("parameter {name} must have a non-empty array"))?;
        let mut next = Vec::new();
        for row in &rows {
            for value in values {
                if !(value.is_number() || value == true || value == false || value.is_string()) {
                    return Err(format!("parameter {name} contains a non-literal value"));
                }
                let mut row = row.clone();
                row.insert(name.clone(), value.clone());
                next.push(row);
            }
        }
        rows = next;
    }
    let max = usize::try_from(
        value
            .get("max_variants")
            .and_then(Value::as_u64)
            .ok_or("grid requires integer max_variants")?,
    )
    .map_err(|_| "max_variants exceeds platform capacity")?;
    if rows.len() > max {
        return Err(format!(
            "grid contains {} variants, exceeding max_variants {max}",
            rows.len()
        ));
    }
    Ok(rows)
}

#[allow(clippy::cast_possible_truncation, clippy::float_cmp)] // Integer sampling is bounded by the user-declared numeric range; integer endpoints require exact whole values.
fn lhs_values(
    value: &Value,
    seed: u64,
    budget: usize,
) -> Result<Vec<BTreeMap<String, Value>>, String> {
    let params = value
        .get("params")
        .and_then(Value::as_object)
        .ok_or("sample requires an object named params")?;
    if params.is_empty() {
        return Err("sample params must not be empty".into());
    }
    let max = value
        .get("max_variants")
        .and_then(Value::as_u64)
        .ok_or("sample requires integer max_variants")?;
    if budget == 0 || budget as u64 > max {
        return Err(format!("budget must be between 1 and max_variants ({max})"));
    }
    let mut rng = SplitMix64(seed);
    let mut rows = vec![BTreeMap::new(); budget];
    for (name, spec) in params {
        super::validate::validate_define(&format!("{name}=0"))?;
        let values = if let Some(items) = spec.as_array() {
            if items.is_empty()
                || items
                    .iter()
                    .any(|v| !(v.is_number() || v.is_string() || v == true || v == false))
            {
                return Err(format!(
                    "parameter {name} must be a non-empty literal array"
                ));
            }
            let mut strata: Vec<usize> = (0..budget).collect();
            shuffle(&mut strata, &mut rng);
            strata
                .into_iter()
                .map(|stratum| {
                    let unit = (stratum as f64 + rng.unit()) / budget as f64;
                    let idx = ((unit * items.len() as f64) as usize).min(items.len() - 1);
                    items[idx].clone()
                })
                .collect::<Vec<_>>()
        } else {
            let min = spec
                .get("min")
                .and_then(|v| scad_core::num::finite(v, "min").ok())
                .ok_or_else(|| format!("parameter {name} requires numeric min"))?;
            let max = spec
                .get("max")
                .and_then(|v| scad_core::num::finite(v, "max").ok())
                .ok_or_else(|| format!("parameter {name} requires numeric max"))?;
            if !min.is_finite() || !max.is_finite() || min >= max {
                return Err(format!("parameter {name} requires finite min < max"));
            }
            let integer = spec.get("type").and_then(Value::as_str) == Some("integer");
            let (sample_min, sample_max) = if integer {
                let lo = min.ceil();
                let hi = max.floor();
                if lo != min || hi != max || lo > hi {
                    return Err(format!(
                        "integer parameter {name} requires integer min <= max"
                    ));
                }
                // Integer values own equal-width bins centered on the declared value.
                (min - 0.5, max + 0.5)
            } else {
                (min, max)
            };
            let mut strata: Vec<usize> = (0..budget).collect();
            shuffle(&mut strata, &mut rng);
            strata
                .into_iter()
                .map(|s| {
                    let unit = (s as f64 + rng.unit()) / budget as f64;
                    let n = sample_min + unit * (sample_max - sample_min);
                    if integer {
                        json!(n.round() as i64)
                    } else {
                        json!(n)
                    }
                })
                .collect::<Vec<_>>()
        };
        for (row, sampled) in rows.iter_mut().zip(values) {
            row.insert(name.clone(), sampled);
        }
    }
    Ok(rows)
}

struct SplitMix64(u64);
impl SplitMix64 {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E3779B97F4A7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58476D1CE4E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D049BB133111EB);
        z ^ (z >> 31)
    }
    fn unit(&mut self) -> f64 {
        (self.next() >> 11) as f64 / ((1u64 << 53) as f64)
    }
}
fn shuffle<T>(values: &mut [T], rng: &mut SplitMix64) {
    for i in (1..values.len()).rev() {
        let modulus = u64::try_from(i + 1).unwrap_or(u64::MAX);
        let index = usize::try_from(rng.next() % modulus).unwrap_or_default();
        values.swap(i, index);
    }
}

fn bucket(verdict: &scad_core::Verdict) -> &'static str {
    match verdict {
        scad_core::Verdict::Pass | scad_core::Verdict::Passed(_) => "PASS",
        scad_core::Verdict::Done => "PROVISIONAL",
        scad_core::Verdict::Fail => "REJECTED",
        // Not applicable, degraded, inconclusive: nothing proved the gate passes.
        _ => "PROVISIONAL",
    }
}

fn tool_render_unavailable(records: &Value) -> bool {
    records.as_array().is_some_and(|records| {
        records.iter().any(|record| {
            record
                .get("assumptions")
                .and_then(Value::as_array)
                .is_some_and(|assumptions| {
                    assumptions.iter().filter_map(Value::as_str).any(|reason| {
                        reason.starts_with("CSG export for ") && reason.contains(" unavailable:")
                    })
                })
        })
    })
}

fn effective_verdict(
    outcome: &scad_core::Verdict,
    gate: Option<&scad_core::Verdict>,
    records: &Value,
) -> scad_core::Verdict {
    if gate == Some(&scad_core::Verdict::Fail) {
        return scad_core::Verdict::Fail;
    }
    if outcome == &scad_core::Verdict::Fail && tool_render_unavailable(records) {
        let independent_failure = records.as_array().is_some_and(|records| {
            records.iter().any(|record| {
                if record["verdict"] != "FAIL" {
                    return false;
                }
                match record["check"].as_str() {
                    Some("render") => false,
                    Some("connectivity") => {
                        record["evidence_class"] != "UNKNOWN" || !record["measured"].is_null()
                    }
                    _ => true,
                }
            })
        });
        if !independent_failure {
            return scad_core::Verdict::Inconclusive("OpenSCAD render unavailable".into());
        }
    }
    if outcome == &scad_core::Verdict::Fail {
        return scad_core::Verdict::Fail;
    }
    if let Some(gate) = gate {
        if outcome.is_pass() {
            if gate == &scad_core::Verdict::Done {
                outcome.clone()
            } else {
                gate.clone()
            }
        } else {
            outcome.clone()
        }
    } else {
        outcome.clone()
    }
}

fn first_blocking(lines: &[String]) -> Option<String> {
    let statuses = lines
        .iter()
        .filter_map(|line| {
            let rest = line.strip_prefix("CHECK_RESULT ")?;
            let (id, status) = rest.split_once('=')?;
            matches!(status, "FAIL" | "INCONCLUSIVE" | "DEGRADED")
                .then_some((id.to_owned(), status))
        })
        .collect::<Vec<_>>();
    statuses
        .iter()
        .find(|(_, status)| *status == "FAIL")
        .or_else(|| statuses.first())
        .map(|(id, _)| id.clone())
}

impl Variants {
    pub(crate) fn run(self) -> CliOutput {
        let input_path = self.grid.as_ref().or(self.ranges.as_ref());
        let Some(input_path) = input_path else {
            return usage("--sample requires --ranges JSON");
        };
        let grid: Value = match fs::read(input_path)
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
        {
            Some(v) => v,
            None => return usage("could not read variants JSON"),
        };
        let sampler = if self.sample.is_some() { "lhs" } else { "grid" };
        let rows = match if sampler == "lhs" {
            lhs_values(
                &grid,
                self.seed.unwrap_or_default(),
                self.budget.unwrap_or_default(),
            )
        } else {
            grid_values(&grid)
        } {
            Ok(rows) => rows,
            Err(error) => return usage(&error),
        };
        let project = match fs::canonicalize(&self.project) {
            Ok(p) if p.is_dir() => p,
            _ => return usage("invalid project directory"),
        };
        let requirements_file = project.join(requirements::DEFAULT_FILE);
        let requirement_spec = if requirements_file.is_file() {
            match requirements::load(&project, &requirements_file) {
                Ok(spec) => Some(spec),
                Err(error) => return usage(&error),
            }
        } else {
            None
        };
        let mut variants = Vec::new();
        for (index, overrides) in rows.iter().enumerate() {
            let id = format!("{:03}", index + 1);
            let relative = PathBuf::from("build").join("variants").join(&id);
            let defines: Vec<String> = overrides
                .iter()
                .map(|(name, value)| {
                    let literal = if let Some(s) = value.as_str() {
                        serde_json::to_string(s).unwrap_or_default()
                    } else {
                        value.to_string()
                    };
                    format!("{name}={literal}")
                })
                .collect();
            let outcome = match validate::run_with_options(
                &project,
                None,
                &defines,
                Some(&relative),
                !self.no_cascade,
            ) {
                Ok(o) => o,
                Err(error) => {
                    // This API's errors are setup/state errors; render and validation failures
                    // are returned as an Outcome and handled by bucket() below.
                    return usage(&error);
                }
            };
            if let scad_core::Verdict::Usage(message) = &outcome.verdict {
                return usage(message);
            }
            let blocking = first_blocking(&outcome.lines);
            let records = outcome
                .json
                .as_ref()
                .and_then(|v| v.get("records"))
                .cloned()
                .unwrap_or_else(|| json!([]));
            let waivers = match requirement_spec
                .as_ref()
                .map(|spec| {
                    scad_checks::requirements::load_waivers(
                        &project,
                        spec,
                        &scad_checks::requirements::today(),
                    )
                })
                .transpose()
            {
                Ok(Some(waivers)) => waivers,
                Ok(None) => Vec::new(),
                Err(error) => return usage(&error),
            };
            let (gate_verdict, coverage) =
                requirement_spec.as_ref().map_or((None, None), |spec| {
                    let record_values = records.as_array().cloned().unwrap_or_default();
                    let (verdict, rows) = requirements::variant_gate(
                        spec,
                        &record_values,
                        &waivers,
                        &scad_checks::requirements::today(),
                    );
                    let coverage = Value::Array(rows.into_iter().map(|row| json!({
                    "id": row.id, "verdict": row.verdict.label(), "records": row.records
                })).collect());
                    (Some(verdict), Some(coverage))
                });
            let render_tool_failure = outcome
                .json
                .as_ref()
                .and_then(|value| value.get("render_tool_failure"))
                .and_then(Value::as_bool)
                .unwrap_or(false);
            // render_tool_failure only changes the reason text: the 2.x exit contract keeps
            // an STL-render crash REJECTED (CHANGELOG 2.0.0).
            let effective_verdict =
                effective_verdict(&outcome.verdict, gate_verdict.as_ref(), &records);
            let verdict_bucket = bucket(&effective_verdict);
            let measurement = records.as_array()
                .and_then(|values| values.iter().find(|record| record["check"].as_str() == blocking.as_deref()))
                .map(|record| json!({"measured":record.get("measured").cloned().unwrap_or(Value::Null),"limit":record.get("resolve").cloned().unwrap_or(Value::Null)}))
                .unwrap_or_else(|| json!({"measured":null,"limit":null}));
            let record_reasons = records
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|record| record.get("assumptions").and_then(Value::as_array))
                .flatten()
                .filter_map(Value::as_str)
                .filter(|reason| !reason.is_empty())
                .map(str::to_owned)
                .collect::<Vec<_>>();
            let cascade_log = outcome
                .lines
                .iter()
                .find(|line| line.starts_with("VARIANT_REJECTED "))
                .cloned();
            let mut reason = if render_tool_failure {
                let detail = record_reasons
                    .iter()
                    .chain(
                        outcome
                            .stderr_lines
                            .iter()
                            .filter(|line| !line.starts_with("VARIANT_REJECTED ")),
                    )
                    .cloned()
                    .collect::<Vec<_>>()
                    .join("; ");
                let detail = if detail.is_empty() {
                    "OpenSCAD render failed".into()
                } else {
                    detail
                };
                json!(format!("OpenSCAD tool failure: {detail}"))
            } else if !record_reasons.is_empty() {
                json!(record_reasons.join("; "))
            } else if !outcome.stderr_lines.is_empty() {
                json!(outcome.stderr_lines.join("; "))
            } else {
                outcome
                    .json
                    .as_ref()
                    .and_then(|v| v.get("verdict"))
                    .cloned()
                    .unwrap_or_else(|| json!(format!("{:?}", outcome.verdict)))
            };
            if let Some(log) = cascade_log.filter(|_| !render_tool_failure) {
                let prior = reason.as_str().unwrap_or("");
                reason = json!(format!("{log}; {prior}"));
            }
            let mut entry = json!({"id":id,"overrides":overrides,"bucket":verdict_bucket,"reason":reason,"first_blocking_check":blocking,"measurement":measurement,"checks":outcome.json.as_ref().and_then(|v|v.get("checks")).cloned().unwrap_or(Value::Null),"records":records});
            if let Some(coverage) = coverage {
                entry["coverage"] = coverage;
            }
            variants.push(entry);
        }
        let pass = variants.iter().filter(|v| v["bucket"] == "PASS").count();
        let provisional = variants
            .iter()
            .filter(|v| v["bucket"] == "PROVISIONAL")
            .count();
        let rejected = variants
            .iter()
            .filter(|v| v["bucket"] == "REJECTED")
            .count();
        let report_model_hash = match model_hash(&project) {
            Ok(hash) => hash,
            Err(error) => return usage(&format!("could not hash model inputs: {error}")),
        };
        let source_path = fs::canonicalize(input_path).unwrap_or_else(|_| input_path.to_path_buf());
        let source_hash = match fs::read(&source_path) {
            Ok(bytes) => format!("{:x}", Sha256::digest(bytes)),
            Err(error) => return usage(&format!("could not hash variants input: {error}")),
        };
        let mut rejection_counts = BTreeMap::<String, usize>::new();
        for variant in &variants {
            if variant["bucket"] == "REJECTED"
                && let Some(check) = variant["first_blocking_check"].as_str()
            {
                *rejection_counts.entry(check.to_owned()).or_default() += 1;
            }
        }
        let report = json!({"sampler":sampler,"seed":self.seed,"budget":if sampler == "lhs" {Some(variants.len())} else {None},"model_hash":report_model_hash,"source_path":source_path,"source_sha256":source_hash,"summary":{"pass":pass,"provisional":provisional,"rejected":rejected,"total":variants.len()},"rejections_by_check":rejection_counts,"variants":variants});
        let report_bytes = serde_json::to_vec_pretty(&report).unwrap_or_default();
        let canonical_report = project.join("build/variants/report.json");
        if let Some(parent) = canonical_report.parent() {
            let _ = fs::create_dir_all(parent);
        }
        if fs::write(&canonical_report, &report_bytes).is_err() {
            return usage("could not write report");
        }
        if let Some(path) = self.out.as_ref().filter(|path| *path != &canonical_report) {
            if let Some(parent) = path.parent() {
                let _ = fs::create_dir_all(parent);
            }
            if fs::write(path, &report_bytes).is_err() {
                return usage("could not write report");
            }
        }
        let mut stdout = format!(
            "variants: sampler={sampler} seed={} budget={} {} total, {pass} PASS, {provisional} PROVISIONAL, {rejected} REJECTED\nID\tOVERRIDES\tBUCKET\tFIRST BLOCKING CHECK\tMEASURED\tLIMIT\tREASON\n",
            self.seed
                .map(|s| s.to_string())
                .unwrap_or_else(|| "-".into()),
            self.budget
                .map(|n| n.to_string())
                .unwrap_or_else(|| "-".into()),
            variants.len()
        );
        for row in &variants {
            stdout.push_str(&format!(
                "{}\t{}\t{}\t{}\t{}\t{}\t{}\n",
                row["id"].as_str().unwrap_or(""),
                row["overrides"],
                row["bucket"].as_str().unwrap_or(""),
                row["first_blocking_check"].as_str().unwrap_or("-"),
                row["measurement"]["measured"],
                row["measurement"]["limit"],
                row["reason"].as_str().unwrap_or("")
            ));
        }
        for (check, count) in &rejection_counts {
            stdout.push_str(&format!("REJECTIONS {check}={count}\n"));
        }
        let verdict = if pass > 0 {
            scad_core::Verdict::Pass
        } else if rejected == 0 && provisional > 0 {
            scad_core::Verdict::Inconclusive("inconclusive".into())
        } else {
            scad_core::Verdict::Fail
        };
        CliOutput {
            stdout,
            exit_code: EXIT_MAP.code_for(&verdict),
            verdict: (&if pass > 0 {
                scad_core::Checked::new(pass)
                    .map_or(scad_core::Verdict::Done, scad_core::Verdict::Passed)
            } else if rejected == 0 && provisional > 0 {
                scad_core::Verdict::Inconclusive("inconclusive".into())
            } else {
                scad_core::Verdict::Fail
            })
                .into(),
            ..CliOutput::default()
        }
    }
}

fn model_hash(project: &std::path::Path) -> Result<String, String> {
    let mut files = Vec::new();
    fn visit(
        dir: &std::path::Path,
        root: &std::path::Path,
        files: &mut Vec<std::path::PathBuf>,
        visited: &mut std::collections::BTreeSet<std::path::PathBuf>,
    ) -> std::io::Result<()> {
        let Ok(real_dir) = dir.canonicalize() else {
            return Ok(());
        };
        if !real_dir.starts_with(root) || !visited.insert(real_dir.clone()) {
            return Ok(());
        }
        for entry in fs::read_dir(dir)? {
            let entry = entry?;
            let path = entry.path();
            if path
                .file_name()
                .is_some_and(|n| n == "build" || n == ".git")
            {
                continue;
            }
            let Ok(real_path) = path.canonicalize() else {
                continue;
            };
            if !real_path.starts_with(root) {
                continue;
            }
            let kind = fs::metadata(&path)?.file_type();
            if kind.is_dir() {
                visit(&path, root, files, visited)?;
            } else if kind.is_file()
                && !path.file_name().is_some_and(|n| {
                    n == "requirements.lock"
                        || n == "approved.json"
                        || n == "receipt.key"
                        || n == ".scad-check.lock"
                })
            {
                files.push(
                    real_path
                        .strip_prefix(root)
                        .unwrap_or(&real_path)
                        .to_path_buf(),
                );
            }
        }
        visited.remove(&real_dir);
        Ok(())
    }
    let root = project.canonicalize().map_err(|e| e.to_string())?;
    visit(
        project,
        &root,
        &mut files,
        &mut std::collections::BTreeSet::new(),
    )
    .map_err(|e| e.to_string())?;
    files.sort();
    let mut hash = Sha256::new();
    for relative in files {
        let bytes = fs::read(root.join(&relative)).map_err(|e| e.to_string())?;
        hash.update(relative.to_string_lossy().as_bytes());
        hash.update([0]);
        hash.update(bytes);
    }
    Ok(format!("{:x}", hash.finalize()))
}

/// Approve only a variant from the latest persisted exploration after rerunning it.
/// Record id -> verdict of a validation run; the run JSON carries `records`, not `checks`.
fn record_verdicts(run: &scad_core::Outcome) -> Value {
    let map: serde_json::Map<String, Value> = run
        .json
        .as_ref()
        .and_then(|v| v["records"].as_array())
        .into_iter()
        .flatten()
        .filter_map(|r| Some((r["id"].as_str()?.to_owned(), r["verdict"].clone())))
        .collect();
    Value::Object(map)
}

fn openscad_version_banner() -> Option<String> {
    let executable = std::env::var_os("OPENSCAD").unwrap_or_else(|| "openscad".into());
    let output = std::process::Command::new(executable)
        .arg("--version")
        .output()
        .ok()?;
    [
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr),
    ]
    .join("\n")
    .lines()
    .map(str::trim)
    .find(|line| line.to_ascii_lowercase().contains("openscad"))
    .map(str::to_owned)
}

fn external_tool_version(identity: &str) -> Option<String> {
    let candidates: &[(&str, &[&str])] = match identity {
        "OpenSCAD" => return openscad_version_banner(),
        "Gmsh" => &[("gmsh", &["-version"])],
        "CalculiX" => &[("ccx", &["-v"])],
        "slicer" => &[("prusa-slicer", &["--version"]), ("slic3r", &["--version"])],
        _ => return None,
    };
    for (program, args) in candidates {
        let Ok(output) = std::process::Command::new(program).args(*args).output() else {
            continue;
        };
        if let Some(line) = [
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr),
        ]
        .join("\n")
        .lines()
        .map(str::trim)
        .find(|line| {
            let line = line.to_ascii_lowercase();
            line.contains("version")
                || (identity == "Gmsh" && line.contains("gmsh"))
                || (identity == "OpenSCAD" && line.contains("openscad"))
        }) {
            return Some(line.to_owned());
        }
    }
    None
}

fn material_reference_root() -> Option<std::path::PathBuf> {
    if let Some(root) = std::env::var_os("SCAD_MODELER_SKILL_ROOT") {
        return Some(std::path::PathBuf::from(root));
    }
    let exe = std::env::current_exe().ok()?;
    let installed = exe.parent()?.parent()?;
    if installed.join("references/materials.json").is_file() {
        Some(installed.to_path_buf())
    } else {
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .ancestors()
            .nth(3)
            .map(std::path::Path::to_owned)
    }
}

fn openscad_library_paths(
    sources: &[std::path::PathBuf],
    roots: &[std::path::PathBuf],
    project: &std::path::Path,
) -> std::collections::BTreeSet<std::path::PathBuf> {
    fn visit(
        path: &std::path::Path,
        roots: &[std::path::PathBuf],
        project: &std::path::Path,
        visited: &mut std::collections::BTreeSet<std::path::PathBuf>,
        libraries: &mut std::collections::BTreeSet<std::path::PathBuf>,
    ) {
        let Ok(text) = fs::read_to_string(path) else {
            return;
        };
        for line in text.lines() {
            let Some((directive, target)) = line.split_once('<') else {
                continue;
            };
            if !(directive.contains("include") || directive.contains("use")) {
                continue;
            }
            let Some((target, _)) = target.split_once('>') else {
                continue;
            };
            let rel = std::path::Path::new(target);
            let candidate = path.parent().unwrap_or(project).join(rel);
            let child = if candidate.is_file() {
                candidate
            } else {
                roots
                    .iter()
                    .map(|root| root.join(rel))
                    .find(|candidate| candidate.is_file())
                    .unwrap_or_default()
            };
            if child.as_os_str().is_empty() {
                continue;
            }
            let canonical = child.canonicalize().unwrap_or(child.clone());
            if !visited.insert(canonical.clone()) {
                continue;
            }
            if !canonical.starts_with(project) {
                libraries.insert(canonical);
            }
            visit(&child, roots, project, visited, libraries);
        }
    }
    let mut visited = std::collections::BTreeSet::new();
    let mut libraries = std::collections::BTreeSet::new();
    for source in sources {
        visit(source, roots, project, &mut visited, &mut libraries);
    }
    // libs.lock may name a library even when the project source has no direct include
    // (for example a checker or imported module resolves it). Lock targets therefore form
    // part of the actual validation input set too.
    if let Ok(lock) = fs::read_to_string(project.join("libs.lock")) {
        fn collect_scad(
            dir: &std::path::Path,
            files: &mut std::collections::BTreeSet<std::path::PathBuf>,
        ) {
            let Ok(entries) = fs::read_dir(dir) else {
                return;
            };
            for entry in entries.flatten() {
                let path = entry.path();
                if path.is_dir() {
                    collect_scad(&path, files);
                } else if path
                    .extension()
                    .is_some_and(|extension| extension == "scad")
                {
                    files.insert(path.canonicalize().unwrap_or(path));
                }
            }
        }
        for line in lock.lines() {
            let mut fields = line
                .split('#')
                .next()
                .unwrap_or_default()
                .split_whitespace();
            let Some(name) = fields.next() else {
                continue;
            };
            if fields.next().is_none() {
                continue;
            }
            for root in roots {
                collect_scad(&root.join(name), &mut libraries);
            }
        }
    }
    libraries
}

fn freshness_manifest(
    project: &std::path::Path,
    run: &scad_core::Outcome,
    coverage: &[scad_checks::requirements::Row],
    profile: &str,
) -> Value {
    let records = run
        .json
        .as_ref()
        .and_then(|v| v["records"].as_array())
        .cloned()
        .unwrap_or_default();
    let mut entries = Vec::<Value>::new();
    let mut add_file = |kind: &str, path: &std::path::Path, used_by: Vec<String>| {
        // A record's source name can be a citation, label or URL rather than a file the
        // checker read. Only existing files are evidence inputs; absent sources remain
        // represented by the record's own verdict and must not stale a clean approval.
        let Ok(bytes) = fs::read(path) else {
            return;
        };
        let identity = path
            .canonicalize()
            .unwrap_or_else(|_| path.to_path_buf())
            .display()
            .to_string();
        entries.push(json!({"kind":kind,"identity":identity,"sha256":format!("{:x}", Sha256::digest(bytes)),"used_by":used_by}));
    };
    for record in &records {
        let id = record["id"].as_str().unwrap_or("unknown").to_owned();
        let mut used_by = vec![id.clone()];
        used_by.extend(
            coverage
                .iter()
                .filter(|row| row.records.contains(&id))
                .map(|row| row.id.clone()),
        );
        for field in ["requirement_source", "material_source"] {
            if let Some(source) = record["derived_from"][field].as_object()
                && let Some(name) = source.get("name").and_then(Value::as_str)
            {
                let path = std::path::PathBuf::from(name);
                let path = if path.is_absolute() {
                    path
                } else if field == "material_source"
                    && let Some(root) = material_reference_root()
                {
                    root.join(path)
                } else {
                    project.join(path)
                };
                if !path.starts_with(project) {
                    add_file(field, &path, used_by.clone());
                }
            }
        }
    }
    // Include OpenSCAD library files resolved from OPENSCADPATH. Walk the same include/use
    // syntax used by the render cache and retain exact file contents in the approval.
    let roots = scad_checks::env_gate::library_roots(
        std::env::var_os("OPENSCADPATH").as_deref(),
        std::env::var_os("HOME").as_deref(),
    );
    let used_by = records
        .iter()
        .filter_map(|record| record["id"].as_str().map(str::to_owned))
        .collect::<Vec<_>>();
    fn project_scad_files(dir: &std::path::Path, files: &mut Vec<std::path::PathBuf>) {
        let Ok(entries) = fs::read_dir(dir) else {
            return;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path
                .file_name()
                .is_some_and(|name| name == "build" || name == ".git")
            {
                continue;
            }
            if path.is_dir() {
                project_scad_files(&path, files);
            } else if path
                .extension()
                .is_some_and(|extension| extension == "scad")
            {
                files.push(path);
            }
        }
    }
    let mut sources = Vec::new();
    project_scad_files(project, &mut sources);
    for path in openscad_library_paths(&sources, &roots, project) {
        add_file("openscad_library", &path, used_by.clone());
    }
    if entries
        .iter()
        .any(|entry| entry["kind"] == "openscad_library")
    {
        entries.push(json!({
            "kind":"environment",
            "identity":"OPENSCADPATH",
            "version":std::env::var_os("OPENSCADPATH").map(|value| value.to_string_lossy().into_owned()).unwrap_or_default(),
            "used_by":used_by,
        }));
    }
    entries.push(json!({"kind":"checker","identity":"scad-check","version":scad_checks::checker_version(),"used_by":records.iter().filter_map(|r|r["id"].as_str()).collect::<Vec<_>>() }));
    entries.push(json!({"kind":"profile","identity":"requirements profile","version":profile,"used_by":coverage.iter().map(|row|row.id.clone()).collect::<Vec<_>>() }));
    let mut tool_users = std::collections::BTreeMap::<&str, Vec<String>>::new();
    tool_users.insert(
        "OpenSCAD",
        records
            .iter()
            .filter_map(|record| record["id"].as_str().map(str::to_owned))
            .collect(),
    );
    for record in &records {
        let Some(id) = record["id"].as_str() else {
            continue;
        };
        let solver = record["derived_from"]["solver"]
            .as_str()
            .unwrap_or_default()
            .to_ascii_lowercase();
        for (needle, name) in [
            ("gmsh", "Gmsh"),
            ("calculix", "CalculiX"),
            ("ccx", "CalculiX"),
            ("slicer", "slicer"),
        ] {
            if solver.contains(needle) {
                tool_users.entry(name).or_default().push(id.to_owned());
            }
        }
    }
    for (identity, used_by) in tool_users {
        if let Some(version) = external_tool_version(identity) {
            entries.push(
                json!({"kind":"tool","identity":identity,"version":version,"used_by":used_by}),
            );
        } else {
            entries
                .push(json!({"kind":"tool","identity":identity,"version":null,"used_by":used_by}));
        }
    }
    Value::Array(entries)
}

/// The profile to compare: the one asked for (`--profile` or SCAD_REQUIREMENTS_PROFILE), else the one approved.
pub(crate) fn freshness_profile<'a>(approved: &'a Value, requested: Option<&'a str>) -> &'a str {
    requested
        .or_else(|| {
            approved["freshness"]
                .as_array()?
                .iter()
                .find(|entry| entry["kind"] == "profile")?["version"]
                .as_str()
        })
        .unwrap_or("all")
}

pub(crate) fn stale_freshness(approved: &Value, current_profile: &str) -> Vec<String> {
    let Some(entries) = approved["freshness"].as_array() else {
        return vec!["no freshness manifest (approved before 2.2)".into()];
    };
    let mut stale = Vec::new();
    for entry in entries {
        let kind = entry["kind"].as_str().unwrap_or("input");
        let identity = entry["identity"].as_str().unwrap_or("unknown");
        let ids = entry["used_by"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .collect::<Vec<_>>()
            .join(", ");
        let reason = match kind {
            "checker" => (entry["version"].as_str() != Some(scad_checks::checker_version()))
                .then(|| "changed".to_owned()),
            "profile" => {
                (entry["version"].as_str() != Some(current_profile)).then(|| "changed".to_owned())
            }
            "environment" if identity == "OPENSCADPATH" => {
                let current = std::env::var_os("OPENSCADPATH")
                    .map(|value| value.to_string_lossy().into_owned())
                    .unwrap_or_default();
                (entry["version"].as_str() != Some(&current)).then(|| "changed".to_owned())
            }
            "tool" => {
                if entry["version"].as_str().is_none() {
                    Some("UNVERIFIED (unavailable)".into())
                } else {
                    match external_tool_version(identity) {
                        Some(version) => (entry["version"].as_str() != Some(&version))
                            .then(|| "changed".to_owned()),
                        None => Some("UNVERIFIED (unavailable)".into()),
                    }
                }
            }
            _ => match fs::read(identity) {
                Ok(bytes) => (entry["sha256"].as_str()
                    != Some(&format!("{:x}", Sha256::digest(bytes))))
                .then(|| "changed".to_owned()),
                Err(_) => Some("missing".to_owned()),
            },
        };
        if let Some(reason) = reason {
            stale.push(format!("{identity} {reason} (used by {ids})"));
        }
    }
    stale
}

pub(crate) fn approve_variant(
    project: &std::path::Path,
    id: &str,
    quote: &str,
    profile: &str,
) -> Result<(), (i32, String)> {
    if quote.trim().chars().count() < scad_core::MIN_QUOTE {
        return Err((4, "approve needs a sufficiently long --quote".into()));
    }
    let project = fs::canonicalize(project).map_err(|e| (4, e.to_string()))?;
    let report_path = project.join("build/variants/report.json");
    let report: Value = fs::read(&report_path)
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .ok_or((2, "variant exploration report is missing".into()))?;
    let variant = report["variants"]
        .as_array()
        .and_then(|rows| rows.iter().find(|row| row["id"] == id))
        .cloned()
        .ok_or((4, format!("variant {id} not found")))?;
    if variant["bucket"] != "PASS" {
        // R2.4: name waivers that no longer cover anything because their expiry has passed.
        let today = scad_checks::requirements::today();
        let expired: Vec<String> = scad_checks::requirements::load(
            &project,
            &project.join(scad_checks::requirements::DEFAULT_FILE),
        )
        .ok()
        .and_then(|spec| scad_checks::requirements::load_waivers(&project, &spec, &today).ok())
        .unwrap_or_default()
        .into_iter()
        .filter(|w| w.expiry < today)
        .map(|w| format!("waiver {} expired {}", w.id, w.expiry))
        .collect();
        let expired = if expired.is_empty() {
            String::new()
        } else {
            format!("; {}", expired.join("; "))
        };
        return Err((
            if variant["bucket"] == "REJECTED" {
                3
            } else {
                5
            },
            format!(
                "approval refused: variant {id} is {} ({}){expired}",
                variant["bucket"], variant["reason"]
            ),
        ));
    }
    // Preserve verdict order: a recorded rejection or provisional result is reported before
    // missing freshness metadata can downgrade it to NOT CHECKED.
    if report["model_hash"].as_str() != Some(&model_hash(&project).map_err(|e| (4, e))?) {
        return Err((
            2,
            "approval refused: model inputs changed since variant exploration".into(),
        ));
    }
    let source_path = report["source_path"]
        .as_str()
        .ok_or((2, "variant exploration source input is missing".into()))?;
    let source_bytes = fs::read(source_path)
        .map_err(|_| (2, "variant exploration source input is missing".into()))?;
    if report["source_sha256"].as_str() != Some(&format!("{:x}", Sha256::digest(&source_bytes))) {
        return Err((
            2,
            "approval refused: variant exploration source input changed".into(),
        ));
    }
    let overrides = variant["overrides"]
        .as_object()
        .ok_or((4, "variant parameters are missing".into()))?;
    let defines: Vec<String> = overrides
        .iter()
        .map(|(name, value)| {
            let literal = value
                .as_str()
                .map(|s| serde_json::to_string(s).unwrap_or_default())
                .unwrap_or_else(|| value.to_string());
            format!("{name}={literal}")
        })
        .collect();
    let run = validate::run_with_options(
        &project,
        None,
        &defines,
        Some(&std::path::PathBuf::from("build/approval-variant").join(id)),
        true,
    )
    .map_err(|e| (4, e))?;
    if !run.verdict.is_pass() {
        return Err((
            match run.verdict {
                scad_core::Verdict::Fail => 3,
                scad_core::Verdict::Inconclusive(_) => 5,
                _ => 2,
            },
            format!("approval refused: rerun verdict is {:?}", run.verdict),
        ));
    }
    // Lock only after the rerun: run_validation takes the same flock and would self-deadlock.
    let _project_lock = validate::lock_project(&project)
        .map_err(|error| (2, format!("cannot lock project: {error}")))?;
    let hash = model_hash(&project).map_err(|e| (4, e))?;
    let verdicts = record_verdicts(&run);
    let spec_path = project.join(scad_checks::requirements::DEFAULT_FILE);
    let spec = scad_checks::requirements::load(&project, &spec_path)
        .map_err(|error| (2, format!("requirements cannot be loaded: {error}")))?;
    let records = run
        .json
        .as_ref()
        .and_then(|value| value["records"].as_array())
        .cloned()
        .unwrap_or_default();
    let waivers = scad_checks::requirements::load_waivers(
        &project,
        &spec,
        &scad_checks::requirements::today(),
    )
    .map_err(|error| (4, error))?;
    let today = scad_checks::requirements::today();
    let (gate_verdict, coverage_rows) =
        scad_checks::requirements::variant_gate(&spec, &records, &waivers, &today);
    if !gate_verdict.is_pass() && gate_verdict != scad_core::Verdict::Done {
        let blocking_row = coverage_rows.iter().find(|row| {
            row.verdict != scad_checks::requirements::Covered::Pass
                && row.verdict != scad_checks::requirements::Covered::Waived
        });
        let blocking = blocking_row.map(|row| row.id.as_str()).unwrap_or("unknown");
        let detail = blocking_row
            .and_then(|row| row.detail.as_deref())
            .unwrap_or("");
        return Err((
            match gate_verdict {
                scad_core::Verdict::Fail => 3,
                scad_core::Verdict::Inconclusive(_) => 5,
                _ => 2,
            },
            format!(
                "approval refused: requirement {blocking} gate is {:?} {detail}",
                gate_verdict
            ),
        ));
    }
    let lock_path = project.join("requirements.lock");
    let mut requirement_lock: Value = fs::read(&lock_path)
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .filter(Value::is_object)
        .ok_or((
            2,
            "requirements.lock requirement approval is missing or invalid".into(),
        ))?;
    if !scad_checks::requirements::approval_state(&project, &spec, "all").approved {
        return Err((
            2,
            "requirements.lock has no current requirement approval".into(),
        ));
    }
    let freshness = freshness_manifest(&project, &run, &coverage_rows, profile);
    let approved = json!({"schema":1,"variant":id,"model_hash":hash,"parameters":variant["overrides"],"sampler":report["sampler"],"seed":report["seed"],"budget":report["budget"],"tool_versions":{"openscad":run.json.as_ref().and_then(|v|v.get("openscad_version")).cloned().unwrap_or(Value::Null),"scad_check":scad_checks::checker_version()},"verdicts":verdicts,"freshness":freshness,"quote":quote.trim()});
    let coverage = Value::Array(
        coverage_rows
            .iter()
            .map(|row| {
                let margins = records
                    .iter()
                    .filter(|record| {
                        row.records
                            .contains(&record["id"].as_str().unwrap_or_default().to_owned())
                    })
                    .map(|record| {
                        json!({
                            "record": record["id"],
                            "measured": record["measured"],
                            "limit": record["resolve"]
                        })
                    })
                    .collect::<Vec<_>>();
                json!({
                    "id": row.id, "verdict": row.verdict.label(), "records": row.records,
                    "evidence": row.evidence, "subjects_passed": row.subjects_passed,
                "subjects_total": row.subjects_total, "detail": row.detail, "margins": margins
                })
            })
            .collect(),
    );
    let applied_waivers: Vec<_> = waivers
        .iter()
        .filter(|w| {
            coverage_rows.iter().any(|r| {
                r.id == w.requirement && r.verdict == scad_checks::requirements::Covered::Waived
            })
        })
        .collect();
    let lock_block = json!({"variant":id,"model_hash":hash,"parameters":variant["overrides"],"sampler":report["sampler"],"seed":report["seed"],"budget":report["budget"],"exploration":report["summary"],"coverage":coverage,"waivers":applied_waivers,"verdicts":verdicts,"quote":quote.trim()});
    requirement_lock["variant_approval"] = lock_block;
    let approved_path = project.join("approved.json");
    let approved_tmp = project.join("approved.json.tmp");
    let lock_tmp = project.join("requirements.lock.variant.tmp");
    let cleanup = || {
        let _ = fs::remove_file(&approved_tmp);
        let _ = fs::remove_file(&lock_tmp);
    };
    fs::write(
        &approved_tmp,
        serde_json::to_vec_pretty(&approved).unwrap_or_default(),
    )
    .map_err(|error| (4, error.to_string()))?;
    if let Err(error) = scad_checks::receipt_sign::sign(&approved_tmp) {
        cleanup();
        return Err((4, error.to_string()));
    }
    if let Err(error) = fs::write(
        &lock_tmp,
        serde_json::to_vec_pretty(&requirement_lock).unwrap_or_default(),
    ) {
        cleanup();
        return Err((4, error.to_string()));
    }
    let previous_approved = fs::read(&approved_path).ok();
    if let Err(error) = fs::rename(&approved_tmp, &approved_path) {
        cleanup();
        return Err((4, error.to_string()));
    }
    if let Err(error) = fs::rename(&lock_tmp, &lock_path) {
        if let Some(previous) = previous_approved {
            let restore = project.join("approved.json.restore.tmp");
            if fs::write(&restore, previous).is_ok() {
                let _ = fs::rename(restore, &approved_path);
            }
        } else {
            let _ = fs::remove_file(&approved_path);
        }
        cleanup();
        return Err((4, error.to_string()));
    }
    Ok(())
}

pub(crate) fn verify_approved(
    project: &std::path::Path,
    file: &std::path::Path,
    requested_profile: Option<&str>,
) -> Result<scad_core::Checked, (i32, String)> {
    let project = fs::canonicalize(project).map_err(|e| (4, e.to_string()))?;
    let path = if file.is_absolute() {
        file.to_path_buf()
    } else {
        project.join(file)
    };
    let approved: Value = fs::read(&path)
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .ok_or((4, "approved.json cannot be read".into()))?;
    let locked: Value = fs::read(project.join("requirements.lock"))
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .ok_or((
            3,
            "verification failed: requirements.lock is missing or invalid".into(),
        ))?;
    let variant_lock = &locked["variant_approval"];
    if approved["model_hash"] != variant_lock["model_hash"] {
        return Err((3, "verification failed: field model_hash changed".into()));
    }
    let mut compared = 1usize;
    if approved["parameters"] != variant_lock["parameters"] {
        let changed = approved["parameters"]
            .as_object()
            .into_iter()
            .flatten()
            .find(|(name, value)| variant_lock["parameters"][*name] != **value)
            .map(|(name, _)| name.as_str())
            .unwrap_or("unknown");
        return Err((
            3,
            format!("verification failed: field parameters.{changed} changed"),
        ));
    }
    compared += approved["parameters"]
        .as_object()
        .map_or(1, serde_json::Map::len);
    if approved["verdicts"] != variant_lock["verdicts"] {
        return Err((3, "verification failed: field verdicts changed".into()));
    }
    compared += approved["verdicts"]
        .as_object()
        .map_or(1, serde_json::Map::len);
    if !scad_checks::receipt_sign::verify(&approved) {
        return Err((3, "verification failed: field signature is invalid".into()));
    }
    compared += 1;
    if approved.get("freshness").is_some() {
        let stale = stale_freshness(&approved, freshness_profile(&approved, requested_profile));
        if !stale.is_empty() {
            return Err((
                3,
                format!("verification failed: stale evidence: {}", stale.join("; ")),
            ));
        }
    }
    let current_hash = model_hash(&project).map_err(|e| (4, e))?;
    if approved["model_hash"].as_str() != Some(&current_hash) {
        return Err((3, "verification failed: field model_hash changed".into()));
    }
    compared += 1;
    let overrides = approved["parameters"]
        .as_object()
        .ok_or((3, "verification failed: field parameters is invalid".into()))?;
    let defines: Vec<String> = overrides
        .iter()
        .map(|(n, v)| {
            format!(
                "{n}={}",
                v.as_str()
                    .map(|s| serde_json::to_string(s).unwrap_or_default())
                    .unwrap_or_else(|| v.to_string())
            )
        })
        .collect();
    let run = validate::run_with_options(
        &project,
        None,
        &defines,
        Some(&std::path::PathBuf::from("build/approval-verify")),
        true,
    )
    .map_err(|e| (4, e))?;
    let verdicts = record_verdicts(&run);
    if verdicts != approved["verdicts"] {
        let empty = serde_json::Map::new();
        let (now, then) = (
            verdicts.as_object().unwrap_or(&empty),
            approved["verdicts"].as_object().unwrap_or(&empty),
        );
        let changed: Vec<String> = now
            .keys()
            .chain(then.keys().filter(|k| !now.contains_key(*k)))
            .filter(|k| now.get(*k) != then.get(*k))
            .map(|k| {
                format!(
                    "{k}: {} -> {}",
                    then.get(k).unwrap_or(&Value::Null),
                    now.get(k).unwrap_or(&Value::Null)
                )
            })
            .collect();
        return Err((
            3,
            format!(
                "verification failed: field verdicts changed ({})",
                changed.join("; ")
            ),
        ));
    }
    compared += verdicts.as_object().map_or(1, serde_json::Map::len);
    let tool_version = run
        .json
        .as_ref()
        .and_then(|v| v.get("openscad_version"))
        .cloned()
        .unwrap_or(Value::Null);
    if tool_version != approved["tool_versions"]["openscad"] {
        return Err((3, "verification failed: field tool_versions changed".into()));
    }
    compared += 1;
    if approved["tool_versions"]["scad_check"].as_str() != Some(scad_checks::checker_version()) {
        return Err((3, "verification failed: field tool_versions changed".into()));
    }
    compared += 1;
    if !run.verdict.is_pass() {
        return Err((
            3,
            format!("verification failed: rerun verdict {:?}", run.verdict),
        ));
    }
    let Some(checked) = scad_core::Checked::new(compared) else {
        return Err((5, "verification compared no fields".into()));
    };
    Ok(checked)
}

fn usage(message: &str) -> CliOutput {
    CliOutput {
        stderr: format!("ERROR: {message}\n"),
        exit_code: 4,
        ..CliOutput::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use scad_checks::requirements::{Profile, Requirement, Spec};
    use std::collections::BTreeMap;

    // Restored from 6405eec (PR 260); PR 268 dropped them. No waivers, fixed date.
    const TODAY: &str = "2026-12-13";

    #[test]
    fn render_tool_failure_is_inconclusive_but_an_independent_fail_wins() {
        let render_records = json!([
            {
                "check": "budget",
                "verdict": "INCONCLUSIVE",
                "assumptions": ["CSG export for part.scad unavailable: injected solver crash"]
            },
            {"check": "connectivity", "verdict": "FAIL", "evidence_class": "UNKNOWN"}
        ]);
        assert_eq!(
            effective_verdict(&scad_core::Verdict::Fail, None, &render_records),
            scad_core::Verdict::Inconclusive("OpenSCAD render unavailable".into())
        );

        let records_with_geometry_failure = json!([
            {
                "check": "budget",
                "verdict": "INCONCLUSIVE",
                "assumptions": ["CSG export for part.scad unavailable: injected solver crash"]
            },
            {"check": "connectivity", "verdict": "FAIL", "evidence_class": "UNKNOWN"},
            {"check": "dimensions", "verdict": "FAIL", "evidence_class": "MEASURED"}
        ]);
        assert_eq!(
            effective_verdict(
                &scad_core::Verdict::Fail,
                None,
                &records_with_geometry_failure
            ),
            scad_core::Verdict::Fail
        );

        let records_with_measured_connectivity_failure = json!([
            {
                "check": "budget",
                "verdict": "INCONCLUSIVE",
                "assumptions": ["CSG export for part.scad unavailable: injected solver crash"]
            },
            {
                "check": "connectivity",
                "verdict": "FAIL",
                "evidence_class": "MEASURED",
                "measured": {"value": 0}
            }
        ]);
        assert_eq!(
            effective_verdict(
                &scad_core::Verdict::Fail,
                None,
                &records_with_measured_connectivity_failure
            ),
            scad_core::Verdict::Fail
        );
    }

    #[test]
    fn passed_outcome_with_done_gate_keeps_pass_bucket() {
        let outcome = scad_core::Verdict::Passed(scad_core::Checked::new(2).unwrap());
        let effective = effective_verdict(&outcome, Some(&scad_core::Verdict::Done), &json!([]));
        assert_eq!(bucket(&effective), "PASS");
    }

    fn gate_spec(min_evidence: Option<&str>) -> Spec {
        Spec {
            requirements: vec![Requirement {
                id: "REQ-A".into(),
                parent: None,
                rationale: None,
                method: None,
                status: None,
                check: "dimensions".into(),
                record_id: None,
                feature_id: None,
                selected_part: None,
                subjects: vec![],
                min_evidence: min_evidence.map(str::to_owned),
                motion_range: None,
                parameter_effect: None,
            }],
            profiles: BTreeMap::<String, Profile>::new(),
            sha256: String::new(),
        }
    }

    #[test]
    fn variant_gate_reports_missing_requirement_as_unverified() {
        let (verdict, rows) = requirements::variant_gate(&gate_spec(None), &[], &[], TODAY);
        assert_eq!(
            verdict,
            scad_core::Verdict::NotApplicable("unverified".into())
        );
        assert_eq!(rows[0].verdict, requirements::Covered::Unverified);
        assert!(rows[0].records.is_empty());
    }

    #[test]
    fn variant_gate_blocks_declared_weak_evidence_and_preserves_fail_precedence() {
        let spec = gate_spec(Some("MEASURED"));
        let weak = json!({"id":"dimension record","check":"dimensions","verdict":"PASS","evidence_class":"ESTIMATED"});
        let (verdict, rows) = requirements::variant_gate(&spec, &[weak], &[], TODAY);
        assert_eq!(rows[0].verdict, requirements::Covered::Pass);
        assert_eq!(
            verdict,
            scad_core::Verdict::NotApplicable("evidence".into())
        );

        let failed = json!({"id":"dimension record","check":"dimensions","verdict":"FAIL","evidence_class":"ESTIMATED"});
        let (verdict, _) = requirements::variant_gate(&spec, &[failed], &[], TODAY);
        assert_eq!(verdict, scad_core::Verdict::Fail);
    }

    #[test]
    fn gate_failure_precedes_a_different_missing_requirement() {
        let mut spec = gate_spec(None);
        spec.requirements.push(Requirement {
            id: "REQ-MISSING".into(),
            parent: None,
            rationale: None,
            method: None,
            status: None,
            check: "render".into(),
            record_id: None,
            feature_id: None,
            selected_part: None,
            subjects: vec![],
            min_evidence: None,
            motion_range: None,
            parameter_effect: None,
        });
        let failed = json!({"id":"dimension record","check":"dimensions","verdict":"FAIL","evidence_class":"ESTIMATED"});
        let (verdict, rows) = requirements::variant_gate(&spec, &[failed], &[], TODAY);
        assert_eq!(rows[1].verdict, requirements::Covered::Unverified);
        assert_eq!(verdict, scad_core::Verdict::Fail);
    }

    #[test]
    fn two_variant_grid_coverage_passes_only_when_every_record_is_present() {
        let mut spec = gate_spec(None);
        spec.requirements.push(Requirement {
            id: "REQ-RENDER".into(),
            parent: None,
            rationale: None,
            method: None,
            status: None,
            check: "render".into(),
            record_id: None,
            feature_id: None,
            selected_part: None,
            subjects: vec![],
            min_evidence: None,
            motion_range: None,
            parameter_effect: None,
        });
        let complete = vec![
            json!({"id":"dimensions A","check":"dimensions","verdict":"PASS","evidence_class":"MEASURED"}),
            json!({"id":"render A","check":"render","verdict":"PASS","evidence_class":"MEASURED"}),
        ];
        let missing = vec![complete[0].clone()];
        let (complete_gate, complete_rows) =
            requirements::variant_gate(&spec, &complete, &[], TODAY);
        let (missing_gate, missing_rows) = requirements::variant_gate(&spec, &missing, &[], TODAY);
        assert_eq!(
            complete_gate,
            scad_core::Verdict::Passed(scad_core::Checked::new(2).unwrap())
        );
        assert!(
            complete_rows
                .iter()
                .all(|row| row.verdict == requirements::Covered::Pass)
        );
        assert_eq!(bucket(&complete_gate), "PASS");
        assert_eq!(missing_rows[1].verdict, requirements::Covered::Unverified);
        assert!(missing_rows[1].records.is_empty());
        assert_eq!(bucket(&missing_gate), "PROVISIONAL");
    }
    #[test]
    fn rejects_oversize_factorial_with_count() {
        let grid = json!({"params":{"wall":[1.0,2.0],"fillet":[0.5,1.0]},"max_variants":3});
        assert_eq!(
            grid_values(&grid).unwrap_err(),
            "grid contains 4 variants, exceeding max_variants 3"
        );
    }
    #[test]
    fn expands_full_factorial_grid() {
        let rows =
            grid_values(&json!({"params":{"wall":[1.0,2.0],"fillet":[0.5]},"max_variants":2}))
                .unwrap();
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[1]["wall"], 2.0);
    }

    #[test]
    fn h4_grid_accepts_each_json_literal_kind_and_rejects_compound_values() {
        let grid = json!({
            "params": {"number": [1], "bool": [true], "string": ["x"]},
            "max_variants": 1
        });
        let row = grid_values(&grid).unwrap().remove(0);
        assert_eq!(row["number"], 1);
        assert_eq!(row["bool"], true);
        assert_eq!(row["string"], "x");

        for value in [json!(null), json!([]), json!({"nested": 1})] {
            assert!(
                grid_values(&json!({"params":{"x":[value]},"max_variants":1})).is_err(),
                "accepted non-literal value {value}"
            );
        }
        assert!(grid_values(&json!({"params":{"x":[]},"max_variants":1})).is_err());
    }
    #[test]
    fn fail_takes_precedence_over_missing_or_inconclusive_data() {
        assert_eq!(bucket(&scad_core::Verdict::Fail), "REJECTED");
        assert_eq!(bucket(&scad_core::Verdict::Pass), "PASS");
        assert_eq!(
            bucket(&scad_core::Verdict::NotApplicable("no parts".into())),
            "PROVISIONAL"
        );
        assert_eq!(
            bucket(&scad_core::Verdict::Inconclusive(
                "required record absent".into()
            )),
            "PROVISIONAL"
        );
    }
    #[test]
    fn blocking_failure_precedes_an_earlier_inconclusive_check() {
        let lines = vec![
            "CHECK_RESULT missing=INCONCLUSIVE".into(),
            "CHECK_RESULT wall=FAIL".into(),
        ];
        assert_eq!(first_blocking(&lines).as_deref(), Some("wall"));
    }
    #[test]
    fn lhs_is_seeded_and_has_one_sample_per_continuous_stratum() {
        let spec = json!({"params":{"x":{"min":0,"max":1}},"max_variants":8});
        let a = lhs_values(&spec, 42, 8).unwrap();
        assert_eq!(a, lhs_values(&spec, 42, 8).unwrap());
        assert_ne!(a, lhs_values(&spec, 43, 8).unwrap());
        for stratum in 0..8 {
            let lower = f64::from(stratum) / 8.0;
            let upper = f64::from(stratum + 1) / 8.0;
            assert_eq!(
                a.iter()
                    .filter(|r| {
                        let x = scad_core::num::produced(&r["x"]).unwrap();
                        x >= lower && x < upper
                    })
                    .count(),
                1
            );
        }
    }
    #[test]
    fn lhs_rejects_zero_or_over_limit_budget() {
        let spec = json!({"params":{"x":{"min":0,"max":1}},"max_variants":2});
        assert!(lhs_values(&spec, 1, 0).is_err());
        assert!(lhs_values(&spec, 1, 3).is_err());
    }

    #[test]
    fn h4_integer_lhs_rejects_each_non_integer_endpoint_independently() {
        for (min, max) in [(1.5, 4.0), (1.0, 4.5)] {
            let spec =
                json!({"params":{"x":{"min":min,"max":max,"type":"integer"}},"max_variants":2});
            assert!(lhs_values(&spec, 1, 2).is_err(), "accepted [{min}, {max}]");
        }
    }

    #[test]
    fn integer_lhs_covers_each_integer_when_budget_matches_range_size() {
        let spec = json!({"params":{"x":{"min":2,"max":5,"type":"integer"}},"max_variants":4});
        let rows = lhs_values(&spec, 918, 4).unwrap();
        let mut values = rows
            .iter()
            .map(|row| row["x"].as_i64().unwrap())
            .collect::<Vec<_>>();
        values.sort_unstable();
        assert_eq!(values, vec![2, 3, 4, 5]);
    }

    #[test]
    fn h4_lhs_accepts_each_literal_kind_and_rejects_compound_values() {
        let spec = json!({
            "params": {"number": [1], "bool": [false], "string": ["x"]},
            "max_variants": 1
        });
        let row = lhs_values(&spec, 2, 1).unwrap().remove(0);
        assert_eq!(row["number"], 1);
        assert_eq!(row["bool"], false);
        assert_eq!(row["string"], "x");

        for value in [json!(null), json!([]), json!({"nested": 1})] {
            assert!(
                lhs_values(&json!({"params":{"x":[value]},"max_variants":1}), 2, 1).is_err(),
                "accepted non-literal value {value}"
            );
        }
        assert!(lhs_values(&json!({"params":{"x":[]},"max_variants":1}), 2, 1).is_err());
    }

    #[test]
    fn h4_lhs_array_sampling_visits_each_equal_stratum_once() {
        let spec = json!({
            "params": {"x": [10, 20, 30, 40]},
            "max_variants": 4
        });
        let mut values = lhs_values(&spec, 42, 4)
            .unwrap()
            .into_iter()
            .map(|row| row["x"].as_i64().unwrap())
            .collect::<Vec<_>>();
        values.sort_unstable();
        assert_eq!(values, vec![10, 20, 30, 40]);
    }

    #[test]
    fn h4_lhs_rng_output_is_stable_for_a_fixed_seed() {
        let spec = json!({"params":{"x":{"min":0,"max":1}},"max_variants":4});
        let values = lhs_values(&spec, 42, 4)
            .unwrap()
            .into_iter()
            .map(|row| row["x"].clone())
            .collect::<Vec<_>>();
        assert_eq!(
            values,
            vec![
                json!(0.586_047_679_130_909_4),
                json!(0.009_507_542_135_061_553),
                json!(0.967_057_019_136_633_1),
                json!(0.304_601_298_428_046_06),
            ]
        );
    }

    #[test]
    fn h4_shuffle_uses_both_orders_for_two_items_across_fixed_seeds() {
        let mut identity = false;
        let mut swapped = false;
        for seed in 0..32 {
            let mut values = [0, 1];
            shuffle(&mut values, &mut SplitMix64(seed));
            identity |= values == [0, 1];
            swapped |= values == [1, 0];
        }
        assert!(identity, "shuffle never preserved the two-item order");
        assert!(swapped, "shuffle never changed the two-item order");
    }

    #[test]
    fn h4_model_hash_tracks_inputs_and_ignores_generated_or_approval_files() {
        let project =
            std::env::temp_dir().join(format!("variants-hash-{}", scad_core::unique_suffix()));
        fs::create_dir_all(project.join("build")).unwrap();
        fs::create_dir_all(project.join(".git")).unwrap();
        fs::write(project.join("part.scad"), "cube(1);").unwrap();
        let initial = model_hash(&project).unwrap();
        fs::write(project.join("build/generated.stl"), "generated").unwrap();
        fs::write(project.join(".git/HEAD"), "generated").unwrap();
        fs::write(project.join("approved.json"), "approval").unwrap();
        fs::write(project.join("requirements.lock"), "lock").unwrap();
        fs::write(project.join("receipt.key"), "key").unwrap();
        fs::write(project.join(".scad-check.lock"), "lock").unwrap();
        assert_eq!(model_hash(&project).unwrap(), initial);
        fs::write(project.join("part.scad"), "cube(2);").unwrap();
        assert_ne!(model_hash(&project).unwrap(), initial);
        fs::remove_dir_all(project).unwrap();
    }

    #[test]
    fn h4_usage_keeps_diagnostic_on_stderr_and_usage_exit_code() {
        let output = usage("bad variants input");
        assert_eq!(output.exit_code, 4);
        assert_eq!(output.stderr, "ERROR: bad variants input\n");
    }

    #[test]
    fn h4_variants_requires_project_to_be_a_directory() {
        let project_file = std::env::temp_dir().join(format!(
            "variants-project-file-{}",
            scad_core::unique_suffix()
        ));
        let grid_path =
            std::env::temp_dir().join(format!("variants-grid-{}", scad_core::unique_suffix()));
        fs::write(&project_file, "not a directory").unwrap();
        fs::write(&grid_path, r#"{"params":{"x":[1]},"max_variants":1}"#).unwrap();

        let output = Variants {
            project: project_file.clone(),
            grid: Some(grid_path.clone()),
            sample: None,
            ranges: None,
            seed: None,
            budget: None,
            out: None,
            no_cascade: false,
        }
        .run();

        assert_eq!(output.exit_code, 4);
        assert_eq!(output.stderr, "ERROR: invalid project directory\n");
        fs::remove_file(project_file).unwrap();
        fs::remove_file(grid_path).unwrap();
    }

    #[test]
    fn h4_approval_quote_checks_the_minimum_length() {
        let project =
            std::env::temp_dir().join(format!("variants-quote-{}", scad_core::unique_suffix()));
        fs::create_dir_all(&project).unwrap();
        let exactly_minimum = "x".repeat(scad_core::MIN_QUOTE);
        let result = approve_variant(&project, "001", &exactly_minimum, "all").unwrap_err();
        assert_eq!(result.0, 2);
        assert_eq!(result.1, "variant exploration report is missing");

        let too_short = "x".repeat(scad_core::MIN_QUOTE - 1);
        assert_eq!(
            approve_variant(&project, "001", &too_short, "all")
                .unwrap_err()
                .0,
            4
        );
        fs::remove_dir_all(project).unwrap();
    }

    #[test]
    fn freshness_manifest_detects_changed_external_input_and_names_dependents() {
        let path =
            std::env::temp_dir().join(format!("approval-freshness-{}", scad_core::unique_suffix()));
        fs::write(&path, "original").unwrap();
        let approved = json!({"freshness":[{"kind":"material_source","identity":path,"sha256":format!("{:x}", Sha256::digest(b"original")),"used_by":["REQ-3","strength:part_a"]},{"kind":"profile","identity":"requirements profile","version":"all","used_by":["REQ-3"]}]});
        assert!(stale_freshness(&approved, "all").is_empty());
        assert!(stale_freshness(&approved, "print")[0].contains("requirements profile changed"));
        let current_library_path = std::env::var_os("OPENSCADPATH")
            .map(|value| value.to_string_lossy().into_owned())
            .unwrap_or_default();
        let path_manifest = json!({"freshness":[{"kind":"environment","identity":"OPENSCADPATH","version":current_library_path,"used_by":["REQ-3"]}]});
        assert!(stale_freshness(&path_manifest, "all").is_empty());
        let changed_path = json!({"freshness":[{"kind":"environment","identity":"OPENSCADPATH","version":"/different/library","used_by":["REQ-3"]}]});
        assert!(stale_freshness(&changed_path, "all")[0].contains("OPENSCADPATH changed"));
        let unavailable = json!({"freshness":[{"kind":"tool","identity":"CalculiX","version":null,"used_by":["fea:part_a"]}]});
        assert!(stale_freshness(&unavailable, "all")[0].contains("UNVERIFIED (unavailable)"));
        fs::write(&path, "changed").unwrap();
        let stale = stale_freshness(&approved, "all").join("; ");
        assert!(stale.contains("changed"), "{stale}");
        assert!(stale.contains("REQ-3, strength:part_a"), "{stale}");
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn verify_without_a_requested_profile_compares_against_the_approved_profile() {
        let approved = json!({"freshness":[{"kind":"profile","identity":"requirements profile","version":"print","used_by":["REQ-3"]}]});
        assert_eq!(freshness_profile(&approved, None), "print");
        assert!(stale_freshness(&approved, freshness_profile(&approved, None)).is_empty());
        assert!(
            stale_freshness(&approved, freshness_profile(&approved, Some("all")))[0]
                .contains("requirements profile changed")
        );
        assert_eq!(freshness_profile(&json!({}), None), "all");
    }

    #[test]
    fn freshness_manifest_collects_material_files_from_run_records_and_requirements() {
        let root = std::env::temp_dir().join(format!(
            "approval-material-freshness-{}",
            scad_core::unique_suffix()
        ));
        fs::create_dir_all(&root).unwrap();
        let material = root.join("materials.json");
        fs::write(&material, r#"{"PLA":{"hdT":55}}"#).unwrap();
        let record_id = "strength:part_a";
        let run = scad_core::Outcome {
            verdict: scad_core::Verdict::Pass,
            lines: Vec::new(),
            stderr_lines: Vec::new(),
            json: Some(json!({"records":[{
                "id":record_id,
                "derived_from":{"material_source":{"name":material,"sha256":"run-record-hash"}}
            }]})),
        };
        let coverage = [scad_checks::requirements::Row {
            id: "REQ-3".into(),
            parent: None,
            method: None,
            status: None,
            verdict: scad_checks::requirements::Covered::Pass,
            evidence: None,
            records: vec![record_id.into()],
            subjects_passed: 1,
            subjects_total: 1,
            detail: None,
        }];
        let manifest = freshness_manifest(&root.join("project"), &run, &coverage, "all");
        let entry = manifest
            .as_array()
            .unwrap()
            .iter()
            .find(|entry| entry["kind"] == "material_source")
            .unwrap();
        assert_eq!(
            entry["identity"],
            material.canonicalize().unwrap().display().to_string()
        );
        assert_eq!(entry["used_by"], json!([record_id, "REQ-3"]));
        assert_eq!(
            entry["sha256"],
            format!("{:x}", Sha256::digest(fs::read(&material).unwrap()))
        );
        // Only the material entry: the OpenSCAD tool entry depends on whether OpenSCAD is installed here.
        let approved = json!({"freshness":[entry.clone()]});
        assert!(stale_freshness(&approved, "all").is_empty());
        fs::write(&material, r#"{"PLA":{"hdT":60}}"#).unwrap();
        let stale = stale_freshness(&approved, "all").join("; ");
        assert!(stale.contains("materials.json changed"), "{stale}");
        assert!(stale.contains("strength:part_a, REQ-3"), "{stale}");
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn freshness_tracks_nested_external_openscad_libraries() {
        let root = std::env::temp_dir().join(format!(
            "approval-library-freshness-{}",
            scad_core::unique_suffix()
        ));
        let project = root.join("project");
        let library_root = root.join("libraries");
        fs::create_dir_all(&project).unwrap();
        fs::create_dir_all(library_root.join("Example")).unwrap();
        let source = project.join("part.scad");
        let library = library_root.join("Example/main.scad");
        let nested = library_root.join("Example/nested.scad");
        fs::write(&source, "use <Example/main.scad>\n").unwrap();
        fs::write(&library, "include <nested.scad>\n").unwrap();
        fs::write(&nested, "function value() = 1;\n").unwrap();
        fs::write(project.join("libs.lock"), "Example 1.0.0 # locked\n").unwrap();

        let paths = openscad_library_paths(
            std::slice::from_ref(&source),
            std::slice::from_ref(&library_root),
            &project,
        );
        assert_eq!(paths.len(), 2, "{paths:?}");
        let approved = json!({"freshness":paths.iter().map(|path| json!({
            "kind":"openscad_library",
            "identity":path,
            "sha256":format!("{:x}", Sha256::digest(fs::read(path).unwrap())),
            "used_by":["render:part_a", "REQ-3"]
        })).collect::<Vec<_>>()});
        assert!(stale_freshness(&approved, "all").is_empty());
        fs::write(&nested, "function value() = 2;\n").unwrap();
        let stale = stale_freshness(&approved, "all").join("; ");
        assert!(stale.contains("nested.scad changed"), "{stale}");
        assert!(stale.contains("render:part_a, REQ-3"), "{stale}");
        fs::write(&source, "// library is only declared by libs.lock\n").unwrap();
        let locked_paths = openscad_library_paths(
            std::slice::from_ref(&source),
            std::slice::from_ref(&library_root),
            &project,
        );
        assert_eq!(
            locked_paths.len(),
            2,
            "libs.lock targets were missed: {locked_paths:?}"
        );
        fs::remove_dir_all(root).unwrap();
    }
}
