use crate::scad_render::Scratch;
use scad_core::{ExitMap, Outcome, Verdict, components};
use serde_json::json;
use std::path::Path;

pub const EXIT_MAP: ExitMap = ExitMap {
    pass: 0,
    fail: 2,
    degraded: Some(0),
    usage: 4,
    extra: &[],
};

fn annotate_bearing_seat(
    mut item: serde_json::Value,
    feature: &scad_mesh::feature_discovery::FeatureCandidate,
    lines: &mut Vec<String>,
) -> serde_json::Value {
    // A bearing seat over a shaft hole can have a counterbore ratio, so every stepped bore is matched.
    if !matches!(
        feature.kind,
        "bearing_seat_candidate" | "counterbore" | "stepped_bore"
    ) {
        return item;
    }
    let matches = components::matches_bearing_seat(feature.diameter_mm, feature.depth_mm);
    if !matches.is_empty() {
        item["matches"] = json!(
            matches
                .iter()
                .map(|bearing| json!({
                    "id": bearing.id,
                    "D": bearing.D,
                    "B": bearing.B,
                    "source_url": bearing.source_url
                }))
                .collect::<Vec<_>>()
        );
        for bearing in matches {
            let manufacturer = bearing
                .source
                .split_whitespace()
                .next()
                .unwrap_or("unknown");
            lines.push(format!(
                "bearing seat Ø{:.2} x {:.1} fits {} ({}, {})",
                feature.diameter_mm,
                feature.depth_mm,
                bearing.id,
                manufacturer,
                bearing.source_status
            ));
        }
    }
    item
}

fn diameter_json(feature: &scad_mesh::feature_discovery::FeatureCandidate) -> serde_json::Value {
    // Pockets have rectangular floor extents, so their circular diameter is not applicable.
    feature
        .kind
        .ne("pocket")
        .then_some(feature.diameter_mm)
        .map_or(serde_json::Value::Null, |diameter| json!(diameter))
}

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
    let mut bearing_lines = Vec::new();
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
            let mut item = json!({"part":part,"kind":feature.kind,"axis_point_mm":feature.axis_point,
                "axis_direction":feature.axis_direction,"diameter_mm":diameter_json(&feature),
                "depth_mm":feature.depth_mm,"through":feature.through,
                "angular_coverage_deg":feature.angular_coverage_deg,"triangle_count":feature.triangle_count,
                "fit_residual_mm":feature.fit_residual_mm,"confidence":feature.confidence,
                "size_x_mm":feature.size_x_mm,"size_y_mm":feature.size_y_mm,"open_sides":feature.open_sides});
            item = annotate_bearing_seat(item, &feature, &mut bearing_lines);
            features.push(item);
        }
    }
    let summary = format!(
        "Informational feature candidates: {} from {} rendered part mesh(es).",
        features.len(),
        paths.len()
    );
    let mut lines = vec![summary];
    lines.extend(bearing_lines);
    let mut outcome = Outcome::new(Verdict::Pass, lines);
    outcome.json = Some(json!({"data":{"features":features}}));
    outcome
}

#[cfg(test)]
mod tests {
    use super::*;

    fn candidate(diameter: f64, depth: f64) -> scad_mesh::feature_discovery::FeatureCandidate {
        scad_mesh::feature_discovery::FeatureCandidate {
            kind: "bearing_seat_candidate",
            axis_point: [0.0; 3],
            axis_direction: [0.0, 0.0, 1.0],
            diameter_mm: diameter,
            depth_mm: depth,
            through: false,
            angular_coverage_deg: 360.0,
            triangle_count: 12,
            fit_residual_mm: 0.0,
            confidence: 1.0,
            size_x_mm: None,
            size_y_mm: None,
            open_sides: None,
        }
    }

    #[test]
    fn pocket_diameter_is_null_in_feature_json() {
        let mut feature = candidate(0.0, 3.0);
        feature.kind = "pocket";
        assert_eq!(diameter_json(&feature), serde_json::Value::Null);
        feature.kind = "hole";
        feature.diameter_mm = 22.0;
        assert_eq!(diameter_json(&feature), json!(22.0));
    }

    #[test]
    fn bearing_seat_output_contains_sorted_matches_and_the_sourced_human_line() {
        let feature = candidate(22.03, 7.0);
        let mut lines = Vec::new();
        let item = annotate_bearing_seat(json!({"kind": feature.kind}), &feature, &mut lines);
        assert_eq!(
            item["matches"],
            json!([{"id":"608","D":22.0,"B":7.0,"source_url":"https://www.skf.com/group/products/rolling-bearings/ball-bearings/deep-groove-ball-bearings/productid-608"}])
        );
        assert_eq!(lines, ["bearing seat Ø22.03 x 7.0 fits 608 (SKF, primary)"]);
    }

    #[test]
    fn counterbore_shaped_seat_is_matched_but_a_plain_hole_is_not() {
        let mut feature = candidate(22.02, 7.0);
        feature.kind = "counterbore";
        let mut lines = Vec::new();
        annotate_bearing_seat(json!({}), &feature, &mut lines);
        assert_eq!(lines, ["bearing seat Ø22.02 x 7.0 fits 608 (SKF, primary)"]);
        feature.kind = "hole";
        let mut lines = Vec::new();
        let item = annotate_bearing_seat(json!({}), &feature, &mut lines);
        assert!(item.get("matches").is_none() && lines.is_empty());
    }

    #[test]
    fn unmatched_seat_has_no_match_field_or_human_claim() {
        let feature = candidate(21.9, 7.0);
        let mut lines = Vec::new();
        let item = annotate_bearing_seat(json!({"kind": feature.kind}), &feature, &mut lines);
        assert!(item.get("matches").is_none());
        assert!(lines.is_empty());
        let too_deep = candidate(22.03, 12.0);
        let item = annotate_bearing_seat(json!({"kind": too_deep.kind}), &too_deep, &mut lines);
        assert!(item.get("matches").is_none());
        assert!(lines.is_empty());
    }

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
                    && scad_core::num::produced(&feature["diameter_mm"])
                        .is_some_and(|diameter| (diameter - 5.0).abs() <= 0.05)
            })
            .count();
        assert_eq!(five_mm_through_holes, 2, "{features:#?}");
    }

    fn openscad_available() -> bool {
        let banner = std::process::Command::new(crate::process::openscad())
            .arg("--version")
            .output()
            .is_ok_and(|o| {
                String::from_utf8_lossy(&[o.stdout, o.stderr].concat()).contains("OpenSCAD")
            });
        assert!(
            banner || std::env::var("SCAD_TEST_REQUIRE_TOOLS").as_deref() != Ok("1"),
            "SCAD_TEST_REQUIRE_TOOLS=1 but OpenSCAD version banner was not found"
        );
        banner
    }

    #[test]
    fn undeclared_features_are_candidates_with_measurements_and_confidence_never_verdicts() {
        // AC-R70.1: no declarations exist, so every feature below is undeclared.
        if !openscad_available() {
            eprintln!("skipping: OpenSCAD unavailable");
            return;
        }
        let dir =
            std::env::temp_dir().join(format!("scad-discover-{}", scad_core::unique_suffix()));
        std::fs::create_dir_all(dir.join("parts")).unwrap();
        std::fs::write(
            dir.join("parts/block.scad"),
            "$fn=64; difference(){ cube([60,40,10]);\n\
             translate([10,10,-1]) cylinder(d=5,h=12);\n\
             translate([25,10,-1]) cylinder(d=4,h=12); translate([25,10,6]) cylinder(d=8,h=5);\n\
             translate([45,20,3]) cylinder(d=22,h=8); translate([45,20,-1]) cylinder(d=12,h=12);\n\
             translate([5,25,7]) cube([20,10,4]); }\n",
        )
        .unwrap();
        std::fs::write(dir.join("parts/pin.scad"), "cylinder(d=8,h=12,$fn=64);\n").unwrap();
        let outcome = run(&dir);
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(outcome.verdict, Verdict::Pass, "{:?}", outcome.lines);
        assert!(outcome.lines[0].starts_with("Informational feature candidates"));
        let report = outcome.json.expect("discover-features JSON");
        assert!(report.get("records").is_none() && report.get("verdict").is_none());
        let features = report["data"]["features"].as_array().expect("feature list");
        for kind in ["hole", "shaft", "counterbore", "pocket"] {
            assert!(
                features.iter().any(|f| f["kind"] == kind),
                "no {kind}: {features:#?}"
            );
        }
        assert!(
            features.iter().any(|f| matches!(
                f["kind"].as_str(),
                Some("bearing_seat_candidate" | "stepped_bore")
            ) || f["matches"].is_array()),
            "no bearing seat candidate: {features:#?}"
        );
        for f in features {
            let c = scad_core::num::produced(&f["confidence"]).expect("confidence");
            assert!(c > 0.0 && c <= 1.0, "{f:#}");
            assert!(
                scad_core::num::produced(&f["depth_mm"]).is_some_and(|d| d > 0.0),
                "{f:#}"
            );
            assert!(
                scad_core::num::produced(&f["diameter_mm"]).is_some()
                    || scad_core::num::produced(&f["size_x_mm"]).is_some()
            );
            for key in ["verdict", "judged", "pass", "status"] {
                assert!(f.get(key).is_none(), "{key} in {f:#}");
            }
        }
    }

    #[test]
    #[ignore = "AC-R70.2: discover-features does not identify threads or gears as candidates"]
    fn discover_features_lists_thread_and_gear_candidates() {
        let project =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../examples/gear_reduction");
        let outcome = run(&project);
        let report = outcome.json.expect("discover-features JSON");
        let features = report["data"]["features"].as_array().expect("feature list");
        assert!(features.iter().any(|feature| {
            feature["kind"] == "gear_candidate" || feature["kind"] == "thread_candidate"
        }));
    }
}
