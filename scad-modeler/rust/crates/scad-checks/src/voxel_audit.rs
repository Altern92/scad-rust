//! Advisory CLI backend for whole-part voxel sampling.
use scad_core::{
    Outcome, Verdict,
    record::{Bound, EvidenceClass, Geometry, Interval, Judged, Measured, Record, Sense},
};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};

pub const EXIT_MAP: scad_core::ExitMap = scad_core::ExitMap {
    pass: 0,
    fail: 0,
    degraded: Some(2),
    usage: 4,
    extra: &[],
};

fn record(path: &Path, pitch: f64, enclosed_volume: f64, volume_upper_bound: f64) -> Record {
    let mut record = Record::new(
        "voxel_audit",
        "voxel-audit",
        env!("CARGO_PKG_VERSION"),
        Judged::Advisory,
        EvidenceClass::Sampled,
    );
    record.derived_from.geometry.push(Geometry {
        path: path.display().to_string(),
        sha256: crate::validate::hash(path),
        repaired: false,
    });
    record.derived_from.solver =
        Some("scad-mesh scanline winding classification and axis-run gap sampling".into());
    record.measured = Some(Measured {
        value: enclosed_volume.max(0.0),
        unit: "mm^3".into(),
        uncertainty: Some(Interval {
            lo: 0.0,
            hi: volume_upper_bound.max(enclosed_volume),
            bound: Bound::Proven,
            basis: "proven enclosure: cavity volume is between zero and the mesh bounding-box volume; interval also contains the sampled estimate".into(),
        }),
        limit: 0.0,
        sense: Sense::AtLeast,
    });
    record.resolve = json!({
        "min_detectable_mm": 3.0_f64.sqrt() * pitch,
        "min_detectable_basis": "grid-centre covering radius: features smaller than this may contain no classified sample",
        "volume_claim": "sampled estimate enclosed by [0, mesh bounding-box volume]; pitch does not bound volume error",
    });
    record.assumptions.push(format!(
        "voxel findings are advisory; pitch {pitch} mm does not bound volume error"
    ));
    record
}

fn component_json(component: &scad_mesh::VoxelComponent) -> Value {
    json!({
        "volume_mm3": component.volume,
        "sampling_pitch_mm": component.pitch_uncertainty,
        "bounds_mm": component.bounds,
        "width_sampled_mm": component.width,
        "voxel_count": component.voxels
    })
}

pub fn run(stls: &[PathBuf], pitch: f64, min_gap: f64) -> Outcome {
    if stls.is_empty()
        || !pitch.is_finite()
        || pitch <= 0.0
        || !min_gap.is_finite()
        || min_gap <= 0.0
    {
        return Outcome::new(
            Verdict::Usage(
                "voxel-audit requires STL files and positive --pitch/--min-gap values".into(),
            ),
            Vec::new(),
        );
    }
    let mut lines = Vec::new();
    let mut records = Vec::new();
    let mut data = Vec::new();
    let mut errors = Vec::new();
    for path in stls {
        let result = scad_mesh::load(path)
            .map_err(|error| error.to_string())
            .and_then(|mesh| {
                let volume_upper_bound = mesh.metrics().bounds.map_or(0.0, |[lo, hi]| {
                    (hi[0] - lo[0]) * (hi[1] - lo[1]) * (hi[2] - lo[2])
                });
                scad_mesh::voxel_audit_with_min_gap(&mesh, pitch, min_gap)
                    .map(|audit| (audit, volume_upper_bound))
            });
        match result {
            Ok((audit, volume_upper_bound)) => {
                lines.push(format!(
                    "ADVISORY: {}: {} enclosed cavities, {} narrow gaps at pitch {pitch} mm.",
                    path.display(),
                    audit.cavities.len(),
                    audit.gaps.len()
                ));
                for (i, cavity) in audit.cavities.iter().enumerate() {
                    lines.push(format!(
                        "ADVISORY: cavity {} volume {:.3} mm^3 bounds {:?}.",
                        i + 1,
                        cavity.volume,
                        cavity.bounds
                    ));
                }
                for (i, gap) in audit.gaps.iter().enumerate() {
                    lines.push(format!(
                        "ADVISORY: narrow gap {} width {:.3}–{:.3} mm bounds {:?}.",
                        i + 1,
                        gap.width.map_or(0.0, |w| w[0]),
                        gap.width.map_or(0.0, |w| w[1]),
                        gap.bounds
                    ));
                }
                let enclosed_volume = audit.cavities.iter().map(|cavity| cavity.volume).sum();
                let record = record(path, pitch, enclosed_volume, volume_upper_bound);
                let mut value = Vec::new();
                if let Err(message) = scad_core::record::push(&record, &mut value) {
                    errors.push(message);
                } else {
                    records.extend(value);
                }
                data.push(json!({"path":path,"pitch_mm":pitch,"min_gap_mm":min_gap,"cavities":audit.cavities.iter().map(component_json).collect::<Vec<_>>(),"gaps":audit.gaps.iter().map(component_json).collect::<Vec<_>>() }));
            }
            Err(error) => {
                lines.push(format!("NOT CHECKED: {}: {error}.", path.display()));
                errors.push(error);
            }
        }
    }
    let mut out = Outcome::new(
        if errors.is_empty() {
            Verdict::Done
        } else {
            Verdict::Degraded("not checked".into())
        },
        lines,
    );
    out.json =
        Some(json!({"data":{"voxel_audit":data},"records":records,"untraceable_records":errors}));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sampled_volume_does_not_claim_pitch_cubed_as_uncertainty() {
        let root =
            std::env::temp_dir().join(format!("scad-voxel-record-{}", scad_core::unique_suffix()));
        std::fs::create_dir_all(&root).expect("create temp dir");
        let stl = root.join("part.stl");
        std::fs::write(&stl, b"mesh").expect("write temp STL");

        let record = record(&stl, 0.4, 12.0, 100.0);
        let interval = record
            .measured
            .as_ref()
            .unwrap()
            .uncertainty
            .as_ref()
            .unwrap();
        assert_eq!(
            (interval.lo, interval.hi, interval.bound),
            (0.0, 100.0, Bound::Proven)
        );
        assert_eq!(record.resolve["min_detectable_mm"], 3.0_f64.sqrt() * 0.4);
        assert_eq!(record.to_value().unwrap()["uncertainty_kind"], "enclosure");
        assert!(
            record.resolve["volume_claim"]
                .as_str()
                .unwrap()
                .contains("mesh bounding-box volume")
        );

        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn successful_voxel_sampling_is_done_without_claiming_a_judgment() {
        let stl = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/metamorphic/hole_fn8.stl");
        let outcome = run(&[stl], 0.4, 0.4);
        assert_eq!(outcome.verdict, Verdict::Done);
    }

    #[test]
    #[allow(clippy::unwrap_used)]
    fn voxel_audit_is_advisory_and_never_judges_against_a_limit() {
        // AC-R28.2 does not apply: voxel-audit has no verdict limit, so it never emits PASS/FAIL.
        let stl = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/metamorphic/hole_fn8.stl");
        for pitch in [0.4, 2.0] {
            let outcome = run(std::slice::from_ref(&stl), pitch, pitch);
            let records = outcome.json.as_ref().unwrap()["records"]
                .as_array()
                .unwrap();
            assert!(!records.is_empty());
            for record in records {
                assert_eq!(record["verdict"], "ADVISORY");
            }
        }
    }

    fn append_cube(mesh: &mut scad_mesh::Mesh, low: f64, size: f64, reverse: bool) {
        let high = low + size;
        let points = [
            [low, low, low],
            [high, low, low],
            [high, high, low],
            [low, high, low],
            [low, low, high],
            [high, low, high],
            [high, high, high],
            [low, high, high],
        ];
        let base = u32::try_from(mesh.vertices.len()).unwrap_or(0);
        mesh.vertices.extend(points);
        let faces = [
            [0, 2, 1],
            [0, 3, 2],
            [4, 5, 6],
            [4, 6, 7],
            [0, 1, 5],
            [0, 5, 4],
            [1, 2, 6],
            [1, 6, 5],
            [2, 3, 7],
            [2, 7, 6],
            [3, 0, 4],
            [3, 4, 7],
        ];
        mesh.faces.extend(faces.map(|face| {
            let mut face = face.map(|index| base + index);
            if reverse {
                face.swap(1, 2);
            }
            face
        }));
    }

    #[test]
    #[allow(clippy::unwrap_used)]
    fn voxel_cavity_count_agrees_with_check_connectivity_for_the_same_mesh() {
        let mut mesh = scad_mesh::Mesh::default();
        append_cube(&mut mesh, 0.0, 10.0, false);
        append_cube(&mut mesh, 3.0, 4.0, true);
        let voxel = scad_mesh::voxel_audit(&mesh, 0.25).unwrap();
        assert_eq!(voxel.cavities.len(), 1);
        assert!((voxel.cavities[0].volume - 64.0).abs() <= 3.0 * 0.25 * 10.0 * 10.0);

        let root = std::env::temp_dir().join(format!(
            "scad-voxel-connectivity-{}",
            scad_core::unique_suffix()
        ));
        std::fs::create_dir_all(&root).unwrap();
        let stl = root.join("part.stl");
        let scad = root.join("part.scad");
        std::fs::write(&stl, b"in-memory mesh supplied").unwrap();
        std::fs::write(&scad, "// EXPECTED_CAVITIES: 1\n").unwrap();
        let connectivity = crate::check_connectivity::run_with_mesh(&stl, &scad, &mesh);
        let _ = std::fs::remove_dir_all(root);
        assert_eq!(
            connectivity.verdict,
            scad_core::Checked::new(2).map_or(Verdict::Done, Verdict::Passed),
            "one body and one cavity judgment: {:?}",
            connectivity.lines
        );
        assert!(
            connectivity
                .lines
                .iter()
                .any(|line| line.contains("1 declared enclosed cavity"))
        );
    }
}
