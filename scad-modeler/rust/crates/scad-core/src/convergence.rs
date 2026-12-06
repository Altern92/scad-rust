//! Richardson extrapolation and grid convergence index for a three-grid FEA series.
//!
//! Grid pairs are ordered fine-to-coarse: `(h1, phi1), (h2, phi2), (h3, phi3)`.
//! Error and GCI values are percentages. These are arithmetic estimates, not error bounds.

#[derive(Clone, Debug, PartialEq)]
pub struct Convergence {
    pub apparent_order: Option<f64>,
    pub extrapolated: Option<f64>,
    pub e_a_percent: Option<f64>,
    pub e_ext_percent: Option<f64>,
    pub gci_fine_percent: Option<f64>,
    pub gci_coarse_percent: Option<f64>,
    pub asymptotic_ratio: Option<f64>,
    pub status: Status,
    /// Safety factor used by this three-grid method.
    pub safety_factor: Option<f64>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Status {
    Monotone,
    Oscillatory,
    Divergent,
    NotEnoughRefinement(String),
}

/// Estimate convergence from two or three grids ordered from finest to coarsest.
///
/// Invalid and non-finite inputs return an error. Two grids and refinement ratios at or below
/// 1.3 return `NotEnoughRefinement`; they never produce a GCI or an apparent order.
#[allow(clippy::float_cmp)] // Exact equality is the specified identical-result guard.
pub fn analyze(grids: &[(f64, f64)]) -> Result<Convergence, String> {
    if !(2..=3).contains(&grids.len()) {
        return Ok(not_enough("requires two or three grids"));
    }
    for (index, (h, phi)) in grids.iter().enumerate() {
        if !h.is_finite() || *h <= 0.0 {
            return Err(format!("grid {} h must be finite and positive", index + 1));
        }
        if !phi.is_finite() {
            return Err(format!("grid {} phi must be finite", index + 1));
        }
    }
    if grids.len() == 2 {
        return Ok(not_enough("two grids only; three are required"));
    }

    let (h1, phi1) = grids[0];
    let (h2, phi2) = grids[1];
    let (h3, phi3) = grids[2];
    let e21 = phi2 - phi1;
    let e32 = phi3 - phi2;
    let r21 = h2 / h1;
    let r32 = h3 / h2;
    if !r21.is_finite() || !r32.is_finite() || r21 <= 1.3 || r32 <= 1.3 {
        return Ok(not_enough(format!(
            "mesh levels do not refine enough (r21={r21:.3}, r32={r32:.3}, needs > 1.3)"
        )));
    }
    // The FEA caller checks safety failures before invoking convergence analysis.
    if e21 * e32 < 0.0 {
        return Ok(Convergence {
            status: Status::Oscillatory,
            ..empty()
        });
    }
    if e21 == 0.0 || e32 == 0.0 {
        return Ok(not_enough(
            "identical adjacent phi values do not define a convergence order",
        ));
    }

    let ratio = e32 / e21;
    if ratio.abs() < 1.0 {
        return Ok(Convergence {
            status: Status::Divergent,
            ..empty()
        });
    }
    if phi1 == phi3 {
        return Ok(not_enough(
            "identical phi values do not define a convergence order",
        ));
    }
    let p = if (r21 - r32).abs() <= 1e-12 * r21.max(r32) {
        ratio.abs().ln().abs() / r21.ln()
    } else {
        fixed_point_order(r21, r32, ratio)?
    };
    if !p.is_finite() || p <= 0.0 {
        return Ok(Convergence {
            status: Status::Divergent,
            ..empty()
        });
    }
    let rp = r21.powf(p);
    let phi_ext = (rp * phi1 - phi2) / (rp - 1.0);
    if !phi_ext.is_finite() || phi1 == 0.0 || phi2 == 0.0 {
        return Ok(Convergence {
            status: Status::Divergent,
            ..empty()
        });
    }
    let e_a = ((phi1 - phi2) / phi1).abs() * 100.0;
    let e_ext = ((phi_ext - phi1) / phi_ext).abs() * 100.0;
    let gci21 = 1.25 * ((phi1 - phi2) / phi1).abs() / (rp - 1.0) * 100.0;
    let gci32 = 1.25 * ((phi2 - phi3) / phi2).abs() / (r32.powf(p) - 1.0) * 100.0;
    let asymptotic_ratio = gci32 / (r21.powf(p) * gci21);
    let status = if ratio.abs() < 1.0 {
        Status::Divergent
    } else {
        Status::Monotone
    };
    Ok(Convergence {
        apparent_order: Some(p),
        extrapolated: Some(phi_ext),
        e_a_percent: Some(e_a),
        e_ext_percent: Some(e_ext),
        gci_fine_percent: Some(gci21),
        gci_coarse_percent: Some(gci32),
        asymptotic_ratio: Some(asymptotic_ratio),
        status,
        safety_factor: Some(1.25),
    })
}

fn fixed_point_order(r21: f64, r32: f64, signed_ratio: f64) -> Result<f64, String> {
    let sign = signed_ratio.signum();
    let mut p = signed_ratio.abs().ln().abs() / ((r21 * r32).sqrt()).ln();
    if !p.is_finite() || p <= 0.0 {
        p = 1.0;
    }
    for _ in 0..1000 {
        let a = r21.powf(p) - sign;
        let b = r32.powf(p) - sign;
        if a <= 0.0 || b <= 0.0 || !a.is_finite() || !b.is_finite() {
            return Err("non-uniform refinement iteration left its valid domain".into());
        }
        let q = (a / b).ln();
        let next = (signed_ratio.abs().ln() + q).abs() / r21.ln();
        if !next.is_finite() || next <= 0.0 {
            return Err("non-uniform refinement iteration did not produce a positive order".into());
        }
        if (next - p).abs() <= 1e-12 * next.max(1.0) {
            return Ok(next);
        }
        p = next;
    }
    Err("non-uniform refinement iteration did not converge".into())
}

fn empty() -> Convergence {
    Convergence {
        apparent_order: None,
        extrapolated: None,
        e_a_percent: None,
        e_ext_percent: None,
        gci_fine_percent: None,
        gci_coarse_percent: None,
        asymptotic_ratio: None,
        status: Status::Divergent,
        safety_factor: None,
    }
}

fn not_enough(reason: impl Into<String>) -> Convergence {
    Convergence {
        status: Status::NotEnoughRefinement(reason.into()),
        ..empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn celik_worked_example_matches_input_literals() {
        let result = analyze(&[(1.0, 0.97050), (2.0, 0.96854), (4.0, 0.96178)]).unwrap();
        assert_eq!(result.status, Status::Monotone);
        assert!((result.apparent_order.unwrap() - 1.78617).abs() < 1e-4);
        assert!((result.extrapolated.unwrap() - 0.971300).abs() < 1e-4);
        assert!((result.gci_fine_percent.unwrap() - 0.1031).abs() < 1e-4);
        assert_eq!(result.safety_factor, Some(1.25));
    }

    #[test]
    fn nonuniform_ratios_use_celik_fixed_point_equation() {
        // h2/h1=2, h3/h2=3; e32/e21=3. Check one hand-evaluated fixed-point step.
        let result = analyze(&[(1.0, 10.0), (2.0, 11.0), (6.0, 14.0)]).unwrap();
        let p = result.apparent_order.unwrap();
        let q = ((2.0_f64.powf(p) - 1.0) / (3.0_f64.powf(p) - 1.0)).ln();
        let hand_step = (3.0_f64.ln() + q).abs() / 2.0_f64.ln();
        assert!((p - hand_step).abs() < 1e-12);
        assert!((p - 0.6959514797036856).abs() < 1e-10);
    }

    #[test]
    fn oscillation_precedes_missing_estimates_and_reports_no_gci() {
        let result = analyze(&[(1.0, 10.0), (2.0, 12.0), (4.0, 11.0)]).unwrap();
        assert_eq!(result.status, Status::Oscillatory);
        assert_eq!(result.gci_fine_percent, None);
        assert_eq!(result.gci_coarse_percent, None);
    }

    #[test]
    fn insufficient_refinement_reasons_never_supply_gci() {
        for (grids, reason) in [
            (&[(1.0, 1.0), (2.0, 0.9)][..], "two grids only"),
            (
                &[(1.0, 1.0), (1.3, 0.9), (2.0, 0.8)][..],
                "do not refine enough",
            ),
            (&[(1.0, 1.0), (2.0, 1.0), (4.0, 0.8)][..], "identical"),
        ] {
            let result = analyze(grids).unwrap();
            let Status::NotEnoughRefinement(message) = result.status else {
                panic!("expected insufficient refinement")
            };
            assert!(message.contains(reason));
            assert_eq!(result.gci_fine_percent, None);
        }
    }

    #[test]
    fn nonuniform_input_with_same_sign_growing_errors_is_divergent() {
        let result = analyze(&[(1.0, 5.0), (2.0, 2.0), (6.0, 1.0)]).unwrap();
        assert_eq!(result.status, Status::Divergent);
    }

    #[test]
    fn divergence_precedes_insufficient_refinement_ratio() {
        let result = analyze(&[(1.0, 5.0), (1.2, 2.0), (1.4, 1.0)]).unwrap();
        let Status::NotEnoughRefinement(reason) = result.status else {
            panic!("expected insufficient refinement");
        };
        assert!(reason.contains("r21=1.200"));
    }

    #[test]
    fn invalid_mesh_sizes_are_rejected() {
        assert!(analyze(&[(0.0, 1.0), (2.0, 0.9), (4.0, 0.8)]).is_err());
    }
}
