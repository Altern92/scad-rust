//! Deterministic build orientation candidate generation and ranking.
use super::{PrintabilityOptions, run_with_options};
use rayon::prelude::*;
use scad_core::{Outcome, Verdict};
use scad_mesh::{Mesh, Point};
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
    pub height: f64,
    pub support_area: f64,
    pub bed_fit: bool,
}

fn dot(a: Point, b: Point) -> f64 {
    (0..3).map(|i| a[i] * b[i]).sum()
}
fn cross(a: Point, b: Point) -> Point {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}
fn norm(a: Point) -> f64 {
    dot(a, a).sqrt()
}
fn normalized(a: Point) -> Point {
    let n = norm(a);
    if n == 0.0 { [0.0; 3] } else { a.map(|x| x / n) }
}

pub fn candidates(mesh: &Mesh, limit: usize) -> Vec<Point> {
    let mut result = vec![
        [1., 0., 0.],
        [-1., 0., 0.],
        [0., 1., 0.],
        [0., -1., 0.],
        [0., 0., 1.],
        [0., 0., -1.],
    ];
    let mut normals = Vec::new();
    for face in &mesh.faces {
        let [a, b, c] = face.map(|i| mesh.vertices[i as usize]);
        let n = normalized(cross(
            [b[0] - a[0], b[1] - a[1], b[2] - a[2]],
            [c[0] - a[0], c[1] - a[1], c[2] - a[2]],
        ));
        let area = norm(cross(
            [b[0] - a[0], b[1] - a[1], b[2] - a[2]],
            [c[0] - a[0], c[1] - a[1], c[2] - a[2]],
        )) / 2.;
        if area > 0.0 {
            normals.push((area, n));
        }
    }
    normals.sort_by(|a, b| {
        b.0.total_cmp(&a.0)
            .then_with(|| a.1[0].total_cmp(&b.1[0]))
            .then_with(|| a.1[1].total_cmp(&b.1[1]))
            .then_with(|| a.1[2].total_cmp(&b.1[2]))
    });
    for (_, n) in normals {
        if result
            .iter()
            .all(|v| dot(*v, n).clamp(-1., 1.).acos().to_degrees() > 1.)
        {
            result.push(n);
        }
        if result.len() >= limit {
            break;
        }
    }
    result.truncate(limit.max(1));
    result
}
pub fn candidates_from_stl(stl: &Path, limit: usize) -> Result<Vec<Point>, String> {
    let mesh = scad_mesh::load(stl).map_err(|e| e.to_string())?;
    Ok(candidates(&mesh, limit))
}

#[allow(clippy::too_many_arguments)]
pub fn run(
    stl: &Path,
    axes: &[Point],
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
    let mut scored = axes
        .to_vec()
        .into_par_iter()
        .map(|axis| {
            let outcome = run_with_options(
                stl,
                axis,
                overhang_deg,
                nozzle,
                min_wall,
                wall_samples,
                baseplate_eps,
                options.clone(),
            );
            let support_area = outcome
                .lines
                .iter()
                .find(|l| l.starts_with("Overhang:"))
                .and_then(|l| l.split_whitespace().nth(1)?.parse().ok())
                .unwrap_or(0.);
            let height = mesh
                .vertices
                .iter()
                .map(|v| dot(*v, normalized(axis)))
                .fold(f64::NEG_INFINITY, f64::max)
                - mesh
                    .vertices
                    .iter()
                    .map(|v| dot(*v, normalized(axis)))
                    .fold(f64::INFINITY, f64::min);
            let bed_fit = options
                .bed
                .map(|bed| {
                    let b = super::build_extents(&mesh, normalized(axis));
                    (0..3).all(|i| b[i] <= bed[i] + 1e-6)
                })
                .unwrap_or(true);
            Candidate {
                axis,
                outcome,
                height,
                support_area,
                bed_fit,
            }
        })
        .collect::<Vec<_>>();
    // Rayon preserves indexed iterator order; explicit tie breakers keep ranking stable.
    scored.sort_by(|a, b| {
        (b.bed_fit && !matches!(b.outcome.verdict, Verdict::Fail))
            .cmp(&(a.bed_fit && !matches!(a.outcome.verdict, Verdict::Fail)))
            .then_with(|| a.support_area.total_cmp(&b.support_area))
            .then_with(|| a.height.total_cmp(&b.height))
            .then_with(|| a.axis[0].total_cmp(&b.axis[0]))
            .then_with(|| a.axis[1].total_cmp(&b.axis[1]))
            .then_with(|| a.axis[2].total_cmp(&b.axis[2]))
    });
    let best = &scored[0];
    let mut lines = vec![
        format!(
            "BEST --build-axis {:.6},{:.6},{:.6}",
            best.axis[0], best.axis[1], best.axis[2]
        ),
        "axis | support area mm^2 | height mm | bed | verdict".into(),
    ];
    for c in scored.iter().take(top) {
        lines.push(format!(
            "{:.6},{:.6},{:.6} | {:.1} | {:.2} | {} | {:?}",
            c.axis[0],
            c.axis[1],
            c.axis[2],
            c.support_area,
            c.height,
            if c.bed_fit { "fit" } else { "FAIL" },
            c.outcome.verdict
        ));
    }
    let records = best
        .outcome
        .json
        .as_ref()
        .and_then(|j| j.get("records").and_then(|v| v.as_array()))
        .into_iter()
        .flatten()
        .cloned()
        .collect::<Vec<_>>();
    Outcome {
        json: Some(serde_json::json!({"records":records})),
        ..Outcome::new(
            if matches!(best.outcome.verdict, Verdict::Pass) && best.bed_fit {
                Verdict::Pass
            } else if scored
                .iter()
                .all(|c| matches!(c.outcome.verdict, Verdict::Fail))
            {
                Verdict::Fail
            } else {
                Verdict::Degraded("best orientation is not a verified pass".into())
            },
            lines,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cube_axes_are_stable() {
        let m = Mesh {
            vertices: vec![[0., 0., 0.], [1., 0., 0.], [0., 1., 0.]],
            faces: vec![[0, 1, 2]],
        };
        assert_eq!(
            &candidates(&m, 6)[..6],
            &[
                [1., 0., 0.],
                [-1., 0., 0.],
                [0., 1., 0.],
                [0., -1., 0.],
                [0., 0., 1.],
                [0., 0., -1.]
            ]
        );
    }
}
