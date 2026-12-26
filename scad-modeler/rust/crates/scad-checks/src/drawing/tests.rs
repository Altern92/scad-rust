use super::{
    HoleDecl, check_drawing_stackup, csv_cell, decode_dxf_text, dimension_labels, gate_basic_dims,
    measure_hole_dimensions, read_dxf_dims, rendered_dimensions, run,
};

#[test]
fn drawing_name_resolution_uses_exact_match_and_rejects_ambiguous_names() {
    let root = std::env::temp_dir().join(format!("drawing-name-{}", scad_core::unique_suffix()));
    fs::create_dir_all(&root).unwrap();
    let decl = root.join("drawing.json");
    fs::write(&decl, r#"{"parts":{"ARM":{}}}"#).unwrap();
    let model = scad_core::model::Model {
        parts: ["Arm", "arm"]
            .into_iter()
            .map(|name| scad_core::model::Part {
                id: scad_core::model::PartId(name.into()),
                scad: root.join(format!("{name}.scad")),
                material: None,
            })
            .collect(),
        ..Default::default()
    };
    let ambiguous = super::run_internal(
        &root,
        &decl,
        &root.join("build"),
        None,
        false,
        false,
        false,
        0.05,
        None,
        &model,
    );
    assert!(matches!(ambiguous.verdict, scad_core::Verdict::Usage(_)));
    assert!(ambiguous.stderr_lines.join("\n").contains("ambiguous"));

    fs::write(&decl, r#"{"parts":{"arm":{}}}"#).unwrap();
    let exact = super::run_internal(
        &root,
        &decl,
        &root.join("build"),
        None,
        false,
        false,
        false,
        0.05,
        None,
        &model,
    );
    assert!(!exact.stderr_lines.join("\n").contains("ambiguous"));
    assert_eq!(model.resolve_part("arm").unwrap().id.0, "arm");

    fs::write(&decl, r#"{"parts":{"ghost":{}}}"#).unwrap();
    let missing = super::run_internal(
        &root,
        &decl,
        &root.join("build"),
        None,
        false,
        false,
        false,
        0.05,
        None,
        &model,
    );
    assert!(matches!(missing.verdict, scad_core::Verdict::Usage(_)));
    let _ = fs::remove_dir_all(root);
}

#[test]
fn legacy_ansi_1252_dxf_decodes_dimension_text_without_loss() {
    let mut dxf = b"0\nSECTION\n2\nHEADER\n9\n$DWGCODEPAGE\n3\nANSI_1252\n0\nENDSEC\n0\nSECTION\n2\nENTITIES\n0\nTEXT\n8\nDIM_H1_D\n1\n".to_vec();
    dxf.push(0xd8); // Ø in the declared Windows-1252 code page.
    dxf.extend_from_slice(b"5.00\n0\nENDSEC\n");
    let root = std::env::temp_dir().join(format!(
        "scad-drawing-codepage-{}-{}",
        std::process::id(),
        scad_core::unique_suffix()
    ));
    assert!(fs::create_dir_all(&root).is_ok());
    let path = root.join("part.dxf");
    assert!(fs::write(&path, dxf).is_ok());
    let dimensions = read_dxf_dims(&path).expect("read Windows-1252 DXF");
    assert_eq!(dimensions.get("H1_D").map(String::as_str), Some("Ø5.00"));
    let _ = fs::remove_dir_all(root);
}

#[test]
fn dxf_decoder_rejects_undeclared_legacy_bytes_and_binary_dxf() {
    assert!(decode_dxf_text(b"0\nSECTION\n\xff").is_err());
    assert!(decode_dxf_text(b"AutoCAD Binary DXF\r\n\x1a\0payload").is_err());
}
use std::{fs, path::PathBuf};

#[test]
fn linked_stackup_nominal_must_match_verified_drawing_dimension() {
    let nonce = scad_core::unique_suffix();
    let root = std::env::temp_dir().join(format!(
        "scad-drawing-stackup-nominal-{}-{nonce}",
        std::process::id()
    ));
    assert!(fs::create_dir_all(&root).is_ok());
    let stackup = root.join("stackup.json");
    let spec = serde_json::json!({"tolerances":{"X":[-0.1,0.1]}});
    let measured = vec![("X".to_owned(), 10.0)];
    assert!(fs::write(&stackup, r#"{"chains":[{"name":"axial","links":[{"name":"housing","drawing":"part.X","nominal_mm":10.0,"tol_mm":0.1}]}]}"#).is_ok());
    assert!(
        check_drawing_stackup(&root, "part", Some(&spec), &measured)
            .is_ok_and(|(fails, count)| fails.is_empty() && count == 2)
    );
    assert!(fs::write(&stackup, r#"{"chains":[{"name":"axial","links":[{"name":"housing","drawing":"part.X","nominal_mm":9.9,"tol_mm":0.1}]}]}"#).is_ok());
    let mismatch = check_drawing_stackup(&root, "part", Some(&spec), &measured);
    assert!(mismatch.is_ok_and(|(fails, count)| {
        count == 2
            && fails.iter().any(|line| {
                line.contains("drawing nominal is 10.000 mm") && line.contains("declares 9.900 mm")
            })
    }));
    let _ = fs::remove_dir_all(root);
}

#[test]
fn basic_dimension_gate_counts_presence_text_and_numeric_checks_in_both_files() {
    let root = std::env::temp_dir().join(format!("drawing-judged-{}", scad_core::unique_suffix()));
    fs::create_dir_all(&root).unwrap();
    let svg = root.join("part.svg");
    let dxf = root.join("part.dxf");
    fs::write(&svg, r#"<svg><text data-dim="X">10.00</text></svg>"#).unwrap();
    fs::write(
        &dxf,
        "0\nSECTION\n2\nENTITIES\n0\nTEXT\n8\nDIM_X\n1\n10.00\n0\nENDSEC\n",
    )
    .unwrap();
    let measured = vec![("X".to_owned(), 10.0)];
    let labels = [("X".to_owned(), "10.00".to_owned())].into_iter().collect();
    let result = gate_basic_dims(&svg, &dxf, &measured, &labels, 0.01, false).unwrap();
    assert_eq!(result.3, 6);
    assert!(!result.1, "{:?}", result.0);
    let _ = fs::remove_dir_all(root);
}

#[test]
fn csv_escapes_cells_with_quotes_and_commas() {
    assert_eq!(csv_cell("a,\"b\""), "\"a,\"\"b\"\"\"");
}

#[test]
fn drawing_tolerances_format_numeric_and_iso286_annotations() {
    let measured = vec![("X".to_owned(), 60.0), ("H1_D".to_owned(), 8.0)];
    let spec = serde_json::json!({"tolerances":{"X":[-0.1,0.1],"H1_D":"H7"}});
    let labels = dimension_labels(Some(&spec), &measured, false).unwrap_or_default();
    assert_eq!(
        labels.get("X").map(String::as_str),
        Some("60.00 +0.100/-0.100")
    );
    assert_eq!(
        labels.get("H1_D").map(String::as_str),
        Some("Ø8.00 H7 +0.015/+0.000")
    );
}

#[test]
fn inch_dimensions_and_tolerances_roundtrip_in_svg_and_dxf() {
    let measured = vec![("X".to_owned(), 25.4), ("H1_D".to_owned(), 8.0)];
    let spec = serde_json::json!({"tolerances":{"X":[-0.1,0.1],"H1_D":"H7"}});
    let labels = dimension_labels(Some(&spec), &measured, true).unwrap_or_default();
    assert_eq!(
        labels.get("X").map(String::as_str),
        Some("1.0000 +0.0039/-0.0039")
    );
    assert!(
        labels
            .get("H1_D")
            .is_some_and(|s| s.ends_with("0.3150 H7 +0.0006/+0.0000"))
    );
    let nonce = scad_core::unique_suffix();
    let root = std::env::temp_dir().join(format!(
        "scad-drawing-inches-{}-{nonce}",
        std::process::id()
    ));
    let svg = root.join("p.svg");
    let dxf = root.join("p.dxf");
    assert!(fs::create_dir_all(&root).is_ok());
    assert!(
        fs::write(
            &svg,
            "<svg><text data-dim=\"X\">1.0000 +0.0039/-0.0039</text></svg>"
        )
        .is_ok()
    );
    assert!(fs::write(&dxf, "0\nTEXT\n8\nDIM_X\n1\n1.0000 +0.0039/-0.0039\n").is_ok());
    assert!(
        gate_basic_dims(&svg, &dxf, &measured[..1], &labels, 0.01, true)
            .is_ok_and(|(_, fail, _, _)| !fail)
    );
    assert!(
        fs::write(
            &svg,
            "<svg><text data-dim=\"X\">0.9990 +0.0039/-0.0039</text></svg>"
        )
        .is_ok()
    );
    assert!(
        gate_basic_dims(&svg, &dxf, &measured[..1], &labels, 0.01, true)
            .is_ok_and(|(_, fail, _, _)| fail)
    );
    let _ = fs::remove_dir_all(root);
}

#[test]
fn drawing_tolerance_readback_detects_a_hand_edited_svg_or_dxf_label() {
    let nonce = scad_core::unique_suffix();
    let root =
        std::env::temp_dir().join(format!("scad-drawing-tol-{}-{nonce}", std::process::id()));
    let svg = root.join("p.svg");
    let dxf = root.join("p.dxf");
    assert!(fs::create_dir_all(&root).is_ok());
    let expected = vec![("X".to_owned(), 60.0)];
    let labels =
        std::collections::BTreeMap::from([("X".to_owned(), "60.00 +0.100/-0.100".to_owned())]);
    assert!(
        fs::write(
            &svg,
            "<svg><text data-dim=\"X\">60.00 +0.100/-0.100</text></svg>"
        )
        .is_ok()
    );
    assert!(fs::write(&dxf, "0\nTEXT\n8\nDIM_X\n1\n60.00 +0.100/-0.100\n").is_ok());
    let good = gate_basic_dims(&svg, &dxf, &expected, &labels, 0.05, false);
    assert!(good.is_ok_and(|(_, failed, _, _)| !failed));
    assert!(
        fs::write(
            &svg,
            "<svg><text data-dim=\"X\">60.00 +0.100/-0.200</text></svg>"
        )
        .is_ok()
    );
    let edited = gate_basic_dims(&svg, &dxf, &expected, &labels, 0.05, false);
    assert!(edited.is_ok_and(|(_, failed, _, _)| failed));
    let _ = fs::remove_dir_all(root);
}

#[test]
fn ordinate_dimensions_group_equal_coordinates_once() {
    let measured = vec![
        ("H1_X".into(), 20.0),
        ("H2_X".into(), 40.0),
        ("H3_X".into(), 40.0),
        ("H1_Y".into(), 15.0),
        ("H2_Y".into(), 15.0),
        ("H3_Y".into(), 30.0),
        ("H1_D".into(), 8.0),
    ];
    let spec = serde_json::json!({"hole_dims":"ordinate"});
    let holes = vec![
        HoleDecl {
            center: [0.0, 0.0, 0.0],
            axis: 2,
            diameter: 8.0
        };
        3
    ];
    let got = rendered_dimensions(Some(&spec), &measured, &holes);
    let keys = got.iter().map(|(k, _)| k.as_str()).collect::<Vec<_>>();
    assert!(keys.contains(&"H2_X+H3_X"));
    assert!(keys.contains(&"H1_Y+H2_Y"));
    assert!(!keys.contains(&"H2_X"));
    assert!(keys.contains(&"H1_D"));
}

#[test]
fn close_ordinate_labels_are_jogged_into_separate_text_lanes() {
    let dims = vec![("H1_X".to_owned(), 15.0), ("H2_X".to_owned(), 15.1)];
    let labels = std::collections::BTreeMap::from([
        ("H1_X".to_owned(), "15.00".to_owned()),
        ("H2_X".to_owned(), "15.10".to_owned()),
    ]);
    let positions = super::ordinate_label_positions(&dims, &labels);
    assert_ne!(positions["H1_X"].1, positions["H2_X"].1);
}

#[test]
fn inch_drawing_declares_mm_geometry_and_converts_gdt_tolerance() {
    let mesh = scad_mesh::Mesh {
        vertices: vec![
            [0.0, 0.0, 0.0],
            [10.0, 0.0, 0.0],
            [10.0, 10.0, 0.0],
            [0.0, 10.0, 0.0],
        ],
        faces: vec![[0, 1, 2], [0, 2, 3]],
    };
    let gdt = vec![super::GdtDecl {
        symbol: "position".into(),
        on: "face".into(),
        tol: 0.1,
        diameter: false,
        datums: vec![],
    }];
    let (svg, dxf) = super::make_orthographic(
        "plate",
        &mesh,
        &[],
        &std::collections::BTreeMap::new(),
        false,
        true,
        false,
        &[],
        &std::collections::BTreeMap::new(),
        &gdt,
        &[],
        "ASME",
        "steel",
        "not declared",
        &[],
    );
    assert!(svg.contains("ORTHOGRAPHIC / in; geometry mm"));
    assert!(svg.contains("display dimensions in; model geometry mm"));
    assert!(dxf.contains("$INSUNITS\n70\n4\n"));
    assert!(dxf.contains("POSITION | 0.0039"));
    assert!(dxf.contains("display dimensions in; model geometry mm"));
}

#[test]
fn ordinate_artifacts_project_grouped_coordinates_to_svg_and_dxf() {
    let mesh = scad_mesh::Mesh {
        vertices: vec![
            [100.0, 10.0, 0.0],
            [130.0, 10.0, 0.0],
            [130.0, 30.0, 0.0],
            [100.0, 30.0, 0.0],
        ],
        faces: vec![[0, 1, 2], [0, 2, 3]],
    };
    let dims = vec![("H1_X+H2_X".to_owned(), 15.0)];
    let labels = std::collections::BTreeMap::from([("H1_X+H2_X".to_owned(), "15.00".to_owned())]);
    let holes = vec![
        HoleDecl {
            center: [115.0, 15.0, 5.0],
            axis: 2,
            diameter: 4.0,
        },
        HoleDecl {
            center: [115.0, 25.0, 5.0],
            axis: 2,
            diameter: 4.0,
        },
    ];
    let (svg, dxf) = super::make_orthographic(
        "plate",
        &mesh,
        &dims,
        &labels,
        false,
        false,
        true,
        &[],
        &std::collections::BTreeMap::new(),
        &[],
        &holes,
        "ISO",
        "not declared",
        "ISO 2768-m",
        &[],
    );
    assert!(svg.contains("data-dim=\"H1_X+H2_X\">15.00</text>"));
    assert!(svg.contains("data-ordinate-origin=\"true\">0</text>"));
    assert_eq!(svg.matches("class=\"ORD_EXT\"").count(), 2);
    assert!(
        svg.contains("M155.000,190.000L178.000,190.000L178.000,294.000L511.000,294.000"),
        "leader stops before its own label"
    );
    assert!(dxf.contains("8\nDIM_H1_X+H2_X\n"));
    assert!(dxf.contains("8\nORD_EXT\n"));
}

#[test]
// Numeric values are bounded by the validated geometry and sampling limits in this routine.
#[allow(clippy::cast_possible_truncation)]
fn circular_hole_dimensions_are_measured_from_mesh_section() {
    let mut mesh = scad_mesh::Mesh::default();
    let n = 64usize;
    for i in 0..n {
        let a = std::f64::consts::TAU * i as f64 / n as f64;
        let b = std::f64::consts::TAU * (i + 1) as f64 / n as f64;
        let base = mesh.vertices.len() as u32;
        mesh.vertices.extend([
            [20.0 + 4.0 * a.cos(), 15.0 + 4.0 * a.sin(), 0.0],
            [20.0 + 4.0 * b.cos(), 15.0 + 4.0 * b.sin(), 0.0],
            [20.0 + 4.0 * a.cos(), 15.0 + 4.0 * a.sin(), 10.0],
            [20.0 + 4.0 * b.cos(), 15.0 + 4.0 * b.sin(), 10.0],
        ]);
        mesh.faces
            .extend([[base, base + 1, base + 2], [base + 1, base + 3, base + 2]]);
    }
    let hole = HoleDecl {
        center: [20.0, 15.0, 5.0],
        axis: 2,
        diameter: 8.0,
    };
    let (dims, unsupported) = measure_hole_dimensions(&mesh, &[hole], [0.0, 0.0, 0.0]);
    assert!(!unsupported, "{dims:?}");
    assert!(
        dims.iter()
            .any(|(k, v)| k == "H1_D" && (*v - 8.0).abs() < 0.02),
        "{dims:?}"
    );
    assert!(
        dims.iter()
            .any(|(k, v)| k == "H1_X" && (*v - 20.0).abs() < 0.02),
        "{dims:?}"
    );
    assert!(
        dims.iter()
            .any(|(k, v)| k == "H1_Y" && (*v - 15.0).abs() < 0.02),
        "{dims:?}"
    );
}

#[test]
fn bom_counts_instances_and_keeps_purchased_mass_declared() {
    let nonce = scad_core::unique_suffix();
    let root =
        std::env::temp_dir().join(format!("scad-drawing-bom-{}-{nonce}", std::process::id()));
    let project = root.join("project");
    let build = root.join("build");
    let setup = (|| -> std::io::Result<()> {
        fs::create_dir_all(project.join("parts"))?;
        fs::create_dir_all(&build)?;
        fs::write(
            project.join("layout.scad"),
            "LAYOUT = [\n [\"plate\", [0,0,0]],\n [\"plate\", [1,0,0]],\n];\n",
        )?;
        fs::write(
            project.join("parts/plate.scad"),
            "// EXPECTED_MASS: 1g @ 7.85 g/cm3\n",
        )?;
        fs::write(
            project.join("fasteners.json"),
            r#"{"fasteners":[{"spec":"socket head","d":3,"length":8,"name":"screw_a"},{"spec":"socket head","d":3,"length":8,"name":"screw_b"}],"purchased":{"bearing":{"designation":"608-2Z","qty":2,"mass_g":12}}}"#,
        )?;
        fs::write(
            build.join("plate.stl"),
            "solid tetra\n facet normal 0 0 -1\n  outer loop\n   vertex 0 0 0\n   vertex 0 1 0\n   vertex 1 0 0\n  endloop\n endfacet\n facet normal 0 -1 0\n  outer loop\n   vertex 0 0 0\n   vertex 1 0 0\n   vertex 0 0 1\n  endloop\n endfacet\n facet normal -1 0 0\n  outer loop\n   vertex 0 0 0\n   vertex 0 0 1\n   vertex 0 1 0\n  endloop\n endfacet\n facet normal 1 1 1\n  outer loop\n   vertex 1 0 0\n   vertex 0 1 0\n   vertex 0 0 1\n  endloop\n endfacet\nendsolid tetra\n",
        )?;
        Ok(())
    })();
    assert!(setup.is_ok());
    let declaration: PathBuf = project.join("drawing.json");
    fs::write(&declaration, r#"{"parts":{"plate":{"material":"PLA"}},"purchased":{"bearing":{"designation":"608-2Z","qty":2,"mass_g":12}}}"#).unwrap_or_else(|e| panic!("fixture write: {e}"));
    let result = run(&project, &declaration, &build, None, true);
    assert_eq!(
        result.verdict,
        scad_core::Verdict::Done,
        "{:?}",
        result.lines
    );
    let csv = fs::read_to_string(build.join("drawings/bom.csv"))
        .unwrap_or_else(|e| panic!("BOM output: {e}"));
    assert!(csv.contains("plate,2,PLA,0.2,0.00,part"), "{csv}");
    assert!(
        csv.contains("M3x8,2,,,,\"fastener socket head (screw_a, screw_b)\""),
        "{csv}"
    );
    assert!(
        csv.contains("608-2Z,2,,,12.00,purchased (bearing)"),
        "{csv}"
    );
    let _ = fs::remove_dir_all(root);
}

#[test]
fn drawing_run_counts_three_measured_bbox_dimensions() {
    let nonce = scad_core::unique_suffix();
    let project = std::env::temp_dir().join(format!("drawing-count-{nonce}"));
    let build = project.join("build");
    assert!(fs::create_dir_all(project.join("parts")).is_ok());
    assert!(fs::create_dir_all(&build).is_ok());
    assert!(fs::write(project.join("parts/part.scad"), "cube([1,1,1]);\n").is_ok());
    assert!(fs::write(project.join("drawing.json"), r#"{"parts":{"part":{}}}"#).is_ok());
    assert!(
        fs::copy(
            concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/tests/data/metamorphic/hole_fn8.stl"
            ),
            build.join("part.stl")
        )
        .is_ok()
    );
    let result = run(&project, &project.join("drawing.json"), &build, None, false);
    assert_eq!(
        result.verdict,
        scad_core::Verdict::Pass(
            scad_core::Checked::new(18)
                .unwrap_or_else(|| unreachable!("three dimensions were compared in SVG and DXF"))
        ),
        "{:?}",
        result.lines
    );
    let _ = fs::remove_dir_all(project);
}
