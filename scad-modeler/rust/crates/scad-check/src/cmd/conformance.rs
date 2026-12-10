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
    #[arg(long = "u", required = true, value_name = "NAME=VALUE")]
    components: Vec<String>,
    #[arg(long = "p-accept", default_value = "0.95", allow_hyphen_values = true)]
    p_accept: f64,
    #[arg(long = "p-reject", default_value = "0.95", allow_hyphen_values = true)]
    p_reject: f64,
    #[arg(long)]
    json: bool,
}
impl Conformance {
    pub(crate) fn run(self) -> CliOutput {
        let components = self
            .components
            .iter()
            .map(|s| {
                let (n, v) = s.split_once('=')?;
                Some((n.to_owned(), v.parse::<f64>().ok()?))
            })
            .collect::<Option<Vec<_>>>();
        let Some(components) = components else {
            return CliOutput::from_outcome(
                scad_core::Outcome::new(Verdict::Usage("--u must be NAME=VALUE".into()), vec![]),
                EXIT,
            );
        };
        match assess(
            self.value,
            self.lower,
            self.upper,
            &components,
            self.p_accept,
            self.p_reject,
        ) {
            Ok(r) => {
                let mut output = CliOutput::from_outcome(outcome(&r), EXIT);
                if self.json {
                    output.stdout = serde_json::json!({"verdict":format!("{:?}",r.decision).to_uppercase(),"p_c":r.p_c,"p_nc":r.p_nc,"p_acc":r.p_accept,"p_rej":r.p_reject,"u_c":r.combined,"acceptance_limits":r.acceptance,"rejection_limits":r.rejection,"components":r.components,"distribution":"normal"}).to_string();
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
}
