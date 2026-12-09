//! Full-factorial parameter grid validation.
use crate::output::CliOutput;
use clap::Args;
use scad_checks::validate;
use serde_json::{Value, json};
use std::{collections::BTreeMap, fs, path::PathBuf};

#[derive(Debug, Args)]
pub(crate) struct Variants {
    #[arg(long)]
    project: PathBuf,
    #[arg(long)]
    grid: PathBuf,
    #[arg(long)]
    out: Option<PathBuf>,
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

fn bucket(verdict: &scad_core::Verdict) -> &'static str {
    match verdict {
        scad_core::Verdict::Pass => "PASS",
        scad_core::Verdict::Fail => "REJECTED",
        // Not applicable, degraded, inconclusive: nothing proved the gate passes.
        _ => "PROVISIONAL",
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
        let grid: Value = match fs::read(&self.grid)
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
        {
            Some(v) => v,
            None => return usage("could not read variants grid JSON"),
        };
        let rows = match grid_values(&grid) {
            Ok(rows) => rows,
            Err(error) => return usage(&error),
        };
        let project = match fs::canonicalize(&self.project) {
            Ok(p) if p.is_dir() => p,
            _ => return usage("invalid project directory"),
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
            let outcome =
                match validate::run_with_options(&project, None, &defines, Some(&relative)) {
                    Ok(o) => o,
                    Err(e) => {
                        return usage(&e);
                    }
                };
            let verdict_bucket = bucket(&outcome.verdict);
            let blocking = first_blocking(&outcome.lines);
            let records = outcome
                .json
                .as_ref()
                .and_then(|v| v.get("records"))
                .cloned()
                .unwrap_or_else(|| json!([]));
            let measurement = records.as_array()
                .and_then(|values| values.iter().find(|record| record["check"].as_str() == blocking.as_deref()))
                .map(|record| json!({"measured":record.get("measured").cloned().unwrap_or(Value::Null),"limit":record.get("resolve").cloned().unwrap_or(Value::Null)}))
                .unwrap_or_else(|| json!({"measured":null,"limit":null}));
            variants.push(json!({"id":id,"overrides":overrides,"bucket":verdict_bucket,"first_blocking_check":blocking,"measurement":measurement,"checks":outcome.json.as_ref().and_then(|v|v.get("checks")).cloned().unwrap_or(Value::Null),"records":records}));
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
        let mut rejection_counts = BTreeMap::<String, usize>::new();
        for variant in &variants {
            if variant["bucket"] == "REJECTED"
                && let Some(check) = variant["first_blocking_check"].as_str()
            {
                *rejection_counts.entry(check.to_owned()).or_default() += 1;
            }
        }
        let report = json!({"summary":{"pass":pass,"provisional":provisional,"rejected":rejected,"total":variants.len()},"rejections_by_check":rejection_counts,"variants":variants});
        if let Some(path) = self.out
            && fs::write(
                &path,
                serde_json::to_vec_pretty(&report).unwrap_or_default(),
            )
            .is_err()
        {
            return usage("could not write report");
        }
        let mut stdout = format!(
            "variants: {} total, {pass} PASS, {provisional} PROVISIONAL, {rejected} REJECTED\nID\tOVERRIDES\tBUCKET\tFIRST BLOCKING CHECK\tMEASURED\tLIMIT\n",
            variants.len()
        );
        for row in &variants {
            stdout.push_str(&format!(
                "{}\t{}\t{}\t{}\t{}\t{}\n",
                row["id"].as_str().unwrap_or(""),
                row["overrides"],
                row["bucket"].as_str().unwrap_or(""),
                row["first_blocking_check"].as_str().unwrap_or("-"),
                row["measurement"]["measured"],
                row["measurement"]["limit"]
            ));
        }
        for (check, count) in &rejection_counts {
            stdout.push_str(&format!("REJECTIONS {check}={count}\n"));
        }
        CliOutput {
            stdout,
            exit_code: if pass > 0 { 0 } else { 3 },
            ..CliOutput::default()
        }
    }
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
}
