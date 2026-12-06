use scad_core::{ExitMap, Outcome, Verdict};
use serde_json::json;
use std::path::{Path, PathBuf};

pub const EXIT_MAP: ExitMap = ExitMap {
    pass: 0,
    fail: 2,
    degraded: Some(0),
    usage: 2,
    extra: &[],
};

fn stls(dir: &Path) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut paths: Vec<_> = entries
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| {
            path.extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("stl"))
        })
        .collect();
    paths.sort();
    paths
}

/// Render through the project's established validation renderer, then inspect its per-part meshes.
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
    // Rendering is the only purpose of this call. Discovery's informational result is independent
    // of validation requirements and never propagates a geometry verdict.
    let _ = crate::validate::run(project, None);
    let mut paths = stls(&project.join("build/positioned"));
    if paths.is_empty() {
        paths = stls(&project.join("build"));
    }
    if paths.is_empty() {
        return Outcome::new(
            Verdict::Usage("no rendered part meshes available".into()),
            vec!["NOT CHECKED: no rendered part meshes available".into()],
        );
    }
    let mut features = Vec::new();
    for path in &paths {
        let Ok(mesh) = scad_mesh::load(path) else {
            continue;
        };
        let part = path.file_stem().and_then(|s| s.to_str()).unwrap_or("part");
        for feature in scad_mesh::feature_discovery::discover(&mesh) {
            features.push(json!({"part":part,"kind":feature.kind,"axis_point_mm":feature.axis_point,
                "axis_direction":feature.axis_direction,"diameter_mm":feature.diameter_mm,
                "depth_mm":feature.depth_mm,"through":feature.through,
                "angular_coverage_deg":feature.angular_coverage_deg,"triangle_count":feature.triangle_count,
                "fit_residual_mm":feature.fit_residual_mm,"confidence":feature.confidence}));
        }
    }
    let summary = format!(
        "Informational feature candidates: {} from {} rendered part mesh(es).",
        features.len(),
        paths.len()
    );
    let mut outcome = Outcome::new(
        Verdict::Degraded("informational feature discovery".into()),
        vec![summary],
    );
    outcome.json = Some(json!({"data":{"features":features}}));
    outcome
}
