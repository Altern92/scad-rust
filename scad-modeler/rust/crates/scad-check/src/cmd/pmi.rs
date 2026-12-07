use crate::output::CliOutput;
use std::path::PathBuf;
#[derive(Debug, clap::Args)]
pub(crate) struct Pmi {
    file: PathBuf,
    #[arg(long)]
    json: bool,
}
impl Pmi {
    pub(crate) fn run(self) -> CliOutput {
        let result = scad_checks::pmi::check(&self.file);
        match result {
            Err(e) => CliOutput::from_outcome(
                scad_core::Outcome::new(
                    scad_core::Verdict::Fail,
                    vec![format!("PMI parse error: {e}")],
                ),
                scad_checks::pmi::EXIT_MAP,
            ),
            Ok((r, o)) => {
                let mut x = CliOutput::from_outcome(o, scad_checks::pmi::EXIT_MAP);
                let text = if self.json {
                    let counts: std::collections::BTreeMap<_, usize> =
                        r.tolerances
                            .iter()
                            .fold(std::collections::BTreeMap::new(), |mut m, t| {
                                *m.entry(t.kind.clone()).or_default() += 1;
                                m
                            });
                    serde_json::json!({"counts":counts,"findings":r.findings,"warnings":r.warnings,"datum_features":r.datum_features,"dimensional_sizes":r.dimensional_sizes,"dimensional_locations":r.dimensional_locations}).to_string()
                } else {
                    let mut counts = std::collections::BTreeMap::new();
                    for t in &r.tolerances {
                        *counts.entry(t.kind.as_str()).or_insert(0usize) += 1;
                    }
                    let mut s = format!(
                        "PMI tolerances: {:?}; datum features: {}; dimensional sizes: {}; dimensional locations: {}",
                        counts, r.datum_features, r.dimensional_sizes, r.dimensional_locations
                    );
                    for f in &r.findings {
                        s.push_str(&format!("\nFAIL {f}"))
                    }
                    for w in &r.warnings {
                        s.push_str(&format!("\nWARN {w}"))
                    }
                    s
                };
                x.stdout = text + "\n";
                x
            }
        }
    }
}
