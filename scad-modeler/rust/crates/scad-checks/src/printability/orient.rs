//! orient-print: score deterministic build-axis candidates with the regular printability check.
use super::{Measures, PrintabilityOptions, cross, dot, norm, scale, sub};
use rayon::prelude::*;
use scad_core::record::{EvidenceClass, Judged, Sense};
use scad_core::{Outcome, Verdict};
use scad_mesh::{Mesh, Point};
use serde_json::json;
use std::collections::BTreeMap;
use std::path::Path;

pub const EXIT_MAP: scad_core::ExitMap = scad_core::ExitMap {
    pass: 0,
    fail: 3,
    degraded: Some(2),
    usage: 4,
    extra: &[],
};

#[derive(Clone, Debug)]
pub struct Candidate {
    pub axis: Point,
    pub outcome: Outcome,
    /// None when the run stopped before measuring (usage error or unreadable mesh).
    pub measures: Option<Measures>,
}

/// The six axis directions, then the normals of the largest flat areas (mesh faces grouped by
/// normal), each more than 1 degree from every earlier candidate, up to `limit`.
pub fn candidates(mesh: &Mesh, limit: usize) -> Vec<Point> {
    let mut result = vec![
        [1., 0., 0.],
        [-1., 0., 0.],
        [0., 1., 0.],
        [0., -1., 0.],
        [0., 0., 1.],
        [0., 0., -1.],
    ];
    // shortcut: normals are bucketed on a 0.01 grid (~0.6 deg), so a flat face split into
    // triangles sums into one group; a face straddling a bucket edge may split in two.
    let mut groups = BTreeMap::<[i64; 3], (f64, Point)>::new();
    for face in &mesh.faces {
        let [a, b, c] = face.map(|i| mesh.vertices[i as usize]);
        let n = cross(sub(b, a), sub(c, a));
        let twice = norm(n);
        if !twice.is_finite() || twice == 0.0 {
            continue;
        }
        #[allow(clippy::cast_possible_truncation, reason = "unit vector components")]
        let key = scale(n, 1.0 / twice).map(|v| (v * 100.0).round() as i64);
        let group = groups.entry(key).or_insert((0.0, [0.0; 3]));
        group.0 += twice / 2.0;
        group.1 = std::array::from_fn(|i| group.1[i] + n[i] / 2.0);
    }
    let mut groups = groups.into_values().collect::<Vec<_>>();
    groups.sort_by(|a, b| b.0.total_cmp(&a.0));
    for (_, n) in groups {
        if result.len() >= limit {
            break;
        }
        let length = norm(n);
        if length == 0.0 {
            continue;
        }
        let n = scale(n, 1.0 / length);
        if result
            .iter()
            .all(|v| dot(*v, n).clamp(-1., 1.).acos().to_degrees() > 1.)
        {
            result.push(n);
        }
    }
    result.truncate(limit.max(1));
    result
}

/// 0: fits the bed and PASS; 1: fits, no FAIL, not a verified pass; 2: FAIL or off the bed;
/// 3: not measured.
fn group(c: &Candidate) -> u8 {
    let Some(m) = c.measures else { return 3 };
    match c.outcome.verdict {
        Verdict::Fail => 2,
        _ if !m.bed_fit => 2,
        Verdict::Passed(_) => 0,
        Verdict::Done => 1,
        _ => 1,
    }
}

/// Measures rounded to 1e-6 so symmetric orientations tie exactly and keep candidate order.
fn rank_key(c: &Candidate) -> (u8, [i64; 5]) {
    #[allow(clippy::cast_possible_truncation, reason = "mm and mm^2 of real parts")]
    let r = |v: f64| (v * 1e6).round() as i64;
    let m = c.measures.unwrap_or_default();
    (
        group(c),
        [
            r(m.support_area_mm2),
            r(m.bridge_over_limit_mm),
            r(m.unsupported_layer_mm2),
            r(m.height_mm),
            -r(m.plate_contact_mm2),
        ],
    )
}

/// Overall verdict from the best-ranked candidate: PASS only when it is itself a PASS that fits.
fn verdict(best: &Candidate) -> Verdict {
    match (group(best), &best.outcome.verdict) {
        (0, Verdict::Passed(count)) => Verdict::Passed(*count),
        (2, _) => Verdict::Fail,
        (_, Verdict::Usage(message)) => Verdict::Usage(message.clone()),
        (1, v) => Verdict::Degraded(format!("best orientation is not a verified pass ({v:?})")),
        _ => Verdict::Degraded("no orientation could be analysed".into()),
    }
}

/// `--build-axis` text that check-printability parses back to exactly the same vector.
pub fn axis_arg(axis: Point) -> String {
    // Display is the shortest round-trip form; + 0.0 turns -0 into 0.
    axis.map(|v| (v + 0.0).to_string()).join(",")
}

fn verdict_word(v: &Verdict) -> &'static str {
    match v {
        Verdict::Passed(_) | Verdict::Done => "PASS",
        Verdict::Fail => "FAIL",
        Verdict::Degraded(_) => "DEGRADED",
        Verdict::Inconclusive(_) => "INCONCLUSIVE",
        Verdict::NotApplicable(_) => "NOT_APPLICABLE",
        Verdict::Usage(_) => "USAGE",
        _ => "PASS",
    }
}

#[allow(
    clippy::too_many_arguments,
    reason = "Same contract inputs as check-printability plus the search limits."
)]
pub fn run(
    stl: &Path,
    limit: usize,
    top: usize,
    overhang_deg: f64,
    nozzle: f64,
    min_wall: Option<f64>,
    wall_samples: usize,
    baseplate_eps: f64,
    options: PrintabilityOptions,
) -> Outcome {
    let mesh = match scad_mesh::load(stl) {
        Ok(m) if !m.faces.is_empty() => m,
        Ok(_) => {
            return Outcome::new(
                Verdict::Degraded("mesh unavailable".into()),
                vec!["DEGRADED: mesh has no faces".into()],
            );
        }
        Err(e) => {
            return Outcome::new(
                Verdict::Degraded("mesh unavailable".into()),
                vec![format!("DEGRADED: {e}")],
            );
        }
    };
    let scored = candidates(&mesh, limit)
        .into_par_iter()
        .map(|axis| {
            let mut measures = None;
            let outcome = super::run_measured(
                stl,
                axis,
                overhang_deg,
                nozzle,
                min_wall,
                wall_samples,
                baseplate_eps,
                options.clone(),
                None,
                &mut measures,
            );
            Candidate {
                axis,
                outcome,
                measures,
            }
        })
        .collect::<Vec<_>>();
    rank(stl, scored, top, options.profile.as_ref())
}

/// Rank scored candidates (in generation order) into the orient-print outcome.
fn rank(
    stl: &Path,
    scored: Vec<Candidate>,
    top: usize,
    profile: Option<&scad_core::manufacturing_profiles::ManufacturingProfile>,
) -> Outcome {
    // Stable sort over the generation order keeps exact ties deterministic.
    let mut ranked = scored.iter().collect::<Vec<_>>();
    ranked.sort_by_key(|c| rank_key(c));
    let Some(best) = ranked.first().copied() else {
        return Outcome::new(
            Verdict::Degraded("no candidates".into()),
            vec!["DEGRADED: no orientation candidates".into()],
        );
    };
    let overall = match verdict(best) {
        Verdict::Passed(_) => {
            let total = scored
                .iter()
                .filter_map(|candidate| match &candidate.outcome.verdict {
                    Verdict::Passed(count) => Some(*count),
                    _ => None,
                })
                .reduce(scad_core::Checked::add);
            total.map_or(Verdict::Done, Verdict::Passed)
        }
        other => other,
    };
    let mut lines = vec![
        format!(
            "BEST --build-axis={} ({}; {} candidate(s) scored)",
            axis_arg(best.axis),
            verdict_word(&best.outcome.verdict),
            scored.len()
        ),
        "rank | axis | support mm^2 | longest bridge over limit mm | unsupported layer mm^2 | plate contact mm^2 | height mm | bed | verdict".into(),
    ];
    for (rank, c) in ranked.iter().take(top).enumerate() {
        let row = c.measures.map_or_else(
            || "- | - | - | - | - | -".to_owned(),
            |m| {
                format!(
                    "{:.1} | {:.1} | {:.1} | {:.1} | {:.2} | {}",
                    m.support_area_mm2,
                    m.bridge_over_limit_mm,
                    m.unsupported_layer_mm2,
                    m.plate_contact_mm2,
                    m.height_mm,
                    if m.bed_fit { "fits" } else { "DOES NOT FIT" }
                )
            },
        );
        lines.push(format!(
            "{} | {} | {row} | {}",
            rank + 1,
            axis_arg(c.axis),
            verdict_word(&c.outcome.verdict)
        ));
    }
    match overall {
        Verdict::Passed(_) => {}
        Verdict::Done => lines.push("PASS: no orientation was judged.".into()),
        Verdict::Fail => lines.push(
            "FAIL: every orientation fails or does not fit the bed; the least bad one is first, its reasons below.".into(),
        ),
        _ => lines.push(
            "DEGRADED: the best orientation is not a verified pass -- treat as not checked; details below.".into(),
        ),
    }
    lines.push(format!(
        "check-printability --build-axis={}:",
        axis_arg(best.axis)
    ));
    lines.extend(best.outcome.lines.iter().map(|l| format!("  {l}")));

    let mut records = best
        .outcome
        .json
        .as_ref()
        .and_then(|j| j.get("records").and_then(|v| v.as_array()))
        .cloned()
        .unwrap_or_default();
    // Advisory records never turn untraceable into a verdict; record::push only guards PASS.
    let mut untraceable = Vec::new();
    for c in &scored {
        let Some(m) = c.measures else { continue };
        super::append_record(
            &mut records,
            &mut untraceable,
            &super::record(
                &format!("orient-print candidate {}", axis_arg(c.axis)),
                Judged::Advisory,
                EvidenceClass::Sampled,
                stl,
                Some(super::measured(
                    m.support_area_mm2,
                    0.0,
                    "mm^2",
                    0.0,
                    Sense::AtMost,
                    "overhang face area above the plate steeper than the profile limit",
                )),
                vec![
                    format!("build axis {}", axis_arg(c.axis)),
                    format!("bridge over limit {:.3} mm", m.bridge_over_limit_mm),
                    format!("unsupported layer {:.3} mm^2", m.unsupported_layer_mm2),
                    format!("plate contact {:.3} mm^2", m.plate_contact_mm2),
                    format!("build height {:.3} mm", m.height_mm),
                    format!("bed fit {}", m.bed_fit),
                ],
                profile,
            ),
        );
    }
    let data = scored
        .iter()
        .map(|c| {
            let m = c.measures;
            json!({
                "axis": c.axis,
                "verdict": verdict_word(&c.outcome.verdict),
                "support_area_mm2": m.map(|m| m.support_area_mm2),
                "bridge_over_limit_mm": m.map(|m| m.bridge_over_limit_mm),
                "unsupported_layer_mm2": m.map(|m| m.unsupported_layer_mm2),
                "plate_contact_mm2": m.map(|m| m.plate_contact_mm2),
                "height_mm": m.map(|m| m.height_mm),
                "bed_fit": m.map(|m| m.bed_fit),
            })
        })
        .collect::<Vec<_>>();
    Outcome {
        json: Some(json!({
            "records": records,
            "data": {"orient_print": {"best_axis": best.axis, "candidates": data}},
        })),
        ..Outcome::new(overall, lines)
    }
}

#[cfg(test)]
mod tests;
