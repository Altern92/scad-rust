//! `list`: the implemented commands and their exit contracts, one table row per command.

use super::plan::CHECK_PLAN_EXIT;
use super::project::{
    CHECK_ASSUMPTIONS_EXIT, CHECK_PARAM_CONTEXT_EXIT, CHECK_SCAD_LINT_EXIT,
    CHECK_SERVICE_ENVELOPE_EXIT,
};
use super::{assembly::CHECK_JOINT_GRAPH_EXIT, validation_log::VALIDATION_LOG_EXIT};
use crate::output::CliOutput;
use scad_checks::{
    acceptance, assembly_sequence, attachment, behavior, bore_candidates, bore_reachability,
    check_connectivity, check_features, check_fits, check_limits, check_proportions,
    check_relations, check_rules, check_sensitivity, check_silhouette, check_stackup,
    check_topology, collisions, dependencies, dimensions, drawing, dynamics, env_gate, fasteners,
    fea, genkit, incidents, intake, margin_provenance, metal_dfm, metal_strength, motion_sweep,
    printability, receipt_sign, requirements, step, stl_extent, strength, subfeature_overlap,
    validate,
};

#[derive(Debug, clap::Args)]
pub(crate) struct List {
    /// Include all exit-map fields.
    #[arg(long)]
    exit_map: bool,
}

impl List {
    pub(crate) fn run(self) -> CliOutput {
        let Self { exit_map } = self;
        let mut stdout =
            String::from("list\nversion\ndoctor\nmaterials\nselftest\nvalidate-schema\nmodel\n");
        let commands = [
            ("model", super::model::EXIT_MAP),
            ("validate", validate::EXIT_MAP),
            (
                "variants",
                scad_core::ExitMap {
                    pass: 0,
                    fail: 3,
                    degraded: None,
                    usage: 4,
                    extra: &[],
                },
            ),
            (
                "materials",
                scad_core::ExitMap {
                    pass: 0,
                    fail: 3,
                    degraded: None,
                    usage: 4,
                    extra: &[],
                },
            ),
            (
                "repair",
                scad_core::ExitMap {
                    pass: 0,
                    fail: 3,
                    degraded: None,
                    usage: 4,
                    extra: &[],
                },
            ),
            ("audit", scad_checks::audit::EXIT_MAP),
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
            (
                "discover-features",
                scad_checks::feature_discovery::EXIT_MAP,
            ),
            ("voxel-audit", scad_checks::voxel_audit::EXIT_MAP),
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
            (
                "check-service-access",
                scad_checks::service_access::EXIT_MAP,
            ),
            ("check-topology", check_topology::EXIT_MAP),
            ("check-connectivity", check_connectivity::EXIT_MAP),
            ("check-proportions", check_proportions::EXIT_MAP),
            ("check-sensitivity", check_sensitivity::EXIT_MAP),
            ("check-features", check_features::EXIT_MAP),
            ("check-silhouette", check_silhouette::EXIT_MAP),
            ("check-attachment", attachment::EXIT_MAP),
            ("check-subfeature-overlap", subfeature_overlap::EXIT_MAP),
            ("check-strength", strength::EXIT_MAP),
            ("check-wear", scad_checks::wear::EXIT_MAP),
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
            ("pmi", scad_checks::pmi::EXIT_MAP),
            ("import-step", step::EXIT_MAP),
            ("export-step", step::EXIT_MAP),
            ("check-printability", printability::EXIT_MAP),
            ("orient-print", printability::orient::EXIT_MAP),
            ("check-gcode", scad_checks::gcode::EXIT_MAP),
            ("receipt-sign", receipt_sign::EXIT_MAP),
            ("env-gate", env_gate::EXIT_MAP),
            ("incidents", incidents::EXIT_MAP),
            ("stl-extent", stl_extent::EXIT_MAP),
            (
                "scan-info",
                scad_core::ExitMap {
                    pass: 0,
                    fail: 0,
                    degraded: None,
                    usage: 4,
                    extra: &[],
                },
            ),
            (
                "scan-register",
                scad_core::ExitMap {
                    pass: 0,
                    fail: 4,
                    degraded: None,
                    usage: 4,
                    extra: &[("inconclusive", 5)],
                },
            ),
            (
                "scan-deviation",
                scad_core::ExitMap {
                    pass: 0,
                    fail: 3,
                    degraded: None,
                    usage: 4,
                    extra: &[("inconclusive", 5)],
                },
            ),
            ("diff", scad_checks::diff::EXIT_MAP),
            ("compare", scad_checks::compare::EXIT_MAP),
            (
                "conformance",
                scad_core::ExitMap {
                    pass: 0,
                    fail: 1,
                    degraded: None,
                    usage: 4,
                    extra: &[("uncertainty zone", 2)],
                },
            ),
            ("coverage", requirements::EXIT_MAP),
            ("test", requirements::EXIT_MAP),
            ("approval", requirements::EXIT_MAP),
            ("release-gate", requirements::EXIT_MAP),
            ("validation-log", VALIDATION_LOG_EXIT),
            (
                "view",
                scad_core::ExitMap {
                    pass: 0,
                    fail: 3,
                    degraded: Some(2),
                    usage: 4,
                    extra: &[],
                },
            ),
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
                let inconclusive = map
                    .extra
                    .iter()
                    .find_map(|(verdict, code)| {
                        matches!(
                            *verdict,
                            "inconclusive" | "record-inconclusive" | "coaxial-data-missing"
                        )
                        .then(|| format!(" inconclusive={code}"))
                    })
                    .unwrap_or_default();
                let _ = writeln!(
                    stdout,
                    "{name} pass={} fail={} degraded={:?} usage={}{}",
                    map.pass, map.fail, map.degraded, map.usage, inconclusive,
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
}
