use crate::output::CliOutput;
use clap::Args;
use scad_checks::metrology::conformance::{assess, outcome};
use scad_core::{ExitMap, Verdict};

const EXIT: ExitMap = ExitMap {
    pass: 0,
    fail: 1,
    degraded: None,
    usage: 4,
    extra: &[("uncertainty zone", 2)],
};

#[derive(Clone, Debug, Args)]
pub(crate) struct Conformance {
    #[arg(long, allow_hyphen_values = true)]
    value: f64,
    #[arg(long, allow_hyphen_values = true)]
    lower: Option<f64>,
    #[arg(long, allow_hyphen_values = true)]
    upper: Option<f64>,
    #[arg(long = "u", value_name = "NAME=VALUE")]
    components: Vec<String>,
    /// Expanded uncertainty component; divided by --k before combination.
    #[arg(short = 'U', long = "U", value_name = "NAME=VALUE")]
    expanded_components: Vec<String>,
    /// Coverage factor for every --U component.
    #[arg(long, allow_hyphen_values = true)]
    k: Option<f64>,
    #[arg(long = "p-accept", default_value = "0.95", allow_hyphen_values = true)]
    p_accept: f64,
    #[arg(long = "p-reject", default_value = "0.95", allow_hyphen_values = true)]
    p_reject: f64,
    #[arg(long)]
    json: bool,
}
impl Conformance {
    pub(crate) fn run(self) -> CliOutput {
        let mut components = self
            .components
            .iter()
            .map(|s| {
                let (n, v) = s.split_once('=')?;
                Some((n.to_owned(), v.parse::<f64>().ok()?))
            })
            .collect::<Option<Vec<_>>>();
        let Some(mut components) = components.take() else {
            return CliOutput::from_outcome(
                scad_core::Outcome::new(Verdict::Usage("--u must be NAME=VALUE".into()), vec![]),
                EXIT,
            );
        };
        let expanded = self
            .expanded_components
            .iter()
            .map(|s| {
                let (n, v) = s.split_once('=')?;
                Some((n.to_owned(), v.parse::<f64>().ok()?))
            })
            .collect::<Option<Vec<_>>>();
        let Some(expanded) = expanded else {
            return usage("--U must be NAME=VALUE");
        };
        let mut expanded_inputs = Vec::new();
        if !expanded.is_empty() {
            let Some(k) = self.k.filter(|k| k.is_finite() && *k > 0.) else {
                return usage("--U requires a finite positive --k");
            };
            for (name, expanded) in expanded {
                components.push((name.clone(), expanded / k));
                expanded_inputs.push((name, expanded, k));
            }
        } else if self.k.is_some() {
            return usage("--k is only valid with --U");
        }
        if components.is_empty() {
            return usage("at least one --u or --U component is required");
        }
        match assess(
            self.value,
            self.lower,
            self.upper,
            &components,
            self.p_accept,
            self.p_reject,
        ) {
            Ok(mut r) => {
                r.expanded_inputs = expanded_inputs;
                let mut output = CliOutput::from_outcome(outcome(&r), EXIT);
                if self.json {
                    output.stdout = serde_json::json!({"verdict":format!("{:?}",r.decision).to_uppercase(),"p_c":r.p_c,"p_nc":r.p_nc,"p_acc":r.p_accept,"p_rej":r.p_reject,"u_c":r.combined,"acceptance_limits":r.acceptance,"rejection_limits":r.rejection,"components":r.components,"expanded_uncertainty_inputs":r.expanded_inputs,"distribution":"normal","rule_id":scad_checks::metrology::conformance::RULE_ID,"iso_clause_text_verified":false}).to_string();
                    output.stdout.push('\n');
                }
                output
            }
            Err(e) => {
                CliOutput::from_outcome(scad_core::Outcome::new(Verdict::Usage(e), vec![]), EXIT)
            }
        }
    }
}

fn usage(message: &str) -> CliOutput {
    CliOutput::from_outcome(
        scad_core::Outcome::new(Verdict::Usage(message.into()), vec![]),
        EXIT,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn parser_rejects_bad_component() {
        let c = Conformance {
            value: 0.,
            lower: Some(-1.),
            upper: Some(1.),
            components: vec!["u=0.1".into()],
            expanded_components: vec![],
            k: None,
            p_accept: 0.95,
            p_reject: 0.95,
            json: false,
        };
        assert_eq!(c.clone().run().exit_code, 0);
        let c = Conformance {
            components: vec!["bad".into()],
            ..c
        };
        assert_eq!(c.run().exit_code, 4);
    }

    #[test]
    fn expanded_uncertainty_is_divided_by_coverage_factor() {
        let output = Conformance {
            value: 0.,
            lower: Some(-1.),
            upper: Some(1.),
            components: vec![],
            expanded_components: vec!["scanner=0.04".into()],
            k: Some(2.),
            p_accept: 0.95,
            p_reject: 0.95,
            json: true,
        }
        .run();
        let data: serde_json::Value = serde_json::from_str(&output.stdout).unwrap();
        assert_eq!(output.exit_code, 0);
        assert_eq!(data["u_c"], 0.02);
        assert_eq!(data["components"][0][0], "scanner");
        assert_eq!(data["components"][0][1], 0.02);
        assert_eq!(data["expanded_uncertainty_inputs"][0][0], "scanner");
        assert_eq!(data["expanded_uncertainty_inputs"][0][1], 0.04);
        assert_eq!(data["expanded_uncertainty_inputs"][0][2], 2.0);
    }

    #[test]
    fn expanded_uncertainty_requires_valid_coverage_factor() {
        for k in [None, Some(0.), Some(f64::NAN)] {
            let output = Conformance {
                value: 0.,
                lower: Some(-1.),
                upper: Some(1.),
                components: vec![],
                expanded_components: vec!["scanner=0.04".into()],
                k,
                p_accept: 0.95,
                p_reject: 0.95,
                json: false,
            }
            .run();
            assert_eq!(output.exit_code, 4);
        }
    }
}
