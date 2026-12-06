use crate::scad_render::Scratch;
use scad_core::{ExitMap, Outcome, Verdict};
use serde_json::json;
use std::path::Path;

pub const EXIT_MAP: ExitMap = ExitMap {
    pass: 0,
    fail: 2,
    degraded: Some(0),
    usage: 4,
    extra: &[],
};

/// Render parts in an isolated scratch directory and inspect the resulting meshes.
pub fn run(project: &Path) -> Outcome {
    if !project.is_dir() {
        return Outcome::new(
            Verdict::Usage(format!(
                "project directory not found: {}",
                project.display()
            )),
            Vec::new(),
        );
    }
    let parts = project.join("parts");
    let sources = std::fs::read_dir(&parts)
        .ok()
        .into_iter()
        .flatten()
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| {
            p.extension()
                .is_some_and(|x| x.eq_ignore_ascii_case("scad"))
        })
        .collect::<Vec<_>>();
    let Ok(scratch) = Scratch::new() else {
        return Outcome::new(
            Verdict::Degraded("no part meshes could be rendered".into()),
            vec!["NOT CHECKED: scratch directory unavailable".into()],
        );
    };
    let paths = sources
        .iter()
        .enumerate()
        .filter_map(|(i, source)| {
            let target = scratch.join(format!("part-{i}.stl"));
            match scratch.render(source, &target, None, std::time::Duration::from_secs(300)) {
                Ok(()) => Some(target),
                Err(_) => None,
            }
        })
        .collect::<Vec<_>>();
    if paths.is_empty() {
        return Outcome::new(
            Verdict::Degraded("no part meshes could be rendered".into()),
            vec!["NOT CHECKED: no rendered part meshes available".into()],
        );
    }
    let mut features = Vec::new();
    for (index, path) in paths.iter().enumerate() {
        let Ok(mesh) = scad_mesh::load(path) else {
            continue;
        };
        let part = sources
            .get(index)
            .and_then(|s| s.file_stem())
            .and_then(|s| s.to_str())
            .unwrap_or("part");
        for feature in scad_mesh::feature_discovery::discover(&mesh) {
            features.push(json!({"part":part,"kind":feature.kind,"axis_point_mm":feature.axis_point,
                "axis_direction":feature.axis_direction,"diameter_mm":feature.diameter_mm,
                "depth_mm":feature.depth_mm,"through":feature.through,
                "angular_coverage_deg":feature.angular_coverage_deg,"triangle_count":feature.triangle_count,
                "fit_residual_mm":feature.fit_residual_mm,"confidence":feature.confidence,
                "size_x_mm":feature.size_x_mm,"size_y_mm":feature.size_y_mm,"open_sides":feature.open_sides}));
        }
    }
    let summary = format!(
        "Informational feature candidates: {} from {} rendered part mesh(es).",
        features.len(),
        paths.len()
    );
    let mut outcome = Outcome::new(Verdict::Pass, vec![summary]);
    outcome.json = Some(json!({"data":{"features":features}}));
    outcome
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gear_reduction_keeps_its_two_five_mm_through_holes() {
        if std::env::var_os("OPENSCAD").is_none() {
            eprintln!("skipping: OPENSCAD is not set");
            return;
        }
        let project =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../examples/gear_reduction");
        let outcome = run(&project);
        let features = outcome.json.expect("discover-features JSON")["data"]["features"]
            .as_array()
            .expect("feature list")
            .clone();
        eprintln!("gear_reduction discovered features: {features:#?}");
        let five_mm_through_holes = features
            .iter()
            .filter(|feature| {
                feature["kind"] == "hole"
                    && feature["through"] == true
                    && feature["diameter_mm"]
                        .as_f64()
                        .is_some_and(|diameter| (diameter - 5.0).abs() <= 0.05)
            })
            .count();
        assert_eq!(five_mm_through_holes, 2, "{features:#?}");
    }
}
