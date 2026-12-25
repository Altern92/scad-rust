//! Normal-distribution conformance decisions from combined standard uncertainty.
use scad_core::record::{EvidenceClass, Judged, Measured, Record, Sense, UncertaintyKind};
use scad_core::{Checked, Outcome, Verdict};
use serde_json::{Value, json};

pub const RULE_ID: &str = "JCGM106-pc95 / ISO14253-1:2017 default (clauses not verified)";

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Decision {
    Pass,
    Fail,
    Inconclusive,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ResultValue {
    pub value: f64,
    pub lower: Option<f64>,
    pub upper: Option<f64>,
    pub components: Vec<(String, f64)>,
    pub combined: f64,
    pub p_accept: f64,
    pub p_reject: f64,
    pub p_c: f64,
    pub p_nc: f64,
    pub expanded_inputs: Vec<(String, f64, f64)>,
    pub p_nc_lower: Option<f64>,
    pub p_nc_upper: Option<f64>,
    pub acceptance: Option<(f64, f64)>,
    pub rejection: Option<(f64, f64)>,
    pub decision: Decision,
}

pub fn assess(
    value: f64,
    lower: Option<f64>,
    upper: Option<f64>,
    components: &[(String, f64)],
    p_accept: f64,
    p_reject: f64,
) -> Result<ResultValue, String> {
    if !value.is_finite()
        || lower.is_some_and(|x| !x.is_finite())
        || upper.is_some_and(|x| !x.is_finite())
        || components
            .iter()
            .any(|(n, x)| n.trim().is_empty() || !x.is_finite())
        || !p_accept.is_finite()
        || !p_reject.is_finite()
    {
        return Err("all inputs must be finite and component names nonempty".into());
    }
    if lower.is_none() && upper.is_none() {
        return Err("at least one specification limit is required".into());
    }
    if lower.zip(upper).is_some_and(|(l, u)| l >= u) {
        return Err("lower limit must be less than upper limit".into());
    }
    if components.is_empty()
        || components.iter().any(|(_, x)| *x < 0.)
        || components.iter().all(|(_, x)| *x == 0.)
    {
        return Err(
            "uncertainty components must be nonnegative and have positive combined uncertainty"
                .into(),
        );
    }
    if p_accept <= 0.5 || p_accept >= 1. || p_reject <= 0.5 || p_reject >= 1. {
        return Err("probability limits must be in (0.5, 1)".into());
    }
    let combined = components.iter().map(|(_, x)| x * x).sum::<f64>().sqrt();
    if !combined.is_finite() || combined <= 0. {
        return Err("combined uncertainty must be positive and finite".into());
    }
    let tail = |z: f64| 0.5 * libm::erfc(z / 2f64.sqrt());
    let pc = |y: f64| match (lower, upper) {
        (Some(l), Some(u)) if y >= l && y <= u => {
            1. - tail((y - l) / combined) - tail((u - y) / combined)
        }
        (Some(l), Some(u)) => cdf((u - y) / combined) - cdf((l - y) / combined),
        (Some(l), None) => 1. - tail((y - l) / combined),
        (None, Some(u)) => 1. - tail((u - y) / combined),
        _ => 0.,
    };
    let p_c = pc(value);
    let p_nc = 1. - p_c;
    let sides = match (lower, upper) {
        (Some(l), Some(u)) => (
            Some(tail((value - l) / combined)),
            Some(tail((u - value) / combined)),
        ),
        (Some(l), None) => (Some(tail((value - l) / combined)), None),
        (None, Some(u)) => (None, Some(tail((u - value) / combined))),
        _ => (None, None),
    };
    let acceptance = limits(lower, upper, combined, p_accept, true);
    let rejection = match (lower, upper) {
        (Some(l), Some(u)) => limits(Some(l), Some(u), combined, 1. - p_reject, false),
        _ => limits(lower, upper, combined, p_reject, false),
    };
    let decision = if p_c >= p_accept && acceptance.is_some() {
        Decision::Pass
    } else if sides.0.is_some_and(|p| p >= p_reject) || sides.1.is_some_and(|p| p >= p_reject) {
        Decision::Fail
    } else {
        Decision::Inconclusive
    };
    Ok(ResultValue {
        value,
        lower,
        upper,
        components: components.to_vec(),
        combined,
        p_accept,
        p_reject,
        p_c,
        p_nc,
        expanded_inputs: Vec::new(),
        p_nc_lower: sides.0,
        p_nc_upper: sides.1,
        acceptance,
        rejection,
        decision,
    })
}

fn limits(
    lower: Option<f64>,
    upper: Option<f64>,
    u: f64,
    p: f64,
    accept: bool,
) -> Option<(f64, f64)> {
    match (lower, upper) {
        (Some(l), None) => {
            let w = inv_cdf(p) * u;
            Some(if accept {
                (l + w, f64::INFINITY)
            } else {
                (f64::NEG_INFINITY, l - w)
            })
        }
        (None, Some(h)) => {
            let w = inv_cdf(p) * u;
            Some(if accept {
                (f64::NEG_INFINITY, h - w)
            } else {
                (h + w, f64::INFINITY)
            })
        }
        (Some(l), Some(h)) => {
            let f = |y: f64| cdf((h - y) / u) - cdf((l - y) / u);
            let peak = f((l + h) / 2.);
            if peak < p {
                return None;
            }
            let mut a = l - 20. * u;
            let mut b = (l + h) / 2.;
            for _ in 0..100 {
                let m = (a + b) / 2.;
                if f(m) < p { a = m } else { b = m }
            }
            let left = (a + b) / 2.;
            a = (l + h) / 2.;
            b = h + 20. * u;
            for _ in 0..100 {
                let m = (a + b) / 2.;
                if f(m) >= p { a = m } else { b = m }
            }
            let right = (a + b) / 2.;
            Some((left, right))
        }
        _ => None,
    }
}

// Abramowitz-Stegun 7.1.26 approximation; sub-1e-7 absolute error.
pub fn cdf(x: f64) -> f64 {
    if x >= 0. {
        1. - 0.5 * libm::erfc(x / 2f64.sqrt())
    } else {
        0.5 * libm::erfc(-x / 2f64.sqrt())
    }
}
pub fn inv_cdf(p: f64) -> f64 {
    let (mut lo, mut hi) = (-10.0, 10.0);
    for _ in 0..100 {
        let mid = (lo + hi) / 2.0;
        if cdf(mid) < p {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    (lo + hi) / 2.0
}

pub fn record(r: &ResultValue, measured: bool) -> Result<Value, String> {
    let j = match r.decision {
        Decision::Pass => Judged::Pass,
        Decision::Fail => Judged::Fail,
        Decision::Inconclusive => Judged::Inconclusive,
    };
    let mut rec = Record::new(
        "metrology conformance",
        "conformance",
        env!("CARGO_PKG_VERSION"),
        j,
        if measured {
            EvidenceClass::Measured
        } else {
            EvidenceClass::Estimated
        },
    );
    rec.formulas = vec!["JCGM 106:2012 (11)"];
    if let Some((_, _, k)) = r.expanded_inputs.first() {
        rec.uncertainty_kind = Some(UncertaintyKind::CoverageInterval);
        rec.coverage_factor = Some(*k);
    }
    rec.assumptions = vec![
        format!("rule_id={RULE_ID}"),
        "distribution=normal".into(),
        format!("p_acc={}", r.p_accept),
        format!("p_rej={}", r.p_reject),
        "ISO 14253-1:2017 clause text was not verified; both probability limits are explicit parameters, default 0.95".into(),
    ];
    rec.assumptions.extend(
        r.components
            .iter()
            .map(|(name, standard)| format!("standard uncertainty {name}={standard}")),
    );
    rec.measured = Some(Measured {
        value: r.p_c,
        unit: "probability".into(),
        uncertainty: None,
        limit: r.p_accept,
        sense: Sense::AtLeast,
    });
    rec.resolve = json!({"value":r.value,"lower":r.lower,"upper":r.upper,"u_components":r.components,"expanded_uncertainty_inputs":r.expanded_inputs,"u_c":r.combined,"p_c":r.p_c,"p_nc":r.p_nc,"p_nc_lower":r.p_nc_lower,"p_nc_upper":r.p_nc_upper,"p_acc":r.p_accept,"p_rej":r.p_reject,"acceptance_limits":r.acceptance,"rejection_limits":r.rejection,"distribution":"normal","rule_id":RULE_ID,"iso_clause_text_verified":false});
    let mut records = Vec::new();
    scad_core::record::push(&rec, &mut records).map_err(|e| format!("{e:?}"))?;
    records
        .into_iter()
        .next()
        .ok_or_else(|| "record push returned no record".into())
}

pub fn outcome(r: &ResultValue) -> Outcome {
    let v = match r.decision {
        Decision::Pass => Verdict::Passed(
            Checked::new(1).unwrap_or_else(|| unreachable!("checked count is positive")),
        ),
        Decision::Fail => Verdict::Fail,
        Decision::Inconclusive => Verdict::Inconclusive("uncertainty zone".into()),
    };
    let lines = vec![format!(
        "{:?}: p_c={:0.6} p_nc={:0.6} acceptance={:?} rejection={:?}",
        r.decision, r.p_c, r.p_nc, r.acceptance, r.rejection
    )];
    let rec = record(r, false).ok();
    Outcome {
        verdict: v,
        lines,
        stderr_lines: vec![],
        json: rec.map(|x| json!({"records":[x]})),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn conformance_outcome_counts_each_assessed_result() {
        for value in [0.0, 0.01] {
            let result = assess(
                value,
                Some(-0.1),
                Some(0.1),
                &[("measurement".into(), 0.01)],
                0.95,
                0.95,
            )
            .unwrap();
            assert_eq!(
                outcome(&result).verdict,
                Verdict::Passed(
                    Checked::new(1).unwrap_or_else(|| unreachable!("checked count is positive"))
                )
            );
        }
    }
    fn parts() -> Vec<(String, f64)> {
        vec![
            ("scanner".into(), 0.012),
            ("registration".into(), 0.012),
            ("fit".into(), 0.008),
        ]
    }
    #[test]
    fn combined_uncertainty_and_decisions() {
        let u = vec![("x".into(), 0.02)];
        let p = assess(0., Some(-0.1), Some(0.1), &u, 0.95, 0.95).unwrap();
        assert_eq!(p.decision, Decision::Pass);
        let i = assess(0.09, Some(-0.1), Some(0.1), &u, 0.95, 0.95).unwrap();
        assert_eq!(i.decision, Decision::Inconclusive);
        let f = assess(0.15, Some(-0.1), Some(0.1), &u, 0.95, 0.95).unwrap();
        assert_eq!(f.decision, Decision::Fail);
        assert!(p.acceptance.is_some());
    }
    #[test]
    fn normal_quantiles_match_table() {
        for (p, z) in [
            (0.8, 0.84),
            (0.9, 1.28),
            (0.95, 1.64),
            (0.99, 2.33),
            (0.999, 3.09),
        ] {
            assert!((inv_cdf(p) - z).abs() < 0.011);
        }
    }
    #[test]
    fn too_wide_tolerance_never_passes() {
        let r = assess(
            0.,
            Some(-0.01),
            Some(0.01),
            &[("u".into(), 0.1)],
            0.95,
            0.95,
        )
        .unwrap();
        assert!(r.acceptance.is_none());
        assert_ne!(r.decision, Decision::Pass);
    }
    #[test]
    fn invalid_and_mirrored() {
        assert!(assess(0., Some(1.), Some(0.), &parts(), 0.95, 0.95).is_err());
        let a = assess(
            0.12,
            Some(-0.1),
            Some(0.1),
            &[("u".into(), 0.02)],
            0.95,
            0.95,
        )
        .unwrap();
        let b = assess(
            -0.12,
            Some(-0.1),
            Some(0.1),
            &[("u".into(), 0.02)],
            0.95,
            0.95,
        )
        .unwrap();
        assert!((a.p_c - b.p_c).abs() < 1e-10);
    }

    #[test]
    fn acceptance_boundary_and_one_sided_limits() {
        let u = [("u".to_owned(), 0.02)];
        let lower = assess(0.0, Some(0.0), None, &u, 0.95, 0.95).unwrap();
        let edge = lower.acceptance.unwrap().0;
        let boundary = assess(edge, Some(0.0), None, &u, 0.95, 0.95).unwrap();
        assert_eq!(boundary.decision, Decision::Pass);
        assert!((boundary.p_c - 0.95).abs() < 1e-7);
        let upper = assess(0.0, None, Some(0.0), &u, 0.95, 0.95).unwrap();
        assert!((lower.acceptance.unwrap().0 + upper.acceptance.unwrap().1).abs() < 1e-12);
        assert_eq!(lower.rejection.unwrap().1, 0.0 - inv_cdf(0.95) * 0.02);
        let lower_fail = assess(-0.04, Some(0.0), None, &u, 0.95, 0.95).unwrap();
        let upper_fail = assess(0.04, None, Some(0.0), &u, 0.95, 0.95).unwrap();
        assert_eq!(lower_fail.decision, Decision::Fail);
        assert_eq!(upper_fail.decision, Decision::Fail);
        assert!((lower_fail.p_nc - upper_fail.p_nc).abs() < 1e-12);
        let result = assess(0.0, Some(-0.1), Some(0.1), &u, 0.95, 0.95).unwrap();
        let value = record(&result, false).unwrap();
        assert_eq!(value["evidence_class"], "ESTIMATED");
        assert_eq!(value["measured"]["value"], result.p_c);
        assert_eq!(value["measured"]["limit"], result.p_accept);
        assert_eq!(value["resolve"]["iso_clause_text_verified"], false);
        assert_eq!(value["resolve"]["u_components"][0][0], "u");
    }

    #[test]
    fn record_lists_guard_band_and_every_named_u_component() {
        // AC-R16.4: scanner, registration and fit all reach the record with the guard band.
        let r = assess(0.0, Some(-0.1), Some(0.1), &parts(), 0.95, 0.95).unwrap();
        let value = record(&r, true).unwrap();
        let listed = &value["resolve"]["u_components"];
        for (i, (name, u)) in parts().iter().enumerate() {
            assert_eq!(listed[i][0], name.as_str());
            assert_eq!(listed[i][1], *u);
            let line = format!("standard uncertainty {name}={u}");
            assert!(value["assumptions"].to_string().contains(&line), "{line}");
        }
        assert_eq!(listed.as_array().unwrap().len(), 3);
        let u_c = (0.012f64.powi(2) * 2. + 0.008f64.powi(2)).sqrt();
        assert!((scad_core::num::produced(&value["resolve"]["u_c"]).unwrap() - u_c).abs() < 1e-15);
        let (acc, rej) = (
            &value["resolve"]["acceptance_limits"],
            &value["resolve"]["rejection_limits"],
        );
        let band = inv_cdf(0.95) * u_c;
        assert!(
            scad_core::num::produced(&acc[0]).unwrap() > -0.1
                && scad_core::num::produced(&acc[1]).unwrap() < 0.1
        );
        assert!(
            scad_core::num::produced(&rej[0]).unwrap() < -0.1
                && scad_core::num::produced(&rej[1]).unwrap() > 0.1
        );
        assert!((scad_core::num::produced(&rej[1]).unwrap() - (0.1 + band)).abs() < 1e-4);
        assert_eq!(value["resolve"]["lower"], -0.1);
        assert_eq!(value["resolve"]["upper"], 0.1);
        let mut unnamed = parts();
        unnamed[1].0 = " ".into();
        assert!(assess(0.0, Some(-0.1), Some(0.1), &unnamed, 0.95, 0.95).is_err());
    }

    #[test]
    fn expanded_uncertainty_provenance_is_preserved_in_record() {
        let mut result = assess(
            0.0,
            Some(-1.0),
            Some(1.0),
            &[("scanner".into(), 0.02)],
            0.95,
            0.95,
        )
        .unwrap();
        result.expanded_inputs.push(("scanner".into(), 0.04, 2.0));
        let value = record(&result, false).unwrap();
        assert_eq!(value["resolve"]["expanded_uncertainty_inputs"][0][1], 0.04);
        assert_eq!(value["resolve"]["expanded_uncertainty_inputs"][0][2], 2.0);
        assert_eq!(value["uncertainty_kind"], "coverage_interval");
        assert_eq!(value["coverage_factor"], 2.0);
        assert_eq!(value["resolve"]["iso_clause_text_verified"], false);
    }

    #[test]
    fn jcgm_106_worked_examples() {
        let u = [("u".to_owned(), 0.05)];
        let zener = assess(-5.47, None, Some(-5.40), &u, 0.95, 0.95).unwrap();
        assert!((zener.p_c - 0.9192).abs() < 0.002);
        let bursting = assess(509.7, Some(490.0), None, &[("u".into(), 8.6)], 0.95, 0.95).unwrap();
        assert!((bursting.p_c - 0.9893).abs() < 0.002);
        let oil = assess(
            13.6,
            Some(12.5),
            Some(16.3),
            &[("u".into(), 1.8)],
            0.95,
            0.95,
        )
        .unwrap();
        assert!((oil.p_c - 0.66).abs() < 0.01);
    }

    #[test]
    fn golden_probabilities_and_individual_tail_failures() {
        let cases = [
            (10.041, 0.005, 9.950, 10.050, 0.964069680887, Decision::Pass),
            (
                10.0165,
                0.010,
                10.000,
                10.040,
                0.941141826432,
                Decision::Inconclusive,
            ),
            (
                10.000,
                1.000,
                9.990,
                10.010,
                0.00797871262926,
                Decision::Inconclusive,
            ),
            (
                10.059,
                0.005,
                9.950,
                10.050,
                0.0359303191129,
                Decision::Fail,
            ),
            (
                10.100,
                0.005,
                9.950,
                10.050,
                7.61985302418e-24,
                Decision::Fail,
            ),
        ];
        for (x, u, l, h, expected, verdict) in cases {
            let r = assess(x, Some(l), Some(h), &[("u".into(), u)], 0.95, 0.95).unwrap();
            assert!(
                (r.p_c - expected).abs() <= 1e-12,
                "x={x}: {} != {expected}",
                r.p_c
            );
            assert_eq!(r.decision, verdict, "x={x}");
            let sum = r.p_c + r.p_nc_lower.unwrap() + r.p_nc_upper.unwrap();
            assert!((sum - 1.).abs() < 1e-12, "probability invariant {sum}");
        }
    }

    #[test]
    fn remaining_golden_vectors_including_one_sided_limits() {
        // Vectors 01-14 recomputed independently with Python math.erfc; 02, 04, 07, 10, 14 are above.
        let cases = [
            (
                10.000,
                0.005,
                Some(9.950),
                Some(10.050),
                1.0,
                Decision::Pass,
            ),
            (
                10.041775,
                0.005,
                Some(9.950),
                Some(10.050),
                0.950015094461,
                Decision::Pass,
            ),
            (
                10.020,
                0.010,
                Some(10.000),
                Some(10.040),
                0.954499736104,
                Decision::Pass,
            ),
            (
                10.0195,
                0.010,
                Some(10.000),
                Some(10.039),
                0.948823880957,
                Decision::Inconclusive,
            ),
            (
                10.050,
                0.005,
                Some(9.950),
                Some(10.050),
                0.5,
                Decision::Inconclusive,
            ),
            (
                10.055,
                0.005,
                Some(9.950),
                Some(10.050),
                0.158655253932,
                Decision::Inconclusive,
            ),
            (
                9.9375,
                0.005,
                Some(9.950),
                Some(10.050),
                0.00620966532578,
                Decision::Fail,
            ),
            (
                0.033,
                0.010,
                None,
                Some(0.050),
                0.955434537241,
                Decision::Pass,
            ),
            (
                96.0,
                2.0,
                Some(100.0),
                None,
                0.0227501319482,
                Decision::Fail,
            ),
        ];
        for (x, u, l, h, expected, verdict) in cases {
            let r = assess(x, l, h, &[("u".into(), u)], 0.95, 0.95).unwrap();
            assert!(
                (r.p_c - expected).abs() <= 1e-11,
                "x={x}: {} != {expected}",
                r.p_c
            );
            assert_eq!(r.decision, verdict, "x={x}");
        }
    }

    #[test]
    fn exact_two_sided_guard_band_and_rejection_tails() {
        let r = assess(0., Some(-0.1), Some(0.1), &[("u".into(), 0.02)], 0.95, 0.95).unwrap();
        let (a, b) = r.acceptance.unwrap();
        assert!((a - (-0.1 + 1.6448536 * 0.02)).abs() < 1e-3);
        assert!((b - (0.1 - 1.6448536 * 0.02)).abs() < 1e-3);
        let f = assess(
            10.059,
            Some(9.95),
            Some(10.05),
            &[("u".into(), 0.005)],
            0.95,
            0.95,
        )
        .unwrap();
        assert!(f.p_nc_upper.unwrap() >= 0.95);
        let lower_fail = assess(
            9.941,
            Some(9.95),
            Some(10.05),
            &[("u".into(), 0.005)],
            0.95,
            0.95,
        )
        .unwrap();
        assert_eq!(lower_fail.decision, Decision::Fail);
        assert!(lower_fail.p_nc_lower.unwrap() >= 0.95);
        assert!(lower_fail.p_nc_upper.unwrap() < 0.95);
    }

    #[test]
    fn h4_each_invalid_input_alone_is_rejected() {
        let ok = |c: &[(String, f64)]| assess(0., Some(-0.1), Some(0.1), c, 0.95, 0.95);
        let u = |x: f64| vec![("u".to_owned(), x)];
        let n = f64::NAN;
        let inf = f64::INFINITY;
        for (case, r) in [
            (
                "value NaN",
                assess(n, Some(-0.1), Some(0.1), &u(0.02), 0.95, 0.95),
            ),
            (
                "value inf",
                assess(inf, Some(-0.1), Some(0.1), &u(0.02), 0.95, 0.95),
            ),
            // An infinite lower limit would otherwise PASS value 0 against upper 0.1.
            (
                "lower -inf",
                assess(0., Some(-inf), Some(0.1), &u(0.02), 0.95, 0.95),
            ),
            (
                "lower NaN",
                assess(0., Some(n), Some(0.1), &u(0.02), 0.95, 0.95),
            ),
            (
                "upper inf",
                assess(0., Some(-0.1), Some(inf), &u(0.02), 0.95, 0.95),
            ),
            ("component NaN", ok(&u(n))),
            ("blank component name", ok(&[(" ".to_owned(), 0.02)])),
            (
                "p_accept NaN",
                assess(0., Some(-0.1), Some(0.1), &u(0.02), n, 0.95),
            ),
            (
                "p_reject NaN",
                assess(0., Some(-0.1), Some(0.1), &u(0.02), 0.95, n),
            ),
            (
                "negative component",
                ok(&[("a".into(), -0.01), ("b".into(), 0.02)]),
            ),
            (
                "p_accept 0.4",
                assess(0., Some(-0.1), Some(0.1), &u(0.02), 0.4, 0.95),
            ),
            (
                "p_reject 1.0",
                assess(0., Some(-0.1), Some(0.1), &u(0.02), 0.95, 1.0),
            ),
            ("u_c overflows", ok(&u(1e200))),
            ("u_c underflows to 0", ok(&u(1e-200))),
        ] {
            assert!(r.is_err(), "{case}: {r:?}");
        }
        // A zero component next to a positive one is a valid budget.
        let zero = ok(&[("a".into(), 0.0), ("b".into(), 0.02)]).unwrap();
        assert_eq!(zero.combined, 0.02);
    }

    #[test]
    fn h4_reported_probabilities_keep_far_tail_precision_and_sum_to_one() {
        // Above the upper limit p_c is 7.6e-24, not 0 from 1 - (1 - tiny). (Below the lower
        // limit both formulas subtract numbers near 1, so only the upper side is checked.)
        let r = assess(
            10.1,
            Some(9.95),
            Some(10.05),
            &[("u".into(), 0.005)],
            0.95,
            0.95,
        )
        .unwrap();
        assert!(
            (r.p_c / 7.619_853_024_18e-24 - 1.).abs() < 1e-6,
            "p_c {}",
            r.p_c
        );
        let r = assess(
            10.0165,
            Some(10.),
            Some(10.04),
            &[("u".into(), 0.01)],
            0.95,
            0.95,
        )
        .unwrap();
        assert!((r.p_c + r.p_nc - 1.).abs() < 1e-15, "{r:?}");
        let rec = record(&r, true).unwrap();
        assert_eq!(
            scad_core::num::produced(&rec["resolve"]["p_nc"]),
            Some(r.p_nc)
        );
    }

    #[test]
    fn h4_guard_band_limits_follow_an_offset_and_a_scaled_tolerance() {
        let z = inv_cdf(0.95);
        // Off-centre (9.95, 10.05) and a 10^4-scaled (-1000, 1000) tolerance: the limits are
        // l ± z u and h ∓ z u (the far limit's own tail is below 1e-15 in both).
        for (l, h, u) in [(9.95, 10.05, 0.005), (-1000., 1000., 200.)] {
            let r = assess(
                (l + h) / 2.,
                Some(l),
                Some(h),
                &[("u".into(), u)],
                0.95,
                0.95,
            )
            .unwrap();
            let (a0, a1) = r.acceptance.unwrap();
            let (r0, r1) = r.rejection.unwrap();
            for (got, want) in [
                (a0, l + z * u),
                (a1, h - z * u),
                (r0, l - z * u),
                (r1, h + z * u),
            ] {
                assert!(
                    (got - want).abs() <= 1e-9 * h.abs(),
                    "l={l} h={h}: {got} != {want}"
                );
            }
        }
        // Upper limit only: rejection starts at h + z u.
        let r = assess(0., None, Some(0.05), &[("u".into(), 0.01)], 0.95, 0.95).unwrap();
        assert_eq!(r.rejection, Some((0.05 + z * 0.01, f64::INFINITY)));
    }
}
