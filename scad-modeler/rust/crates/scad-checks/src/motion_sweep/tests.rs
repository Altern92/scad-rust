use super::*;

#[test]
fn motion_boundary_keeps_degrees_and_millimetres_typed() {
    assert_eq!(
        motion_angle(Some(&json!(90.0)), 0.0),
        Angle::new(90.0).unwrap().get()
    );
    assert_eq!(
        motion_length(Some(&json!(2.5)), 0.0),
        Length::new(2.5).unwrap().get()
    );
    assert_eq!(
        motion_origin(Some(&json!([1.0, 2.0, 3.0]))),
        [1.0, 2.0, 3.0]
    );
}

#[test]
fn swallowed_contact_json_keeps_rounded_angle_list_shape() {
    assert_eq!(
        swallowed_contact_angles(&[(12.0004, 0, 3.1, 45.2, 0.4)]),
        vec![12.0]
    );
}

#[test]
fn motion_driver_type_is_exact_and_missing_type_defaults_to_revolute() {
    let contacts: [Value; 0] = [];
    let valid = vec![json!({"id":"m","drivers":[{"part":"a"}]})];
    assert!(typed_fields(&contacts, &valid).is_ok());
    for kind in [
        Value::Null,
        json!("slider"),
        json!("linear"),
        json!("Prismatic"),
        json!(7),
    ] {
        let motions = vec![json!({"id":"m","drivers":[{"part":"a","type":kind}]})];
        let error = typed_fields(&contacts, &motions).unwrap_err();
        assert!(error.contains("revolute") && error.contains("prismatic"));
    }
    for kind in ["revolute", "prismatic"] {
        let motions = vec![json!({"id":"m","drivers":[{"part":"a","type":kind}]})];
        assert!(typed_fields(&contacts, &motions).is_ok());
    }
}

#[test]
fn driver_group_pair_is_skipped_only_for_identical_ordered_driver_lists() {
    let resolved = vec![
        (json!({"part":"a","_driver_id":"g0"}), 0),
        (json!({"part":"b","_driver_id":"g0"}), 1),
        (json!({"part":"a","_driver_id":"g1"}), 0),
        (json!({"part":"c","_driver_id":"g1"}), 2),
        (json!({"part":"b"}), 1),
    ];
    assert!(!same_ordered_drivers(&resolved, 0, 1));
    let one_group = vec![
        (json!({"part":"a","_driver_id":"g0"}), 0),
        (json!({"part":"b","_driver_id":"g0"}), 1),
    ];
    assert!(same_ordered_drivers(&one_group, 0, 1));
}

#[test]
fn combined_motion_grid_is_bounded_and_keeps_the_corners() {
    let two = combined_motion_positions(&vec![json!({"range_deg":[0,50]}); 2]);
    assert_eq!(two.len(), 256);
    for corner in [[0., 0.], [50., 0.], [0., 50.], [50., 50.]] {
        assert!(two.iter().any(|p| p == &corner), "{corner:?}");
    }
    for count in [3, 8, 9, 40] {
        let grid = combined_motion_positions(&vec![json!({"range_deg":[0,1]}); count]);
        assert!(grid.len() > 200 && grid.len() <= MAX_COMBINED_POSITIONS);
        assert!(grid.iter().all(|p| p.len() == count));
    }
}

#[test]
fn motion_joints_reject_non_objects_null_and_motions_typo() {
    let dir =
        std::env::temp_dir().join(format!("scad-motion-reader-{}", scad_core::unique_suffix()));
    fs::create_dir_all(&dir).unwrap();
    let path = dir.join("joints.json");
    for input in ["7", r#"{"motion":null}"#, r#"{"motions":[]}"#] {
        fs::write(&path, input).unwrap();
        assert!(read_joints(&path).is_err(), "accepted {input}");
    }
    // A bare list of contacts is the documented short form.
    for input in ["{}", "[]"] {
        fs::write(&path, input).unwrap();
        assert!(read_joints(&path).is_ok(), "rejected {input}");
    }
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn motion_joints_reject_any_case_motion_prefix_key_without_motion() {
    let dir = std::env::temp_dir().join(format!("scad-motion-typo-{}", scad_core::unique_suffix()));
    fs::create_dir_all(&dir).unwrap();
    let path = dir.join("joints.json");
    let motion = r#"[{"id":"m","drivers":[{"part":"a"}]}]"#;
    for key in [
        "Motion",
        "MOTIONS",
        "motion_cases",
        "Motions",
        "MotionCases",
    ] {
        fs::write(&path, format!(r#"{{"contacts":[],"{key}":{motion}}}"#)).unwrap();
        let error = read_joints(&path).expect_err(key);
        assert!(error.contains(&format!("\"{key}\"")), "{key}: {error}");
        assert!(error.contains("\"motion\""), "{key}: {error}");
    }
    // Comment keys, other unknown keys and a correctly spelled "motion" next to a
    // look-alike keep today's behaviour.
    for input in [
        format!(r#"{{"_motion":{motion}}}"#),
        format!(r#"{{"$motion":{motion}}}"#),
        format!(r#"{{"_Motions":{motion},"notes":"x","kinematics":{motion}}}"#),
        format!(r#"{{"motion":{motion},"Motion":{motion}}}"#),
        format!(r#"{{"motion":[],"motion_cases":{motion}}}"#),
    ] {
        fs::write(&path, &input).unwrap();
        assert!(read_joints(&path).is_ok(), "rejected {input}");
    }
    fs::write(&path, format!(r#"{{"motion":{motion},"Motion":[]}}"#)).unwrap();
    let (_, motions, _) = read_joints(&path).unwrap();
    assert_eq!(motions.len(), 1);
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn one_driver_per_part_keeps_the_legacy_pose_bytes() {
    let drivers = vec![
        (
            json!({"part":"a","type":"revolute","axis":[0,0,1],"origin":[1.0,2.0,0.0]}),
            0,
        ),
        (
            json!({"part":"b","type":"prismatic","axis":[1,0,0],"ratio":0.25}),
            1,
        ),
    ];
    let actual = composed_transforms(&drivers, 17.0).unwrap();
    let legacy: BTreeMap<_, _> = drivers
        .iter()
        .map(|(driver, part)| (*part, driver_pose(driver, 17.0).unwrap()))
        .collect();
    for (part, pose) in legacy {
        assert_eq!(pose_matrix(&actual[&part]), pose_matrix(&pose));
        assert_eq!(
            serde_json::to_vec(&pose_matrix(&actual[&part])).unwrap(),
            serde_json::to_vec(&pose_matrix(&pose)).unwrap()
        );
    }
}

#[test]
fn motion_sweep_records_are_sampled_and_traceable() {
    let dir =
        std::env::temp_dir().join(format!("scad-motion-record-{}", scad_core::unique_suffix()));
    fs::create_dir_all(&dir).unwrap();
    let joints = dir.join("joints.json");
    let stl = dir.join("part.stl");
    fs::write(&joints, "{}").unwrap();
    fs::write(&stl, "mesh bytes").unwrap();

    for (verdict, expected, clearance) in
        [(Judged::Pass, "PASS", 1.25), (Judged::Fail, "FAIL", 0.25)]
    {
        let record = sweep_record(
            "test-motion",
            verdict,
            8,
            Some(2.0),
            Some([0.0, 10.0]),
            Some(clearance),
            None,
            0.5,
            &joints,
            std::slice::from_ref(&stl),
        );
        let value = record.to_value().unwrap();
        assert_eq!(value["verdict"], expected);
        assert_eq!(value["evidence_class"], "SAMPLED");
        assert_eq!(value["checker_version"], env!("CARGO_PKG_VERSION"));
        assert!(value["derived_from"]["geometry"][0]["sha256"].is_string());
        let source_sha = value["derived_from"]["requirement_source"]["sha256"].as_str();
        assert!(source_sha.is_some_and(|sha| {
            sha.len() == 64 && sha.bytes().all(|byte| byte.is_ascii_hexdigit())
        }));
        assert_eq!(value["derived_from"]["solver"], "scad-mesh motion sweep");
        assert_eq!(value["measured"]["value"], clearance);
        assert_eq!(value["formulas"], json!(["GEAR-013"]));
        assert_eq!(value["measured"]["limit"], 0.5);
        assert!(
            value["assumptions"][0]
                .as_str()
                .unwrap()
                .contains("8 sampled poses")
        );
        assert!(value["assumptions"][0].as_str().unwrap().contains("2 deg"));
        assert!(value["environment"]["os"].is_string());
    }

    let missing = sweep_record(
        "missing-hash",
        Judged::Pass,
        8,
        Some(2.0),
        Some([0.0, 10.0]),
        Some(1.25),
        None,
        0.5,
        &joints,
        &[dir.join("missing.stl")],
    );
    let value = missing.to_value().unwrap();
    assert_eq!(value["verdict"], "INCONCLUSIVE");
    assert!(
        value["assumptions"][2]
            .as_str()
            .unwrap()
            .contains("missing.stl")
    );
    let missing_fail = sweep_record(
        "missing-hash-fail",
        Judged::Fail,
        8,
        Some(2.0),
        Some([0.0, 10.0]),
        Some(0.25),
        None,
        0.5,
        &joints,
        &[dir.join("missing-fail.stl")],
    );
    let value = missing_fail.to_value().unwrap();
    assert_eq!(value["verdict"], "FAIL");
    assert!(
        value["assumptions"][2]
            .as_str()
            .unwrap()
            .contains("missing-fail.stl")
    );

    let missing_joints = dir.join("missing-joints.json");
    let mut untraceable = sweep_record(
        "untraceable-motion",
        Judged::Pass,
        8,
        Some(2.0),
        Some([0.0, 10.0]),
        Some(1.25),
        None,
        0.5,
        &missing_joints,
        std::slice::from_ref(&stl),
    );
    untraceable.derived_from.requirement_source = Some(Source {
        name: "missing-joints.json".into(),
        sha256: None,
    });
    let mut records = Vec::new();
    assert_eq!(scad_core::record::push(&untraceable, &mut records), Ok(()));
    assert_eq!(records[0]["verdict"], "INCONCLUSIVE");
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn motion_record_distinguishes_certified_and_unresolved_intervals() {
    let make_record = || {
        let mut record = Record::new(
            "motion sweep test",
            "motion-sweep",
            env!("CARGO_PKG_VERSION"),
            Judged::Inconclusive,
            EvidenceClass::Sampled,
        );
        record.assumptions.push(
            "a clash narrower than the sampling step can be missed between sampled poses".into(),
        );
        record
    };

    let mut certified = make_record();
    add_motion_record_scope(&mut certified, 1, 0, &[]);
    assert!(
        certified
            .assumptions
            .iter()
            .any(|a| a.contains("intervals certified"))
    );
    assert!(
        !certified
            .assumptions
            .iter()
            .any(|a| a.contains("clash narrower"))
    );

    let mut unresolved = make_record();
    add_motion_record_scope(
        &mut unresolved,
        1,
        0,
        &["arm.stl <-> wall.stl interval [2.0, 3.0]".into()],
    );
    assert!(
        unresolved
            .assumptions
            .iter()
            .any(|a| a.contains("left unresolved intervals"))
    );
    assert!(
        unresolved
            .assumptions
            .iter()
            .any(|a| a.contains("[2.0, 3.0]"))
    );
}

#[test]
fn scalar_helpers_preserve_exact_arithmetic_and_float_spelling() {
    assert_eq!(cross([2.0, 3.0, 5.0], [7.0, 11.0, 13.0]), [-16.0, 9.0, 1.0]);
    assert_eq!(py_num(2.0), "2.0");
    assert_eq!(py_num(-0.25), "-0.25");
    let warning = bevel_undercut_warnings(["p", "w"], 8.0, 40.0, 90.0, 20.0);
    assert_eq!(warning.len(), 1);
    assert!(warning[0].starts_with("bevel gear 'p' (8T) has "));
}

#[test]
fn bevel_undercut_uses_plus_cosine_in_cone_angle() {
    let warnings = bevel_undercut_warnings(["p", "w"], 8.0, 40.0, 60.0, 20.0);
    assert_eq!(warnings.len(), 1);
    assert!(warnings[0].starts_with("bevel gear 'p' (8T) has 8.1 virtual teeth"));
    let twelve_tooth_warnings = bevel_undercut_warnings(["p", "w"], 12.0, 40.0, 60.0, 20.0);
    assert_eq!(twelve_tooth_warnings.len(), 1);
    assert!(twelve_tooth_warnings[0].starts_with("bevel gear 'p' (12T) has 12.3 virtual teeth"));
}

#[test]
fn principal_axis_diagonalizes_a_rotated_asymmetric_solid() {
    let mut mesh = cube([-1.0, -2.0, -3.0], [1.0, 2.0, 3.0]);
    for point in &mut mesh.vertices {
        let [x, y, z] = *point;
        *point = [
            (x - y) * std::f64::consts::FRAC_1_SQRT_2,
            (x + y) * std::f64::consts::FRAC_1_SQRT_2,
            z,
        ];
    }
    let (moments, axes) = principal_axis(&mesh, [0.0; 3]).unwrap();
    let mut sorted = moments;
    sorted.sort_by(f64::total_cmp);
    assert!((sorted[0] - 80.0).abs() < 1e-8, "{moments:?}");
    assert!((sorted[1] - 160.0).abs() < 1e-8, "{moments:?}");
    assert!((sorted[2] - 208.0).abs() < 1e-8, "{moments:?}");
    for axis in axes {
        assert!((norm(axis) - 1.0).abs() < 1e-8);
    }
    assert!(
        axes.iter()
            .any(|axis| (axis[0].abs() - std::f64::consts::FRAC_1_SQRT_2).abs() < 1e-8)
    );
}

#[test]
fn sampled_angle_text_keeps_python_float_decimal() {
    assert_eq!(py_float_repr(95.0), "95.0");
    assert_eq!(py_float_repr(95.25), "95.25");
}

fn cube(min: [f64; 3], max: [f64; 3]) -> Mesh {
    let vertices = vec![
        [min[0], min[1], min[2]],
        [max[0], min[1], min[2]],
        [max[0], max[1], min[2]],
        [min[0], max[1], min[2]],
        [min[0], min[1], max[2]],
        [max[0], min[1], max[2]],
        [max[0], max[1], max[2]],
        [min[0], max[1], max[2]],
    ];
    let faces = vec![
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
    Mesh { vertices, faces }
}

#[cfg(feature = "manifold-rust")]
#[test]
fn manifold_rust_open_mesh_error_is_inconclusive_at_motion_checker_level() {
    let dir = std::env::temp_dir().join(format!(
        "scad-motion-not-closed-{}",
        scad_core::unique_suffix()
    ));
    fs::create_dir_all(&dir).unwrap();
    let moving = dir.join("moving.stl");
    let fixed = dir.join("fixed.stl");
    let joints = dir.join("joints.json");
    let mut open = cube([0.0, 0.0, 0.0], [10.0, 10.0, 10.0]);
    open.faces.drain(2..4);
    scad_mesh::write_stl(&mut fs::File::create(&moving).unwrap(), &open).unwrap();
    scad_mesh::write_stl(
        &mut fs::File::create(&fixed).unwrap(),
        &cube([9.0, 0.0, 0.0], [19.0, 10.0, 10.0]),
    )
    .unwrap();
    fs::write(
        &joints,
        r#"{"static":["fixed"],"motion":[{"id":"not-closed","range_deg":[0,1],"step_deg":1,"drivers":[{"part":"moving","type":"prismatic","axis":[0,0,1]}]}]}"#,
    )
    .unwrap();

    let outcome = run(&joints, &[moving.clone(), fixed], None, None);
    assert!(
        matches!(outcome.verdict, Verdict::Inconclusive(_)),
        "{outcome:?}"
    );
    assert!(
        outcome.json.as_ref().is_some_and(|json| json["records"]
            .as_array()
            .is_some_and(|records| !records.is_empty())),
        "degraded/inconclusive outcomes must retain the records gathered before the return: {outcome:?}"
    );
    let _ = fs::remove_dir_all(dir);
}

#[cfg(feature = "manifold-rust")]
#[test]
fn fail_precedes_not_closed_inconclusive() {
    assert_eq!(super::motion_verdict(true, true, false, 2), Verdict::Fail);
}

#[cfg(feature = "manifold-rust")]
#[test]
fn motion_verdict_counts_checked_pairs() {
    assert_eq!(
        super::motion_verdict(false, false, false, 2),
        Verdict::Pass(scad_core::Checked::new(2).unwrap())
    );
}

fn cone_mesh(axis: [f64; 3], shift: f64) -> Mesh {
    // Two coaxial rings on a linear cone flank, enough to identify its apex.
    let u = if axis[0].abs() > 0.5 {
        [0.0, 1.0, 0.0]
    } else {
        [1.0, 0.0, 0.0]
    };
    let v = cross(axis, u);
    let mut vertices = Vec::new();
    for (t, r) in [(1.0, 0.5), (2.0, 2.0), (3.0, 3.0)] {
        let center = scale(axis, t + shift);
        for i in 0..16 {
            let a = i as f64 * std::f64::consts::TAU / 16.0;
            vertices.push(add(
                center,
                add(scale(u, r * a.cos()), scale(v, r * a.sin())),
            ));
        }
    }
    let mut faces = Vec::new();
    for i in 0..16 {
        let j = (i + 1) % 16;
        faces.push([i as u32, j as u32, (j + 16) as u32]);
        faces.push([i as u32, (j + 16) as u32, (i + 16) as u32]);
    }
    Mesh { vertices, faces }
}

#[test]
fn bevel_tip_lines_register_apex_and_reject_wrong_reference_size() {
    let a = GearAxis {
        point: [0.0; 3],
        dir: [0.0, 0.0, 1.0],
        teeth: 12.0,
        measured: true,
        part: 0,
    };
    let ma = cone_mesh(a.dir, 0.0);
    let aa = bevel_apex(a, &ma, &ma).unwrap();
    let coincident = cone_mesh(a.dir, 0.0);
    let ab = bevel_apex(a, &coincident, &ma).unwrap();
    assert!(norm(sub(aa, ab)) < 1e-9);
    let slid = cone_mesh(a.dir, 1.0);
    let gap = norm(sub(aa, bevel_apex(a, &slid, &ma).unwrap()));
    assert!((gap - 1.0).abs() < 1e-9);
    let wrong = cone_mesh(a.dir, 0.0);
    let wrong_ref = Mesh {
        vertices: wrong.vertices.iter().map(|p| scale(*p, 1.2)).collect(),
        faces: wrong.faces.clone(),
    };
    assert!(
        bevel_apex(a, &ma, &wrong_ref)
            .unwrap_err()
            .contains("not the same gear parameters")
    );
}

#[test]
fn bevel_ref_anchor_orient_is_usage_error() {
    assert!(valid_bevel_ref(Some("bevel_gear(teeth=12, mod=2)")));
    assert!(!valid_bevel_ref(Some(
        "bevel_gear(teeth=12, anchor=CENTER)"
    )));
    assert!(!valid_bevel_ref(Some("bevel_gear(teeth=12, orient=RIGHT)")));
    assert_eq!(
        bevel_ref_usage("b1", "b2"),
        "gear_mesh b1<->b2: \"bevel_ref\" must map both parts to a bevel_gear(...) call string without anchor/orient (the check adds anchor=\"apex\")"
    );
}

// Numeric values are bounded by the validated geometry and sampling limits in this routine.
#[allow(clippy::cast_possible_truncation)]
fn hollow_box(min: [f64; 3], max: [f64; 3], cavity_min: [f64; 3], cavity_max: [f64; 3]) -> Mesh {
    let outer = cube(min, max);
    let inner = cube(cavity_min, cavity_max);
    let mut vertices = outer.vertices;
    let offset = vertices.len() as u32;
    vertices.extend(inner.vertices);
    let mut faces = outer.faces;
    faces.extend(
        inner
            .faces
            .into_iter()
            .map(|[a, b, c]| [a + offset, c + offset, b + offset]),
    );
    Mesh { vertices, faces }
}

fn prepared_part(name: &str, mesh: Mesh) -> Part {
    let topology = mesh.topology();
    Part {
        path: PathBuf::from(name),
        query: QueryMesh::new(&mesh).unwrap(),
        bounds: aabb(&mesh),
        volume: mesh.metrics().volume.abs(),
        watertight: topology.is_watertight,
        prepared: boolean::PreparedSolid::with_volume(&mesh, topology.is_volume)
            .map_err(|error| error.to_string()),
        mesh,
    }
}

#[test]
fn static_entry_resolves_exactly_when_stems_differ_only_in_case() {
    // Two directories: a case-insensitive file system cannot hold Arm.stl and arm.stl.
    let dir = std::env::temp_dir().join(format!("scad-motion-dup-{}", scad_core::unique_suffix()));
    let stls: Vec<PathBuf> = [("a/Arm", 0.0), ("b/arm", 100.0), ("c/base", 200.0)]
        .iter()
        .map(|(name, x)| {
            let path = dir.join(format!("{name}.stl"));
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            let mesh = cube([*x, 0.0, 0.0], [x + 10.0, 10.0, 10.0]);
            scad_mesh::write_stl(&mut fs::File::create(&path).unwrap(), &mesh).unwrap();
            path
        })
        .collect();
    let joints = dir.join("joints.json");
    fs::write(
        &joints,
        r#"{"static": ["arm", "base"], "motion": [{"id": "m", "range_deg": [0, 10], "step_deg": 5,
            "drivers": [{"part": "Arm", "type": "prismatic", "axis": [0, 0, 1], "ratio": 1.0}]}]}"#,
    )
    .unwrap();
    let out = run(&joints, &stls, None, None);
    let _ = fs::remove_dir_all(&dir);
    let text = format!("{out:?}");
    assert!(!text.contains("static entry"), "{text}");
    assert!(!text.contains("unassigned part"), "{text}");
    assert!(out.verdict.is_pass(), "{text}");
}

#[test]
fn two_motion_entries_pin_two_swept_pairs() {
    let dir =
        std::env::temp_dir().join(format!("scad-motion-count-{}", scad_core::unique_suffix()));
    fs::create_dir_all(&dir).unwrap();
    let stls: Vec<PathBuf> = [("a", 0.0), ("b", 100.0)]
        .iter()
        .map(|(name, x)| {
            let path = dir.join(format!("{name}.stl"));
            scad_mesh::write_stl(
                &mut fs::File::create(&path).unwrap(),
                &cube([*x, 0., 0.], [x + 10., 10., 10.]),
            )
            .unwrap();
            path
        })
        .collect();
    let joints = dir.join("joints.json");
    fs::write(&joints, r#"{"motion":[{"id":"m1","range_deg":[0,10],"step_deg":5,"drivers":[{"part":"a","type":"prismatic","axis":[0,0,1]}]},{"id":"m2","range_deg":[0,10],"step_deg":5,"drivers":[{"part":"a","type":"prismatic","axis":[0,0,1]}]}]}"#).unwrap();
    let out = run(&joints, &stls, None, None);
    assert_eq!(
        out.verdict,
        Verdict::Pass(scad_core::Checked::new(2).unwrap())
    ); // 1 moving pair x 2 motion entries
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn containment_detects_full_cube_overlap_but_preserves_cavity_clearance() {
    let cube_2mm = cube([4.0, 4.0, 4.0], [6.0, 6.0, 6.0]);
    let solid = cube([0.0, 0.0, 0.0], [10.0, 10.0, 10.0]);
    let part_a = prepared_part("a.stl", cube_2mm.clone());
    let part_b = prepared_part("b.stl", solid);
    let (depth, collides, volume) =
        pair_measure(&part_a, &QueryPose::IDENTITY, &part_b, &QueryPose::IDENTITY)
            .expect("Manifold containment");
    assert!(collides);
    assert!(depth > 0.0, "depth={depth}");
    assert!(volume.is_some_and(|volume| volume > 0.0));
    let shell = hollow_box([0.0; 3], [10.0; 3], [2.0; 3], [8.0; 3]);
    let shell = prepared_part("shell.stl", shell);
    let (clearance, collides, volume) =
        pair_measure(&part_a, &QueryPose::IDENTITY, &shell, &QueryPose::IDENTITY)
            .expect("Manifold cavity query");
    assert!(!collides, "cube sits entirely in the hollow cavity");
    assert_eq!(volume, None);
    assert!((clearance - 2.0).abs() < 1e-6, "clearance={clearance}");
    assert!(
        bevel_undercut_warnings(["p", "w"], 8.0, 40.0, 90.0, 20.0)
            .iter()
            .any(|w| w.contains("virtual teeth"))
    );
    assert!(bevel_undercut_warnings(["p", "w"], 24.0, 24.0, 90.0, 20.0).is_empty());
}

#[test]
fn pair_measure_uses_the_supplied_pose_for_queries_bounds_and_manifold() {
    let moving = prepared_part("moving.stl", cube([0.0; 3], [1.0; 3]));
    let fixed = prepared_part("fixed.stl", cube([1.5, 0.0, 0.0], [2.5, 1.0, 1.0]));
    let (identity_distance, identity_hit, _) =
        pair_measure(&moving, &QueryPose::IDENTITY, &fixed, &QueryPose::IDENTITY).unwrap();
    assert!(!identity_hit);
    assert!((identity_distance - 0.5).abs() < 1e-8);

    let moved = QueryPose::translation(0.75, 0.0, 0.0);
    let (_, moved_hit, volume) =
        pair_measure(&moving, &moved, &fixed, &QueryPose::IDENTITY).unwrap();
    assert!(moved_hit, "the translated part overlaps the fixed part");
    assert!(volume.is_some_and(|volume| volume > 0.0));
}

fn rotating_pin_run(block_min_y: f64) -> Outcome {
    let dir = std::env::temp_dir().join(format!(
        "scad-motion-swallowed-{}",
        scad_core::unique_suffix()
    ));
    fs::create_dir_all(&dir).unwrap();
    let pin = dir.join("pin.stl");
    let block = dir.join("block.stl");
    let joints = dir.join("joints.json");
    scad_mesh::write_stl(
        &mut fs::File::create(&pin).unwrap(),
        &cube([1.15, -0.05, -0.5], [1.25, 0.05, 0.5]),
    )
    .unwrap();
    scad_mesh::write_stl(
        &mut fs::File::create(&block).unwrap(),
        &cube([-1.0, block_min_y, -1.0], [1.0, block_min_y + 2.0, 1.0]),
    )
    .unwrap();
    fs::write(
        &joints,
        r#"{"static":["block"],"contacts":[{"pair":["pin","block"],"joint_type":"press_fit","expected_interference_mm":[0.0,0.15],"derivation":"test contact"}],"motion":[{"id":"pin-rotation","range_deg":[0,90],"step_deg":90,"drivers":[{"part":"pin","type":"revolute","axis":[0,0,1],"origin":[0,0,0]}]}]}"#,
    )
    .unwrap();
    let outcome = run(&joints, &[pin, block], None, None);
    let _ = fs::remove_dir_all(&dir);
    outcome
}

#[test]
fn declared_press_fit_fails_when_rotating_pin_is_swallowed_at_a_sample() {
    let outcome = rotating_pin_run(0.2);
    let text = format!("{outcome:?}");
    assert_eq!(outcome.verdict, Verdict::Fail, "{text}");
    assert!(text.contains("IMPLAUSIBLE DECLARED OVERLAP"), "{text}");
    assert!(text.contains("t=90.00deg"), "{text}");
}

#[test]
fn declared_press_fit_with_surface_interference_passes_motion_sweep() {
    let outcome = rotating_pin_run(1.24);
    let text = format!("{outcome:?}");
    assert!(outcome.verdict.is_pass(), "{text}");
}

// F-05 (audit 08): the 25 % declared-overlap limit decides these two. After the 90 deg turn the
// pin spans y 1.15..1.25 (0.1 mm), so a block from y 1.22 holds 30 % of it and one from 1.23
// holds 20 %. Both depths (0.03 and 0.02 mm) lie inside the declared 0..0.15 mm, so only the
// fraction limit can make the first FAIL; a limit of 0.9 would pass it.
#[test]
fn declared_press_fit_fails_when_rotating_pin_is_thirty_percent_inside() {
    let outcome = rotating_pin_run(1.22);
    let text = format!("{outcome:?}");
    assert_eq!(outcome.verdict, Verdict::Fail, "{text}");
    assert!(text.contains("IMPLAUSIBLE DECLARED OVERLAP"), "{text}");
    assert!(text.contains("t=90.00deg"), "{text}");
}

#[test]
fn declared_press_fit_passes_when_rotating_pin_is_twenty_percent_inside() {
    let outcome = rotating_pin_run(1.23);
    let text = format!("{outcome:?}");
    assert!(outcome.verdict.is_pass(), "{text}");
    assert!(!text.contains("IMPLAUSIBLE DECLARED OVERLAP"), "{text}");
}

fn vertical_cylinder(center_x: f64, radius: f64, height: f64) -> Mesh {
    let segments = 48_u32;
    let mut vertices = Vec::new();
    for z in [0.0, height] {
        for i in 0..segments {
            let angle = f64::from(i) * std::f64::consts::TAU / f64::from(segments);
            vertices.push([center_x + radius * angle.cos(), radius * angle.sin(), z]);
        }
    }
    let bottom_center = u32::try_from(vertices.len()).expect("small fixed cylinder mesh");
    vertices.push([center_x, 0.0, 0.0]);
    let top_center = u32::try_from(vertices.len()).expect("small fixed cylinder mesh");
    vertices.push([center_x, 0.0, height]);
    let mut faces = Vec::new();
    for i in 0..segments {
        let next = (i + 1) % segments;
        faces.push([i, next, i + segments]);
        faces.push([next, next + segments, i + segments]);
        faces.push([bottom_center, next, i]);
        faces.push([top_center, i + segments, next + segments]);
    }
    Mesh { vertices, faces }
}
#[test]
fn ccd_miss_table_matches_current_motion_sweep() {
    let table = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../../bench/ccd/miss_cases.tsv");
    let text = fs::read_to_string(&table).unwrap();
    let mut misses = 0;
    let mut coupled_rows = 0;
    let mut coupled_detected = 0;
    let mut unresolved = Vec::new();
    for (line_no, row) in text.lines().enumerate().skip(1) {
        let fields: Vec<_> = row.split('\t').collect();
        assert_eq!(fields.len(), 10, "row {}", line_no + 1);
        let expected = fields[1] == "true";
        if fields[0].starts_with("coupled_") {
            let radius: f64 = fields[3].parse().unwrap();
            let thickness: f64 = fields[4].parse().unwrap();
            let outcome = coupled_revolute_run(radius, radius, thickness);
            let detected = outcome.verdict == Verdict::Fail;
            assert_eq!(
                detected, expected,
                "{} stale detection row: {outcome:?}",
                fields[0]
            );
            assert_eq!(fields[9] == "true", !detected);
            coupled_rows += 1;
            coupled_detected += usize::from(detected);
            continue;
        }
        if fields[0].starts_with("composed_") {
            let phase: f64 = fields[7].parse().unwrap();
            let outcome = composed_slide_spin_run(0.0, phase);
            let detected = outcome.verdict == Verdict::Fail;
            assert_eq!(
                detected, expected,
                "{} stale detection row: {outcome:?}",
                fields[0]
            );
            assert_eq!(fields[9] == "true", !detected);
            coupled_rows += 1;
            coupled_detected += usize::from(detected);
            continue;
        }
        let step: f64 = fields[2].parse().unwrap();
        let radius: f64 = fields[3].parse().unwrap();
        let thickness: f64 = fields[4].parse().unwrap();
        let speed: f64 = fields[5].parse().unwrap();
        let interval: f64 = fields[6].parse().unwrap();
        let phase: f64 = fields[7].parse().unwrap();
        let dir = std::env::temp_dir().join(format!("scad-ccd-{}", scad_core::unique_suffix()));
        fs::create_dir_all(&dir).unwrap();
        let moving = dir.join("moving.stl");
        let fixed = dir.join("fixed.stl");
        let linear = fields[0].starts_with("linear_");
        if linear {
            assert!((interval - 2.0 * thickness / speed).abs() < 1e-9);
            scad_mesh::write_stl(
                &mut fs::File::create(&moving).unwrap(),
                &cube(
                    [-thickness / 2.0, -thickness / 2.0, 0.0],
                    [thickness / 2.0, thickness / 2.0, thickness],
                ),
            )
            .unwrap();
            scad_mesh::write_stl(
                &mut fs::File::create(&fixed).unwrap(),
                &cube(
                    [5.0 - thickness / 2.0, -thickness / 2.0, 0.0],
                    [5.0 + thickness / 2.0, thickness / 2.0, thickness],
                ),
            )
            .unwrap();
        } else {
            assert!((speed - radius * std::f64::consts::PI / 180.0).abs() < 1e-9);
            let expected_interval = 2.0 * (thickness / radius).asin().to_degrees();
            assert!((interval - expected_interval).abs() < 1e-8);
            scad_mesh::write_stl(
                &mut fs::File::create(&moving).unwrap(),
                &cube(
                    [0.0, -thickness / 2.0, 0.0],
                    [radius + 2.0 * thickness, thickness / 2.0, thickness],
                ),
            )
            .unwrap();
            scad_mesh::write_stl(
                &mut fs::File::create(&fixed).unwrap(),
                &vertical_cylinder(radius, thickness / 2.0, thickness),
            )
            .unwrap();
        }
        let joints = dir.join("joints.json");
        let lo = -10.0 + phase;
        let hi = 10.0 + phase;
        let driver = if linear {
            format!(r#"{{"part":"moving","type":"prismatic","axis":[1,0,0],"ratio":{speed}}}"#)
        } else {
            r#"{"part":"moving","type":"revolute","axis":[0,0,1],"origin":[0,0,0]}"#.to_owned()
        };
        fs::write(&joints, format!(r#"{{"static":["fixed"],"motion":[{{"id":"ccd","range_deg":[{lo},{hi}],"step_deg":{step},"drivers":[{driver}]}}]}}"#)).unwrap();
        let outcome = run(&joints, &[moving, fixed], None, None);
        let detected = outcome.verdict == Verdict::Fail;
        assert_eq!(
            detected, expected,
            "{} stale detection row: {outcome:?}",
            fields[0]
        );
        assert!(interval > 0.0);
        let predicted = if linear {
            2.0 * thickness < speed * step
        } else {
            thickness < speed * step
        };
        assert_eq!(fields[8] == "true", predicted);
        assert_eq!(fields[9] == "true", !detected);
        if !detected {
            misses += 1;
            unresolved.push(format!("{}: {outcome:?}", fields[0]));
        }
        let _ = fs::remove_dir_all(dir);
    }
    assert_eq!(
        misses, 0,
        "all previously missed contacts must now be detected: {unresolved:?}"
    );
    assert_eq!(
        coupled_rows, 30,
        "coupled and composed table sections must have 30 rows"
    );
    assert_eq!(
        coupled_detected, coupled_rows,
        "all coupled and composed cases detected"
    );
    eprintln!(
        "coupled CCD benchmark: {coupled_detected} detected, {} missed",
        coupled_rows - coupled_detected
    );
}

#[test]
fn generate_ccd_miss_table_from_motion_sweep_runs() {
    if std::env::var_os("CCD_WRITE_TABLE").is_none() {
        return;
    }
    let table = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../../bench/ccd/miss_cases.tsv");
    let mut rows = vec!["case\tdetected\tstep_deg\tradius_mm\tthickness_mm\tvmax_mm_per_deg\tcontact_interval_deg\tphase_deg\tpredicted_miss\tobserved_miss".to_owned()];
    for radius in [10.0_f64, 50.0, 200.0] {
        for thickness in [0.2_f64, 1.0, 3.0] {
            for step in [1.0_f64, 2.0, 4.0] {
                for phase_ix in 0..5 {
                    let phase = step * [0.0, 0.13, 0.31, 0.57, 0.83][phase_ix];
                    let id = format!("rot_r{radius}_w{thickness}_s{step}_p{phase_ix}");
                    let fields = [
                        id,
                        String::new(),
                        step.to_string(),
                        radius.to_string(),
                        thickness.to_string(),
                        (radius * std::f64::consts::PI / 180.0).to_string(),
                        (2.0 * (thickness / radius).asin().to_degrees()).to_string(),
                        phase.to_string(),
                        (thickness < radius * std::f64::consts::PI / 180.0 * step).to_string(),
                        String::new(),
                    ];
                    // This test uses the same fixture and actual checker as the replay test.
                    let dir = std::env::temp_dir()
                        .join(format!("scad-ccd-gen-{}", scad_core::unique_suffix()));
                    fs::create_dir_all(&dir).unwrap();
                    let moving = dir.join("moving.stl");
                    let fixed = dir.join("fixed.stl");
                    scad_mesh::write_stl(
                        &mut fs::File::create(&moving).unwrap(),
                        &cube(
                            [0.0, -thickness / 2.0, 0.0],
                            [radius + 2.0 * thickness, thickness / 2.0, thickness],
                        ),
                    )
                    .unwrap();
                    scad_mesh::write_stl(
                        &mut fs::File::create(&fixed).unwrap(),
                        &vertical_cylinder(radius, thickness / 2.0, thickness),
                    )
                    .unwrap();
                    let joints = dir.join("joints.json");
                    fs::write(&joints, format!(r#"{{"static":["fixed"],"motion":[{{"id":"ccd","range_deg":[{},{}],"step_deg":{},"drivers":[{{"part":"moving","type":"revolute","axis":[0,0,1]}}]}}]}}"#, -10.0 + phase, 10.0 + phase, step)).unwrap();
                    let detected =
                        run(&joints, &[moving, fixed], None, None).verdict == Verdict::Fail;
                    rows.push(
                        fields
                            .iter()
                            .enumerate()
                            .map(|(i, v)| {
                                if i == 1 {
                                    detected.to_string()
                                } else if i == 9 {
                                    (!detected).to_string()
                                } else {
                                    v.clone()
                                }
                            })
                            .collect::<Vec<_>>()
                            .join("\t"),
                    );
                    let _ = fs::remove_dir_all(dir);
                }
            }
        }
    }
    for step in [1.0_f64, 2.0, 4.0] {
        for phase_ix in 0..5 {
            let thickness = 0.2;
            let speed = 1.0;
            let phase = step * [0.0, 0.13, 0.31, 0.57, 0.83][phase_ix];
            let predicted = 2.0 * thickness < speed * step;
            let mut fields = vec![
                format!("linear_s{step}_p{phase_ix}"),
                String::new(),
                step.to_string(),
                "0".into(),
                thickness.to_string(),
                speed.to_string(),
                (2.0 * thickness / speed).to_string(),
                phase.to_string(),
                predicted.to_string(),
                String::new(),
            ];
            let dir = std::env::temp_dir().join(format!(
                "scad-ccd-linear-gen-{}",
                scad_core::unique_suffix()
            ));
            fs::create_dir_all(&dir).unwrap();
            let moving = dir.join("moving.stl");
            let fixed = dir.join("fixed.stl");
            let mesh = cube(
                [-thickness / 2.0, -thickness / 2.0, 0.0],
                [thickness / 2.0, thickness / 2.0, thickness],
            );
            scad_mesh::write_stl(&mut fs::File::create(&moving).unwrap(), &mesh).unwrap();
            let post = cube(
                [5.0 - thickness / 2.0, -thickness / 2.0, 0.0],
                [5.0 + thickness / 2.0, thickness / 2.0, thickness],
            );
            scad_mesh::write_stl(&mut fs::File::create(&fixed).unwrap(), &post).unwrap();
            let joints = dir.join("joints.json");
            fs::write(&joints, format!(r#"{{"static":["fixed"],"motion":[{{"id":"ccd","range_deg":[{},{}],"step_deg":{},"drivers":[{{"part":"moving","type":"prismatic","axis":[1,0,0],"ratio":{speed}}}]}}]}}"#, -10.0 + phase, 10.0 + phase, step)).unwrap();
            let detected = run(&joints, &[moving, fixed], None, None).verdict == Verdict::Fail;
            fields[1] = detected.to_string();
            fields[9] = (!detected).to_string();
            rows.push(fields.join("\t"));
            let _ = fs::remove_dir_all(dir);
        }
    }
    for radius in [2.0_f64, 3.0, 4.0, 5.0] {
        for thickness in [0.05_f64, 0.1, 0.15, 0.2, 0.25] {
            let outcome = coupled_revolute_run(radius, radius, thickness);
            let detected = outcome.verdict == Verdict::Fail;
            rows.push(
                [
                    format!("coupled_r{radius}_w{thickness}"),
                    detected.to_string(),
                    "192".to_owned(),
                    radius.to_string(),
                    thickness.to_string(),
                    (2.0 * radius * std::f64::consts::PI / 180.0).to_string(),
                    (thickness / radius).to_string(),
                    "0".to_owned(),
                    "true".to_owned(),
                    (!detected).to_string(),
                ]
                .join("\t"),
            );
        }
    }
    for phase_ix in 0..10 {
        let phase = phase_ix as f64 * 0.01;
        let outcome = composed_slide_spin_run(0.0, phase);
        let detected = outcome.verdict == Verdict::Fail;
        rows.push(
            [
                format!("composed_p{phase_ix}"),
                detected.to_string(),
                "4".into(),
                "0".into(),
                "0.02".into(),
                "1.0".into(),
                "0.04".into(),
                phase.to_string(),
                "true".into(),
                (!detected).to_string(),
            ]
            .join("\t"),
        );
    }
    fs::write(table, format!("{}\n", rows.join("\n"))).unwrap();
}

#[test]
fn coarse_linear_sweep_detects_contact_between_end_samples() {
    let dir =
        std::env::temp_dir().join(format!("scad-motion-linear-{}", scad_core::unique_suffix()));
    fs::create_dir_all(&dir).unwrap();
    let moving = dir.join("moving.stl");
    let fixed = dir.join("fixed.stl");
    let joints = dir.join("joints.json");
    // The overlap lasts 0.004 parameter units around t=2.13. The existing
    // 0.2-unit refinement grid misses it; conservative advancement must find it.
    scad_mesh::write_stl(
        &mut fs::File::create(&moving).unwrap(),
        &cube([-2.131, -0.001, -0.001], [-2.129, 0.001, 0.001]),
    )
    .unwrap();
    scad_mesh::write_stl(
        &mut fs::File::create(&fixed).unwrap(),
        &cube([-0.001; 3], [0.001; 3]),
    )
    .unwrap();
    fs::write(&joints, r#"{"static":["fixed"],"motion":[{"id":"linear","range_deg":[0,4],"step_deg":4,"drivers":[{"part":"moving","type":"prismatic","axis":[1,0,0]}]}]}"#).unwrap();

    let outcome = run(&joints, &[moving, fixed], None, None);
    let text = format!("{outcome:?}");
    assert_eq!(outcome.verdict, Verdict::Fail, "{text}");
    assert!(text.contains("continuous collision found"), "{text}");
    assert!(text.contains("interval ["), "{text}");
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn r200_narrow_rotational_contact_is_found_between_samples() {
    let dir = std::env::temp_dir().join(format!("scad-motion-r200-{}", scad_core::unique_suffix()));
    fs::create_dir_all(&dir).unwrap();
    let moving = dir.join("moving.stl");
    let fixed = dir.join("fixed.stl");
    let joints = dir.join("joints.json");
    scad_mesh::write_stl(
        &mut fs::File::create(&moving).unwrap(),
        &cube([199.9, -0.1, -0.1], [200.1, 0.1, 0.1]),
    )
    .unwrap();
    let angle = 2.13_f64.to_radians();
    let center = [200.0 * angle.cos(), 200.0 * angle.sin(), 0.0];
    scad_mesh::write_stl(
        &mut fs::File::create(&fixed).unwrap(),
        &cube(
            [center[0] - 0.1, center[1] - 0.1, -0.1],
            [center[0] + 0.1, center[1] + 0.1, 0.1],
        ),
    )
    .unwrap();
    fs::write(&joints, r#"{"static":["fixed"],"motion":[{"id":"r200","range_deg":[0,4],"step_deg":4,"drivers":[{"part":"moving","type":"revolute","axis":[0,0,1]}]}]}"#).unwrap();

    let outcome = run(&joints, &[moving, fixed], None, None);
    let text = format!("{outcome:?}");
    assert_eq!(outcome.verdict, Verdict::Fail, "{text}");
    assert!(text.contains("continuous collision found"), "{text}");
    assert!(text.contains("interval ["), "{text}");
    let _ = fs::remove_dir_all(dir);
}

fn coupled_revolute_run(radius_a: f64, radius_b: f64, cube_side: f64) -> Outcome {
    let dir = std::env::temp_dir().join(format!(
        "scad-motion-coupled-revolute-{}",
        scad_core::unique_suffix()
    ));
    fs::create_dir_all(&dir).unwrap();
    let a = dir.join("a.stl");
    let b = dir.join("b.stl");
    let joints = dir.join("joints.json");
    let half = cube_side / 2.0;
    scad_mesh::write_stl(
        &mut fs::File::create(&a).unwrap(),
        &cube(
            [radius_a - half, -half, -half],
            [radius_a + half, half, half],
        ),
    )
    .unwrap();
    scad_mesh::write_stl(
        &mut fs::File::create(&b).unwrap(),
        &cube(
            [-half, -half, radius_b - half],
            [half, half, radius_b + half],
        ),
    )
    .unwrap();
    fs::write(
        &joints,
        r#"{"motion":[{"id":"coupled-revolute","range_deg":[0,192],"step_deg":192,"drivers":[{"part":"a","type":"revolute","axis":[0,0,1]},{"part":"b","type":"revolute","axis":[1,0,0],"ratio":-1}]}]}"#,
    )
    .unwrap();
    let outcome = run(&joints, &[a, b], None, None);
    let _ = fs::remove_dir_all(dir);
    outcome
}

#[test]
fn coupled_revolute_cubes_colliding_only_between_coarse_samples_fail_continuously() {
    let outcome = coupled_revolute_run(2.0, 2.0, 0.05);
    let text = format!("{outcome:?}");
    assert_eq!(outcome.verdict, Verdict::Fail, "{text}");
    assert!(text.contains("continuous collision found"), "{text}");
    assert!(
        text.contains("continuous conservative advancement"),
        "{text}"
    );
}

#[test]
fn coupled_revolute_pair_with_half_millimetre_margin_is_certified() {
    let outcome = coupled_revolute_run(2.0, 3.0, 0.5);
    let text = format!("{outcome:?}");
    assert!(outcome.verdict.is_pass(), "{text}");
    assert!(text.contains("intervals certified"), "{text}");
}

#[test]
fn composed_slide_and_spin_does_not_drop_the_translation() {
    let dir = std::env::temp_dir().join(format!(
        "scad-motion-composed-regression-{}",
        scad_core::unique_suffix()
    ));
    fs::create_dir_all(&dir).unwrap();
    let moving = dir.join("moving.stl");
    let fixed = dir.join("fixed.stl");
    let joints = dir.join("joints.json");
    scad_mesh::write_stl(
        &mut fs::File::create(&moving).unwrap(),
        &cube([-0.1, -0.1, -0.1], [0.1, 0.1, 0.1]),
    )
    .unwrap();
    scad_mesh::write_stl(
        &mut fs::File::create(&fixed).unwrap(),
        &cube([2.0, -0.1, -0.1], [2.2, 0.1, 0.1]),
    )
    .unwrap();
    fs::write(&joints, r#"{"static":["fixed"],"motion":[{"id":"composed","range_deg":[0,4],"step_deg":4,"drivers":[{"part":"moving","type":"prismatic","axis":[1,0,0],"ratio":1},{"part":"moving","type":"revolute","axis":[0,0,1]}]}]}"#).unwrap();
    let outcome = run(&joints, &[moving, fixed], None, None);
    assert_eq!(outcome.verdict, Verdict::Fail, "{outcome:?}");
    let _ = fs::remove_dir_all(dir);
}

fn composed_slide_spin_run(obstacle_y: f64, phase: f64) -> Outcome {
    let dir = std::env::temp_dir().join(format!(
        "scad-motion-slide-spin-{}",
        scad_core::unique_suffix()
    ));
    fs::create_dir_all(&dir).unwrap();
    let moving = dir.join("moving.stl");
    let fixed = dir.join("fixed.stl");
    let joints = dir.join("joints.json");
    scad_mesh::write_stl(
        &mut fs::File::create(&moving).unwrap(),
        &cube([-0.01, -0.01, -0.01], [0.01, 0.01, 0.01]),
    )
    .unwrap();
    scad_mesh::write_stl(
        &mut fs::File::create(&fixed).unwrap(),
        &cube(
            [2.09, obstacle_y - 0.01, -0.01],
            [2.11, obstacle_y + 0.01, 0.01],
        ),
    )
    .unwrap();
    fs::write(&joints, format!(r#"{{"static":["fixed"],"motion":[{{"id":"composed","range_deg":[{phase},{}],"step_deg":4,"drivers":[{{"part":"moving","type":"prismatic","axis":[1,0,0],"ratio":1}},{{"part":"moving","type":"revolute","axis":[0,0,1]}}]}}]}}"#, phase + 4.0)).unwrap();
    let outcome = run(&joints, &[moving, fixed], None, None);
    let _ = fs::remove_dir_all(dir);
    outcome
}

#[test]
fn composed_slide_spin_finds_narrow_contact_between_coarse_samples() {
    let outcome = composed_slide_spin_run(0.0, 0.0);
    assert_eq!(outcome.verdict, Verdict::Fail, "{outcome:?}");
    assert!(format!("{outcome:?}").contains("continuous"), "{outcome:?}");
}

#[test]
fn composed_slide_spin_certifies_half_millimetre_clearance() {
    let outcome = composed_slide_spin_run(0.52, 0.0);
    assert!(outcome.verdict.is_pass(), "{outcome:?}");
    assert!(format!("{outcome:?}").contains("intervals certified"));
}

#[test]
fn coupled_advancement_exhaustion_is_inconclusive() {
    let dir = std::env::temp_dir().join(format!(
        "scad-motion-coupled-exhaustion-{}",
        scad_core::unique_suffix()
    ));
    fs::create_dir_all(&dir).unwrap();
    let a = dir.join("a.stl");
    let b = dir.join("b.stl");
    let joints = dir.join("joints.json");
    scad_mesh::write_stl(
        &mut fs::File::create(&a).unwrap(),
        &cube([999.5, -0.5, -0.5], [1000.5, 0.5, 0.5]),
    )
    .unwrap();
    scad_mesh::write_stl(
        &mut fs::File::create(&b).unwrap(),
        &cube([1001.5, -0.5, -0.5], [1002.5, 0.5, 0.5]),
    )
    .unwrap();
    fs::write(
        &joints,
        r#"{"motion":[{"id":"coupled-gear-like","range_deg":[0,100],"step_deg":100,"drivers":[{"part":"a","type":"revolute","axis":[0,0,1]},{"part":"b","type":"revolute","axis":[0,0,1]}]}]}"#,
    )
    .unwrap();
    let outcome = run(&joints, &[a, b], None, None);
    let text = format!("{outcome:?}");
    let _ = fs::remove_dir_all(dir);
    assert!(text.contains("INCONCLUSIVE"), "{text}");
    assert!(!outcome.verdict.is_pass(), "{text}");
    assert!(
        text.contains("continuous advancement left unresolved intervals"),
        "{text}"
    );
}

#[test]
fn close_linear_pass_is_certified_without_inventing_contact() {
    let dir = std::env::temp_dir().join(format!(
        "scad-motion-close-pass-{}",
        scad_core::unique_suffix()
    ));
    fs::create_dir_all(&dir).unwrap();
    let moving = dir.join("moving.stl");
    let fixed = dir.join("fixed.stl");
    let joints = dir.join("joints.json");
    scad_mesh::write_stl(
        &mut fs::File::create(&moving).unwrap(),
        &cube([-0.002, -0.001, -0.001], [0.0, 0.001, 0.001]),
    )
    .unwrap();
    scad_mesh::write_stl(
        &mut fs::File::create(&fixed).unwrap(),
        &cube([0.0002, -0.001, -0.001], [0.0022, 0.001, 0.001]),
    )
    .unwrap();
    fs::write(&joints, r#"{"static":["fixed"],"motion":[{"id":"close-pass","range_deg":[0,4],"step_deg":4,"drivers":[{"part":"moving","type":"prismatic","axis":[1,0,0],"ratio":0.00001}]}]}"#).unwrap();

    let outcome = run(&joints, &[moving, fixed], None, None);
    let text = format!("{outcome:?}");
    assert!(outcome.verdict.is_pass(), "{text}");
    assert!(
        text.contains("continuous conservative advancement"),
        "{text}"
    );
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn unresolved_near_contact_interval_is_inconclusive() {
    assert_eq!(
        EXIT_MAP.code_for(&Verdict::Inconclusive("mesh-query-unreliable".into())),
        EXIT_MAP.fail,
        "unresolved continuous motion keeps its previous FAIL exit mapping"
    );
    let moving = prepared_part("moving.stl", cube([0.0; 3], [1.0; 3]));
    let fixed = prepared_part("fixed.stl", cube([1.01, 0.0, 0.0], [2.01, 1.0, 1.0]));
    let parts = [moving, fixed];
    let pair = Pair {
        a: 0,
        b: 1,
        allow: None,
        required: 0.0,
        declared_joint_type: None,
        declared_window: None,
    };
    let driver = json!({"part":"moving","type":"prismatic","axis":[1,0,0],"ratio":100.0});
    let co_moving_driver = json!({"part":"fixed","type":"prismatic","axis":[1,0,0],"ratio":100.0});

    let error = advance_pair_interval(
        &pair,
        &parts,
        &[(&driver, 0), (&co_moving_driver, 1)],
        0.0,
        1000.0,
        0.0,
    )
    .expect_err("a minimum-step probe cannot certify a co-moving near-contact pair");
    assert!(error.contains("moving.stl <-> fixed.stl interval [0.000000000, 1000.000000000]"));
}

#[test]
fn declared_contact_keeps_motion_clearance_unless_it_overrides_it() {
    let dir = std::env::temp_dir().join(format!(
        "scad-motion-contact-clearance-{}",
        scad_core::unique_suffix()
    ));
    fs::create_dir_all(&dir).unwrap();
    let moving = dir.join("moving.stl");
    let fixed = dir.join("fixed.stl");
    let joints = dir.join("joints.json");
    scad_mesh::write_stl(
        &mut fs::File::create(&moving).unwrap(),
        &cube([-0.002, -0.001, -0.001], [0.0, 0.001, 0.001]),
    )
    .unwrap();
    scad_mesh::write_stl(
        &mut fs::File::create(&fixed).unwrap(),
        &cube([0.0, -0.001, -0.001], [0.002, 0.001, 0.001]),
    )
    .unwrap();
    fs::write(
        &joints,
        r#"{"static":["fixed"],"contacts":[{"pair":["moving","fixed"],"joint_type":"hinge","expected_interference_mm":[0,0.1]}],"motion":[{"id":"contact-clearance","range_deg":[0,2],"step_deg":2,"min_clearance_mm":0.3,"drivers":[{"part":"moving","type":"revolute","axis":[0,0,1]}]}]}"#,
    )
    .unwrap();

    let outcome = run(&joints, &[moving.clone(), fixed.clone()], None, None);
    assert_eq!(outcome.verdict, Verdict::Fail, "{outcome:?}");

    let joints_text = fs::read_to_string(&joints).unwrap();
    fs::write(
        &joints,
        joints_text.replace(
            "expected_interference_mm\":[0,0.1]",
            "expected_interference_mm\":[0,0.1],\"min_clearance_mm\":0",
        ),
    )
    .unwrap();
    let outcome = run(&joints, &[moving, fixed], None, None);
    assert!(outcome.verdict.is_pass(), "{outcome:?}");
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn driver_transform_rotates_about_declared_origin_and_handles_groups() {
    let driver =
        json!({"part":"wheel","type":"revolute","axis":[0,0,1],"origin":[10,0,0],"ratio":1.0});
    let point = transform_point([11.0, 0.0, 0.0], &driver, 90.0).unwrap_or([0.0; 3]);
    assert!((point[0] - 10.0).abs() < 1e-10 && (point[1] - 1.0).abs() < 1e-10);
    let grouped =
        expand(&[json!({"drivers":[{"parts":["a","b"],"type":"prismatic","axis":[1,0,0]}]})]);
    assert_eq!(grouped[0]["drivers"].as_array().map(Vec::len), Some(2));
    assert_eq!(
        grouped[0]["drivers"][0]["_driver_id"],
        grouped[0]["drivers"][1]["_driver_id"]
    );
}

#[test]
fn external_gear_sign_guard_rejects_same_direction_and_accepts_internal_opt_out() {
    let motion =
        vec![json!({"id":"g","drivers":[{"part":"a","ratio":1.0},{"part":"b","ratio":0.5}]})];
    let external = vec![json!({"joint_type":"gear_mesh","pair":["a","b"]})];
    assert_eq!(sign_failures(&external, &motion).len(), 1);
    let internal = vec![json!({"joint_type":"internal_gear_mesh","pair":["a","b"]})];
    assert!(sign_failures(&internal, &motion).is_empty());
}

#[test]
fn declared_allowance_belongs_to_its_own_pair_and_odd_drivers_get_no_shortcut() {
    let contacts = vec![json!({"pair": ["a", "b"], "expected_interference_mm": [0.0, 0.2]})];
    let p = |n: &str| PathBuf::from(format!("{n}.stl"));
    assert!(declared(&contacts, &p("b"), &p("a")).is_some());
    assert!(declared(&contacts, &p("a"), &p("c")).is_none());
    assert!(declared(&contacts, &p("c"), &p("b")).is_none());
    assert!(declared(&contacts, &p("b"), &p("c")).is_none());
    assert!((allowed_depth(contacts.first()) - 0.21).abs() < 1e-12);
    assert!((allowed_depth(Some(&json!({"pair": ["a", "b"]}))) - 0.05).abs() < 1e-12);
    let zero =
        vec![json!({"id":"g","drivers":[{"part":"a","ratio":0.0},{"part":"b","ratio":0.5}]})];
    let external = vec![json!({"joint_type":"gear_mesh","pair":["a","b"]})];
    assert_eq!(sign_failures(&external, &zero).len(), 1);
    let slide = json!({"drivers":[{"type":"prismatic","teeth":20,"ratio":1.0}]});
    assert_eq!(periodicity(&slide), None);
}

#[test]
fn gear_period_requires_agreeing_tooth_pitch() {
    let same = json!({"drivers":[{"type":"revolute","teeth":20,"ratio":1.0},{"type":"revolute","teeth":40,"ratio":-0.5}]});
    assert_eq!(periodicity(&same), Some(18.0));
    let mismatch = json!({"drivers":[{"type":"revolute","teeth":20,"ratio":1.0},{"type":"revolute","teeth":40,"ratio":-1.0}]});
    assert_eq!(periodicity(&mismatch), None);
}

#[test]
fn continuous_period_shortcut_requires_mesh_symmetry_to_numerical_precision() {
    let driver = json!({"type":"revolute","axis":[0,0,1],"origin":[0,0,0]});
    let symmetric = cube([-1.0, -1.0, -1.0], [1.0, 1.0, 1.0]);
    assert!(symmetry(&symmetric, &driver, 90.0, 1e-10).is_some());

    let asymmetric = cube([-1.0, -0.9, -1.0], [1.0, 0.9, 1.0]);
    assert!(symmetry(&asymmetric, &driver, 90.0, 1e-10).is_none());
}

#[test]
fn positive_clearance_requirement_disables_period_shortcut_only_when_needed() {
    let pair = |required| Pair {
        a: 0,
        b: 1,
        allow: None,
        required,
        declared_joint_type: None,
        declared_window: None,
    };
    assert!(clearance_requires_full_range(
        &json!({"min_clearance_mm":0.03}),
        &[pair(0.0)]
    ));
    assert!(clearance_requires_full_range(
        &json!({"min_clearance_mm":0.0}),
        &[pair(0.03)]
    ));
    assert!(!clearance_requires_full_range(
        &json!({"min_clearance_mm":0.0}),
        &[pair(0.0)]
    ));
}

#[test]
fn principal_axis_handles_both_jacobi_rotation_signs() {
    // +-30 deg about Z gives a non-zero, opposite-signed tau, so both branches of the
    // Jacobi rotation run; 45 deg (the test above) gives tau = 0 and only one branch
    for degrees in [30.0_f64, -30.0] {
        let (sin, cos) = degrees.to_radians().sin_cos();
        let mut mesh = cube([-1.0, -2.0, -3.0], [1.0, 2.0, 3.0]);
        for point in &mut mesh.vertices {
            let [x, y, z] = *point;
            *point = [x * cos - y * sin, x * sin + y * cos, z];
        }
        let (moments, axes) = principal_axis(&mesh, [0.0; 3]).unwrap();
        let mut sorted = moments;
        sorted.sort_by(f64::total_cmp);
        for (got, want) in sorted.iter().zip([80.0, 160.0, 208.0]) {
            assert!((got - want).abs() < 1e-8, "{degrees}: {moments:?}");
        }
        // the axis with the largest moment is the box's rotated x axis
        let k = (0..3)
            .max_by(|&i, &j| moments[i].total_cmp(&moments[j]))
            .unwrap();
        assert!(
            (dot(axes[k], [cos, sin, 0.0]).abs() - 1.0).abs() < 1e-8,
            "{degrees}: {axes:?}"
        );
    }
}

#[test]
fn formula_gear_013_reference() {
    let warnings = bevel_undercut_warnings(["p", "w"], 24.0, 24.0, 90.0, 20.0);
    assert!(warnings.is_empty());
}

#[test]
fn formula_gear_013_negative() {
    let warnings = bevel_undercut_warnings(["p", "w"], 12.0, 40.0, 90.0, 20.0);
    assert_eq!(warnings.len(), 1);
    assert!(warnings[0].contains("12.5 virtual teeth"));
}

#[test]
fn composed_speed_bound_covers_measured_vertex_speed_for_nested_revolutes() {
    // Outer fast spin about the origin carries a slow inner spin whose axis is 60 mm out; after the
    // inner half turn the part sits 80 mm from the outer axis, twice its rest distance.
    let part = prepared_part("p.stl", cube([39.5, -0.5, -0.5], [40.5, 0.5, 0.5]));
    let resolved = vec![
        (
            json!({"part":"p","type":"revolute","axis":[0,0,1],"origin":[0,0,0],"ratio":1.0}),
            0,
        ),
        (
            json!({"part":"p","type":"revolute","axis":[0,0,1],"origin":[60,0,0],"ratio":0.01}),
            0,
        ),
        (
            json!({"part":"p","type":"prismatic","axis":[0,0,1],"ratio":0.001}),
            0,
        ),
    ];
    let (lo, hi) = (0.0, 18_000.0);
    let drivers: Vec<_> = resolved.iter().map(|(d, i)| (d, *i)).collect();
    let bound = composed_speed_bound(&drivers, &part, lo, hi).unwrap();
    let h = 1e-3;
    let mut measured: f64 = 0.0;
    for k in 0..=180 {
        let t = lo + (hi - lo) * f64::from(k) / 180.0;
        let a = composed_transforms(&resolved, t).unwrap()[&0];
        let b = composed_transforms(&resolved, t + h).unwrap()[&0];
        for v in &part.mesh.vertices {
            let p = scad_mesh::query::QueryVector::new(v[0], v[1], v[2]);
            let (pa, pb) = (
                a.rotation * p + a.translation,
                b.rotation * p + b.translation,
            );
            measured = measured.max((pb - pa).length() / h);
        }
    }
    assert!(
        measured > 1.3,
        "the fixture must exercise the swing: {measured}"
    );
    assert!(
        bound >= measured * (1.0 + 1e-6),
        "bound {bound} < measured {measured}"
    );
}

#[test]
fn declared_resting_contact_sliding_in_plane_falls_back_to_sampling_not_inconclusive() {
    // pipeline_bench control ctl_motion_hinge: a lid resting on a plate turns about the plate normal; the distance is
    // zero throughout, so conservative advancement can never certify an interval (v1.3.0 Full CI false alarm).
    let dir = std::env::temp_dir().join(format!(
        "scad-motion-resting-{}",
        scad_core::unique_suffix()
    ));
    fs::create_dir_all(&dir).unwrap();
    let base = dir.join("base.stl");
    let cover = dir.join("cover.stl");
    let joints = dir.join("joints.json");
    scad_mesh::write_stl(
        &mut fs::File::create(&base).unwrap(),
        &cube([0.0, 0.0, 0.0], [40.0, 20.0, 5.0]),
    )
    .unwrap();
    scad_mesh::write_stl(
        &mut fs::File::create(&cover).unwrap(),
        &cube([0.0, 0.0, 5.0], [40.0, 20.0, 7.0]),
    )
    .unwrap();
    let declared = r#"{"static":["base"],"contacts":[{"pair":["base","cover"],"joint_type":"resting","expected_interference_mm":[0.0,0.05]}],"motion":[{"id":"swing","range_deg":[0,90],"step_deg":15,"drivers":[{"part":"cover","type":"revolute","axis":[0,0,1],"origin":[20,10,0]}]}]}"#;
    fs::write(&joints, declared).unwrap();
    let outcome = run(&joints, &[base.clone(), cover.clone()], None, None);
    let text = format!("{outcome:?}");
    assert!(outcome.verdict.is_pass(), "{text}");
    assert!(text.contains("declared contact"), "{text}");
    assert!(
        text.contains("sampled, not continuous: coupled or unsupported motion paths"),
        "{text}"
    );
    assert!(!text.contains("continuous collision"), "{text}");
    let records = outcome.json.as_ref().unwrap()["records"]
        .as_array()
        .unwrap();
    let assumptions = records[0]["assumptions"].as_array().unwrap();
    assert!(
        assumptions.iter().any(|a| {
            a.as_str().is_some_and(|s| {
                s.starts_with("finite pose sampling:") && s.ends_with("step size 15 deg")
            })
        }),
        "{assumptions:?}"
    );
    assert!(
        assumptions.iter().all(|a| !a
            .as_str()
            .unwrap_or_default()
            .contains("pair(s) remain sampled")),
        "{assumptions:?}"
    );
    // negative: the same motion without the declared contact is a collision, never PASS
    fs::write(&joints, declared.replace(r#"{"pair":["base","cover"],"joint_type":"resting","expected_interference_mm":[0.0,0.05]}"#, "")).unwrap();
    let outcome = run(&joints, &[base, cover], None, None);
    assert!(!outcome.verdict.is_pass(), "{outcome:?}");
    let _ = fs::remove_dir_all(dir);
}

// H4 (bench/H4_MUTANTS.md): tests that kill FAIL->PASS mutants in evaluate and run_one.

fn h4_run(parts: &[(&str, Mesh)], joints: &str) -> Outcome {
    let dir =
        PathBuf::from(std::env::var_os("CARGO_TARGET_DIR").unwrap_or_else(|| "target".into()))
            .join("179")
            .join(format!("scad-motion-h4-{}", scad_core::unique_suffix()));
    fs::create_dir_all(&dir).unwrap();
    let paths: Vec<PathBuf> = parts
        .iter()
        .map(|(name, mesh)| {
            let path = dir.join(format!("{name}.stl"));
            scad_mesh::write_stl(&mut fs::File::create(&path).unwrap(), mesh).unwrap();
            path
        })
        .collect();
    let joints_path = dir.join("joints.json");
    fs::write(&joints_path, joints).unwrap();
    let outcome = run(&joints_path, &paths, None, None);
    let _ = fs::remove_dir_all(dir);
    outcome
}

fn h4_pair(b: usize, required: f64, allow: Option<f64>) -> Pair {
    Pair {
        a: 0,
        b,
        allow,
        required,
        declared_joint_type: None,
        declared_window: None,
    }
}

#[test]
fn h4_worst_pair_is_the_smallest_margin_not_the_smallest_distance() {
    let unit = || prepared_part("m.stl", cube([0.0; 3], [1.0; 3]));
    // a: 1.0 mm against 2.0 required (margin -1.0); b: 1.5 mm against 0 (margin +1.5).
    let parts = vec![
        unit(),
        prepared_part("a.stl", cube([2.0, 0.0, 0.0], [3.0, 1.0, 1.0])),
        prepared_part("b.stl", cube([-2.5, 0.0, 0.0], [-1.5, 1.0, 1.0])),
    ];
    let (worst, wp, clashes, _) = evaluate(
        &parts,
        &[h4_pair(1, 2.0, None), h4_pair(2, 0.0, None)],
        &BTreeMap::new(),
    )
    .unwrap();
    assert_eq!((wp, clashes.len()), (Some(0), 0), "worst {worst}");
    assert!((worst - 1.0).abs() < 1e-9, "worst {worst}");

    // An allowed contact still owes its clearance: 0.05 mm inside the allowance with 0.5 mm required
    // (margin -0.5) outranks a clear pair 0.2 mm away (margin +0.2).
    let parts = vec![
        unit(),
        prepared_part("t.stl", cube([0.95, 0.0, 0.0], [1.95, 1.0, 1.0])),
        prepared_part("n.stl", cube([-1.2, 0.0, 0.0], [-0.2, 1.0, 1.0])),
    ];
    let (worst, wp, clashes, _) = evaluate(
        &parts,
        &[h4_pair(1, 0.5, Some(0.1)), h4_pair(2, 0.0, None)],
        &BTreeMap::new(),
    )
    .unwrap();
    assert_eq!((wp, clashes.len()), (Some(0), 0), "worst {worst}");
    assert_eq!(worst, 0.0);
}

const H4_SLIDE: &str = r#"{"static":["s"],"motion":[{"id":"slide","range_deg":[0,RANGE_HI],"step_deg":STEP,"stops":{"ends":["END"],"within_deg":WITHIN},"drivers":[{"part":"m","type":"prismatic","axis":[1,0,0]}]}]}"#;

fn h4_slide(stopper: Mesh, hi: &str, step: &str, end: &str, within: &str) -> Outcome {
    let joints = H4_SLIDE
        .replace("RANGE_HI", hi)
        .replace("STEP", step)
        .replace("END", end)
        .replace("WITHIN", within);
    h4_run(&[("m", cube([0.0; 3], [1.0; 3])), ("s", stopper)], &joints)
}

#[test]
fn h4_a_stop_must_be_met_past_the_declared_end_not_the_other_one() {
    // Past the low end only: the declared high end has nothing to stop it.
    let low = || cube([-2.5, 0.0, 0.0], [-1.5, 1.0, 1.0]);
    let outcome = h4_slide(low(), "10", "1", "high", "3");
    let text = format!("{outcome:?}");
    assert_eq!(outcome.verdict, Verdict::Fail, "{text}");
    assert!(text.contains("nothing stops 'slide'"), "{text}");
    let records = outcome.json.as_ref().unwrap()["records"]
        .as_array()
        .unwrap();
    assert_eq!(records[0]["verdict"], "FAIL", "{records:?}");
    // A stopper 1.5 mm past the high end is met within 3 mm.
    let high = cube([12.5, 0.0, 0.0], [13.5, 1.0, 1.0]);
    let outcome = h4_slide(high, "10", "1", "high", "3");
    assert!(outcome.verdict.is_pass(), "{outcome:?}");
    let outcome = h4_slide(low(), "10", "1", "low", "3");
    assert!(outcome.verdict.is_pass(), "{outcome:?}");
    // 3.5 mm past the high end is further than within_deg allows: not a stop.
    let beyond = cube([14.5, 0.0, 0.0], [15.5, 1.0, 1.0]);
    let outcome = h4_slide(beyond, "10", "1", "high", "3");
    assert_eq!(outcome.verdict, Verdict::Fail, "{outcome:?}");
}

#[test]
fn h4_samples_reach_the_high_end_when_the_closest_approach_is_at_the_low_end() {
    // 0.1 mm clear of a block at t = 0, then a clash only for t > 9.5 of [0, 10]: the refinement
    // centres on t = 0 and ends at t = 2, so the plain samples themselves must reach t = 10.
    let outcome = h4_run(
        &[
            ("m", cube([0.0; 3], [1.0; 3])),
            ("near", cube([-1.1, 0.0, 0.0], [-0.1, 1.0, 1.0])),
            ("far", cube([10.5, 0.0, 0.0], [11.5, 1.0, 1.0])),
        ],
        r#"{"static":["near","far"],"motion":[{"id":"slide","range_deg":[0,10],"step_deg":1,"drivers":[{"part":"m","type":"prismatic","axis":[1,0,0]}]}]}"#,
    );
    assert_eq!(outcome.verdict, Verdict::Fail, "{outcome:?}");
}

#[test]
fn h4_the_low_stop_is_probed_below_the_range_not_inside_it() {
    // 0.03 mm short of the moving part at the high end of the range: clear, but within the 0.05 mm
    // "meets" distance, so a probe that walks into the range instead of past the low end finds it.
    let near_high = cube([3.03, 0.0, 0.0], [4.0, 1.0, 1.0]);
    let outcome = h4_slide(near_high, "2", "0.5", "low", "2");
    let text = format!("{outcome:?}");
    assert_eq!(outcome.verdict, Verdict::Fail, "{text}");
    assert!(text.contains("nothing stops 'slide'"), "{text}");
}

#[test]
fn h4_a_range_that_does_not_start_at_zero_is_swept_end_to_end() {
    // The contact sits at t = 2.13 in [-4, 4]; samples that never leave t = lo miss it.
    let outcome = h4_run(
        &[
            (
                "moving",
                cube([-2.131, -0.001, -0.001], [-2.129, 0.001, 0.001]),
            ),
            ("fixed", cube([-0.001; 3], [0.001; 3])),
        ],
        r#"{"static":["fixed"],"motion":[{"id":"linear","range_deg":[-4,4],"step_deg":4,"drivers":[{"part":"moving","type":"prismatic","axis":[1,0,0]}]}]}"#,
    );
    assert_eq!(outcome.verdict, Verdict::Fail, "{outcome:?}");
}

#[test]
fn h4_gear_period_shortcut_sweeps_one_whole_period() {
    // A square (4 "teeth", period 90 deg) turns beside a block 0.2 mm off its flat side; its corners
    // reach the block near 45 deg, so the one-period sweep must reach past t = 0.
    let outcome = h4_run(
        &[
            ("square", cube([-1.0, -1.0, -1.0], [1.0, 1.0, 1.0])),
            ("block", cube([1.2, -0.2, -1.0], [2.0, 0.2, 1.0])),
        ],
        r#"{"static":["block"],"motion":[{"id":"square","range_deg":[0,360],"step_deg":2,"drivers":[{"part":"square","type":"revolute","axis":[0,0,1],"teeth":4}]}]}"#,
    );
    let text = format!("{outcome:?}");
    assert_eq!(outcome.verdict, Verdict::Fail, "{text}");
    assert!(
        text.contains("gear periodicity: sweeping 90.000deg"),
        "{text}"
    );
}

#[test]
fn h4_unresolved_continuous_interval_is_not_reported_as_checked() {
    let outcome = h4_run(
        &[
            ("a", cube([999.5, -0.5, -0.5], [1000.5, 0.5, 0.5])),
            ("b", cube([1001.5, -0.5, -0.5], [1002.5, 0.5, 0.5])),
        ],
        r#"{"motion":[{"id":"unresolved","range_deg":[0,100],"step_deg":100,"drivers":[{"part":"a","type":"revolute","axis":[0,0,1]},{"part":"b","type":"revolute","axis":[0,0,1]}]}]}"#,
    );
    let text = format!("{outcome:?}");
    // The pure-Rust mesh engine reports the same condition as Inconclusive (`motion_verdict`).
    assert!(
        matches!(
            outcome.verdict,
            Verdict::Degraded(_) | Verdict::Inconclusive(_)
        ),
        "{text}"
    );
    let records = outcome.json.as_ref().unwrap()["records"]
        .as_array()
        .unwrap();
    assert_eq!(records[0]["verdict"], "INCONCLUSIVE", "{records:?}");
    assert!(
        text.contains("continuous advancement left unresolved intervals"),
        "{text}"
    );

    // A wide, stationary clearance is certified and remains PASS.
    let clear = h4_run(
        &[
            ("moving", cube([0.0; 3], [1.0; 3])),
            ("fixed", cube([3.0, 0.0, 0.0], [4.0, 1.0, 1.0])),
        ],
        r#"{"static":["fixed"],"motion":[{"id":"clear","range_deg":[0,1],"step_deg":1,"drivers":[{"part":"moving","type":"prismatic","axis":[1,0,0],"ratio":0}]}]}"#,
    );
    assert!(clear.verdict.is_pass(), "{clear:?}");
}

#[test]
fn h4_stop_failure_keeps_unresolved_motion_at_fail() {
    let outcome = h4_run(
        &[
            ("moving", cube([999.5, -0.5, -0.5], [1000.5, 0.5, 0.5])),
            ("fixed", cube([1001.5, -0.5, -0.5], [1002.5, 0.5, 0.5])),
        ],
        r#"{"motion":[{"id":"stopped-unresolved","range_deg":[0,100],"step_deg":100,"stops":{"ends":["high"],"within_deg":1},"drivers":[{"part":"moving","type":"revolute","axis":[0,0,1]},{"part":"fixed","type":"revolute","axis":[0,0,1]}]}]}"#,
    );
    let text = format!("{outcome:?}");
    assert_eq!(outcome.verdict, Verdict::Fail, "{text}");
    assert!(
        text.contains("nothing stops 'stopped-unresolved'"),
        "{text}"
    );
    assert!(text.contains("unresolved intervals"), "{text}");
    let records = outcome.json.as_ref().unwrap()["records"]
        .as_array()
        .unwrap();
    assert_eq!(records[0]["verdict"], "FAIL", "{records:?}");
}

#[test]
fn h4_touching_stop_counts_as_engaged_without_clash() {
    // At the high end the cubes are 0.03 mm apart; a 0.01 mm clear probe must
    // count within the 0.05 mm stop tolerance.
    let near = cube([11.03, 0.0, 0.0], [12.03, 1.0, 1.0]);
    let outcome = h4_slide(near, "10", "1", "high", "0.01");
    assert!(outcome.verdict.is_pass(), "{outcome:?}");

    let far = cube([12.06, 0.0, 0.0], [13.06, 1.0, 1.0]);
    let outcome = h4_slide(far, "10", "1", "high", "0.01");
    assert_eq!(outcome.verdict, Verdict::Fail, "{outcome:?}");
    assert!(format!("{outcome:?}").contains("nothing stops 'slide'"));
}

#[test]
fn h4_continuous_clearance_violation_fails_at_first_contact() {
    let required = h4_run(
        &[
            ("moving", cube([0.0, 0.0, 0.0], [1.0, 1.0, 1.0])),
            ("fixed", cube([1.5, 0.0, 0.0], [2.5, 1.0, 1.0])),
        ],
        r#"{"static":["fixed"],"motion":[{"id":"clearance","range_deg":[0,0.4],"step_deg":0.4,"min_clearance_mm":0.5,"drivers":[{"part":"moving","type":"prismatic","axis":[1,0,0]}]}]}"#,
    );
    let text = format!("{required:?}");
    assert_eq!(required.verdict, Verdict::Fail, "{text}");
    assert!(
        text.contains("continuous collision found")
            || text.contains("continuous clearance violation"),
        "{text}"
    );

    // Increasing the initial gap above the required 0.5 mm keeps the same sweep clear.
    let clear = h4_run(
        &[
            ("moving", cube([0.0, 0.0, 0.0], [1.0, 1.0, 1.0])),
            ("fixed", cube([1.6, 0.0, 0.0], [2.6, 1.0, 1.0])),
        ],
        r#"{"static":["fixed"],"motion":[{"id":"clearance","range_deg":[0,1],"step_deg":1,"min_clearance_mm":0.5,"drivers":[{"part":"moving","type":"prismatic","axis":[1,0,0],"ratio":0}]}]}"#,
    );
    assert!(clear.verdict.is_pass(), "{clear:?}");
}

fn h4_rotary(joints_extra: &str, range: &str, step: &str, arm: Mesh, fixed: Mesh) -> Outcome {
    // "rotary" turns like a revolute but has no continuous advancement, so only the samples decide.
    let joints = format!(
        r#"{{"static":["fixed"],{joints_extra}"motion":[{{"id":"arm","range_deg":{range},"step_deg":{step},"drivers":[{{"part":"arm","type":"rotary","axis":[0,0,1]}}]}}]}}"#
    );
    h4_run(&[("arm", arm), ("fixed", fixed)], &joints)
}

#[test]
fn h4_sampled_pair_is_swept_across_a_range_below_zero() {
    // 0.05 mm cubes at radius 2: they overlap only for t in about [1.6, 4.4] deg of [-90, 90].
    let arm = || cube([1.975, -0.025, -0.025], [2.025, 0.025, 0.025]);
    let at = 3.0_f64.to_radians();
    let (x, y) = (2.0 * at.cos(), 2.0 * at.sin());
    let fixed = || {
        cube(
            [x - 0.025, y - 0.025, -0.025],
            [x + 0.025, y + 0.025, 0.025],
        )
    };
    let outcome = h4_rotary("", "[-90,90]", "1", arm(), fixed());
    let text = format!("{outcome:?}");
    assert_eq!(outcome.verdict, Verdict::Fail, "{text}");
    assert!(!text.contains("continuous collision"), "{text}");
    // Control: the same arm with the block moved out of reach passes.
    let far = cube([x + 1.0, y - 0.025, -0.025], [x + 1.05, y + 0.025, 0.025]);
    assert!(h4_rotary("", "[-90,90]", "1", arm(), far).verdict.is_pass());
}

#[test]
fn h4_sampled_declared_contact_still_owes_its_clearance() {
    let arm = || cube([-0.002, -0.001, -0.001], [0.0, 0.001, 0.001]);
    let fixed = || cube([0.0, -0.001, -0.001], [0.002, 0.001, 0.001]);
    let contact = |clearance: &str| {
        format!(
            r#""contacts":[{{"pair":["arm","fixed"],"joint_type":"hinge","expected_interference_mm":[0,0.1]{clearance}}}],"#
        )
    };
    let outcome = h4_rotary(
        &contact(r#","min_clearance_mm":0.3"#),
        "[0,2]",
        "2",
        arm(),
        fixed(),
    );
    assert_eq!(outcome.verdict, Verdict::Fail, "{outcome:?}");
    let outcome = h4_rotary(
        &contact(r#","min_clearance_mm":0"#),
        "[0,2]",
        "2",
        arm(),
        fixed(),
    );
    assert!(outcome.verdict.is_pass(), "{outcome:?}");
}

fn small_rotating_target(angle_deg: f64) -> Mesh {
    let at = angle_deg.to_radians();
    let (x, y) = (2.0 * at.cos(), 2.0 * at.sin());
    cube(
        [x - 0.025, y - 0.025, -0.025],
        [x + 0.025, y + 0.025, 0.025],
    )
}

#[test]
fn refinement_finds_clash_between_coarse_samples() {
    let arm = cube([1.975, -0.025, -0.025], [2.025, 0.025, 0.025]);
    let outcome = h4_rotary("", "[0,40]", "10", arm, small_rotating_target(13.0));
    assert_eq!(outcome.verdict, Verdict::Fail, "{outcome:?}");
}

#[test]
fn declared_step_samples_the_grid_point_after_refinement() {
    // clash only around t=50 (a grid point of step 10 over [0,90]); a 0.035 mm near miss at t=0 draws the refinement.
    let outcome = h4_run(
        &[
            ("arm", cube([1.975, -0.025, -0.025], [2.025, 0.025, 0.025])),
            ("decoy", cube([2.06, -0.025, -0.025], [2.11, 0.025, 0.025])),
            ("fixed", small_rotating_target(50.0)),
        ],
        r#"{"static":["fixed","decoy"],"motion":[{"id":"arm","range_deg":[0,90],"step_deg":10,"drivers":[{"part":"arm","type":"rotary","axis":[0,0,1]}]}]}"#,
    );
    assert_eq!(outcome.verdict, Verdict::Fail, "{outcome:?}");
}

#[test]
fn clearance_violation_is_reported_after_pair_at_exact_requirement() {
    let outcome = h4_run(
        &[
            ("m", cube([0.0; 3], [1.0; 3])),
            ("n", cube([2.0, 0.0, 0.0], [3.0, 1.0, 1.0])),
            ("t", cube([0.95, 0.0, 0.0], [1.95, 1.0, 1.0])),
        ],
        r#"{"static":["n","t"],"contacts":[{"pair":["m","t"],"joint_type":"hinge","expected_interference_mm":[0,0.1],"min_clearance_mm":0.5}],"motion":[{"id":"arm","range_deg":[0,0],"step_deg":1,"min_clearance_mm":1.0,"drivers":[{"part":"m","type":"rotary","axis":[0,0,1]}]}]}"#,
    );
    assert_eq!(outcome.verdict, Verdict::Fail, "{outcome:?}");
}

#[test]
fn concrete_collision_keeps_fail_precedence_over_an_unresolved_pair() {
    let outcome = h4_run(
        &[
            ("moving", cube([0.0; 3], [1.0; 3])),
            ("overlap", cube([0.5, 0.0, 0.0], [1.5, 1.0, 1.0])),
            ("near", cube([1.01, 0.0, 0.0], [2.01, 1.0, 1.0])),
        ],
        r#"{"motion":[{"id":"precedence","range_deg":[0,100],"step_deg":100,"drivers":[{"part":"moving","type":"prismatic","axis":[1,0,0],"ratio":100},{"part":"near","type":"prismatic","axis":[1,0,0],"ratio":100}]}]}"#,
    );
    let text = format!("{outcome:?}");
    assert_eq!(outcome.verdict, Verdict::Fail, "{text}");
    assert!(
        text.contains("continuous advancement left unresolved intervals"),
        "{text}"
    );
}

#[test]
fn absurd_step_count_is_usage_error() {
    let arm = cube([1.975, -0.025, -0.025], [2.025, 0.025, 0.025]);
    let outcome = h4_rotary("", "[-90,90]", "1e-18", arm, small_rotating_target(3.0));
    assert!(matches!(outcome.verdict, Verdict::Usage(_)), "{outcome:?}");
}

#[test]
fn stop_probes_detect_thin_plate_between_nominal_steps() {
    // a 0.3 mm plate 1.6 mm past the high end: the two probes (1.5 and 3.0 past) straddle it.
    let plate = cube([12.6, 0.0, 0.0], [12.9, 1.0, 1.0]);
    let outcome = h4_slide(plate, "10", "4", "high", "3");
    assert!(outcome.verdict.is_pass(), "{outcome:?}");
    assert!(
        outcome
            .lines
            .join("\n")
            .contains("stop at the high end: parts meet"),
        "{outcome:?}"
    );
}

#[test]
fn stop_probe_count_over_limit_is_usage_error() {
    let outcome = h4_slide(
        cube([100.0, 0.0, 0.0], [101.0, 1.0, 1.0]),
        "10",
        "4",
        "high",
        "1000000",
    );
    assert!(matches!(outcome.verdict, Verdict::Usage(_)), "{outcome:?}");
}

#[test]
fn tilted_corner_contact_depth_exceeds_declared_window() {
    let (c, s) = (0.6f64.cos(), 0.6f64.sin());
    let mut b = cube([0.0; 3], [10.0; 3]);
    for p in &mut b.vertices {
        let (x, y) = (p[0] - 5.0, p[1] - 5.0);
        *p = [
            c * x - s * y + 5.0 + 10.0 * (c + s) / 2.0 + 5.0 - 1.0,
            s * x + c * y + 5.0,
            p[2] + 1.0,
        ];
    }
    let outcome = h4_run(
        &[("a", cube([0.0; 3], [10.0; 3])), ("b", b)],
        r#"{"static":["a"],"contacts":[{"pair":["a","b"],"joint_type":"hinge","expected_interference_mm":[0,0.9]}],"motion":[{"id":"arm","range_deg":[0,0],"step_deg":1,"drivers":[{"part":"b","type":"rotary","axis":[0,0,1]}]}]}"#,
    );
    assert_eq!(outcome.verdict, Verdict::Fail, "{outcome:?}");
}

// AC-R66.2 (CCD-1..4): for linear motion, rotation about a fixed axis, a coupled pair and composed
// drivers, an interval [0, dt] whose bound d0 - Vmax*dt stays above the required gap is certified
// in one step (no extra samples); the same interval 2 % longer, where the bound drops below the
// gap, is not certified by the bound alone.
#[test]
fn interval_is_safe_exactly_when_distance_minus_speed_times_step_stays_above_the_gap() {
    let required = 0.5;
    let cases: [(&str, Mesh, Mesh, Vec<Value>); 4] = [
        (
            "CCD-1 linear",
            cube([0.0; 3], [1.0; 3]),
            cube([3.0, 0.0, 0.0], [4.0, 1.0, 1.0]),
            vec![json!({"part":"a","type":"prismatic","axis":[1,0,0],"ratio":1.0})],
        ),
        (
            "CCD-2 rotation about a fixed axis",
            cube([4.0, -0.5, 0.0], [5.0, 0.5, 1.0]),
            cube([-0.5, 4.0, 0.0], [0.5, 5.0, 1.0]),
            vec![json!({"part":"a","type":"revolute","axis":[0,0,1],"ratio":1.0})],
        ),
        (
            "CCD-3 coupled pair",
            cube([4.0, -0.5, 0.0], [5.0, 0.5, 1.0]),
            cube([7.0, -0.5, 0.0], [8.0, 0.5, 1.0]),
            vec![
                json!({"part":"a","type":"revolute","axis":[0,0,1],"ratio":1.0}),
                json!({"part":"b","type":"revolute","axis":[0,0,1],"origin":[12,0,0],"ratio":-1.0}),
            ],
        ),
        (
            "CCD-4 composed slide and spin",
            cube([4.0, -0.5, 0.0], [5.0, 0.5, 1.0]),
            cube([-0.5, 4.0, 0.0], [0.5, 5.0, 1.0]),
            vec![
                json!({"part":"a","type":"prismatic","axis":[0,1,0],"ratio":0.05}),
                json!({"part":"a","type":"revolute","axis":[0,0,1],"ratio":1.0}),
            ],
        ),
    ];
    for (name, a, b, drivers) in cases {
        let parts = [prepared_part("a.stl", a), prepared_part("b.stl", b)];
        let pair = Pair {
            a: 0,
            b: 1,
            allow: None,
            required,
            declared_joint_type: None,
            declared_window: None,
        };
        let indexed: Vec<(&Value, usize)> = drivers
            .iter()
            .map(|d| (d, usize::from(d["part"] == "b")))
            .collect();
        let (d0, hit, _) = pair_measure(
            &parts[0],
            &QueryPose::IDENTITY,
            &parts[1],
            &QueryPose::IDENTITY,
        )
        .unwrap();
        assert!(!hit && d0 > required, "{name}: d0 {d0}");
        // Vmax over [0, dt]: the summed vertex-speed bound of every driven member.
        let vmax = |dt: f64| -> f64 {
            (0..2)
                .filter_map(|ix| {
                    let member: Vec<_> =
                        indexed.iter().copied().filter(|(_, i)| *i == ix).collect();
                    (!member.is_empty())
                        .then(|| composed_speed_bound(&member, &parts[ix], 0.0, dt).unwrap())
                })
                .sum()
        };
        for (scale, safe) in [(0.98, true), (1.02, false)] {
            let mut dt = (d0 - required) / vmax(1.0);
            for _ in 0..50 {
                dt = scale * (d0 - required) / vmax(dt);
            }
            let bound = d0 - vmax(dt) * dt;
            assert_eq!(bound > required, safe, "{name}: bound {bound} at dt {dt}");
            let samples = advance_pair_interval(&pair, &parts, &indexed, 0.0, dt, required);
            assert_eq!(
                matches!(&samples, Ok(extra) if extra.is_empty()),
                safe,
                "{name}: dt {dt} bound {bound}: {samples:?}"
            );
        }
    }
}

#[test]
fn sampled_motion_record_carries_its_pose_step_in_degrees() {
    let dir = std::env::temp_dir().join(format!("scad-motion-step-{}", scad_core::unique_suffix()));
    fs::create_dir_all(&dir).unwrap();
    let joints = dir.join("joints.json");
    fs::write(&joints, "{}").unwrap();
    for step in [0.5, 2.0] {
        let record = sweep_record(
            "step",
            Judged::Pass,
            8,
            Some(step),
            Some([0.0, 10.0]),
            Some(1.0),
            Some(0.25),
            0.5,
            &joints,
            &[],
        );
        let value = record.to_value().unwrap();
        assert_eq!(value["resolve"]["sampling_step_deg"], step);
        assert_eq!(value["measured"]["unit"], "mm");
    }
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn sampled_motion_clearance_bound_controls_inconclusive_pass_and_fail() {
    let joints = |hi: f64, step: f64, required: f64| {
        format!(
            r#"{{"static":["fixed"],"motion":[{{"id":"sampled","range_deg":[0,{hi}],"step_deg":{step},"min_clearance_mm":{required},"drivers":[{{"part":"moving","type":"unsupported","axis":[0,0,1]}}]}}]}}"#
        )
    };

    // Near the limit, the sampled minimum alone exceeds the requirement, but the
    // actual vertex displacement between poses makes the lower bound cross it.
    let near = h4_run(
        &[
            ("moving", cube([0.0, 0.0, 0.0], [1.0; 3])),
            ("fixed", cube([1.12, 0.0, 0.0], [2.12, 1.0, 1.0])),
        ],
        &joints(20.0, 20.0, 0.1),
    );
    let near_text = format!("{near:?}");
    assert_eq!(
        near.verdict,
        Verdict::Inconclusive("sampled-clearance-bound".into()),
        "{near_text}"
    );
    assert_eq!(EXIT_MAP.code_for(&near.verdict), 5);
    assert!(
        near_text.contains("geometric bound") && near_text.contains("finer step"),
        "{near_text}"
    );
    let near_record = &near.json.as_ref().unwrap()["records"][0];
    assert_eq!(near_record["verdict"], "INCONCLUSIVE");
    assert!(num::produced(&near_record["resolve"]["sampled_clearance_bound_mm"]).unwrap() > 0.0);
    assert_eq!(near_record["measured"]["unit"], "mm");
    assert!(num::produced(&near_record["measured"]["uncertainty"]["lo"]).unwrap() < 0.11);

    // A wide clearance stays a PASS after subtracting the measured geometric bound.
    let clear = h4_run(
        &[
            ("moving", cube([0.0, 0.0, 0.0], [1.0; 3])),
            ("fixed", cube([10.0, 0.0, 0.0], [11.0, 1.0, 1.0])),
        ],
        &joints(1.0, 1.0, 0.1),
    );
    let clear_text = format!("{clear:?}");
    assert!(clear.verdict.is_pass(), "{clear_text}");
    let clear_record = &clear.json.as_ref().unwrap()["records"][0];
    assert_eq!(clear_record["verdict"], "PASS");
    assert!(num::produced(&clear_record["measured"]["uncertainty"]["lo"]).unwrap() > 0.1);

    // A sampled collision remains FAIL even though its interval would straddle the limit.
    let collision = h4_run(
        &[
            ("moving", cube([0.0, 0.0, 0.0], [1.0; 3])),
            ("fixed", cube([0.5, 0.0, 0.0], [1.5, 1.0, 1.0])),
        ],
        &joints(20.0, 20.0, 0.1),
    );
    assert_eq!(collision.verdict, Verdict::Fail, "{collision:?}");
    assert_eq!(
        collision.json.as_ref().unwrap()["records"][0]["verdict"],
        "FAIL"
    );
}

#[test]
fn sampled_declared_nonresting_contact_uses_its_clearance_allowance_and_bound() {
    let joints = r#"{"static":["fixed"],"contacts":[{"pair":["fixed","moving"],"joint_type":"press","expected_interference_mm":[0.0,0.05]}],"motion":[{"id":"sampled","range_deg":[0,180],"step_deg":180,"drivers":[{"part":"moving","type":"unsupported","axis":[0,0,1]}]}]}"#;
    let outcome = h4_run(
        &[
            ("moving", cube([0.0, 0.0, 0.0], [1.0; 3])),
            ("fixed", cube([0.0, 0.0, 1.05], [1.0, 1.0, 2.05])),
        ],
        joints,
    );
    assert_eq!(
        outcome.verdict,
        Verdict::Inconclusive("sampled-clearance-bound".into()),
        "{outcome:?}"
    );
    let record = &outcome.json.as_ref().unwrap()["records"][0];
    assert!(num::produced(&record["resolve"]["sampled_clearance_bound_mm"]).unwrap() > 0.0);
    assert_eq!(record["verdict"], "INCONCLUSIVE");
}

#[test]
fn sampled_contact_with_positive_clearance_uses_required_gap_and_keeps_record_verdict_aligned() {
    let joints = r#"{"static":["fixed"],"contacts":[{"pair":["fixed","moving"],"joint_type":"press","expected_interference_mm":[0,0.05]}],"motion":[{"id":"sampled","range_deg":[0,100],"step_deg":20,"min_clearance_mm":0.5,"drivers":[{"part":"moving","type":"unsupported","axis":[0,0,1]}]}]}"#;
    let outcome = h4_run(
        &[
            ("moving", cube([0.0, 0.0, 0.0], [1.0; 3])),
            ("fixed", cube([1.6, 0.0, 0.0], [2.6, 1.0, 1.0])),
        ],
        joints,
    );
    assert_eq!(
        outcome.verdict,
        Verdict::Inconclusive("sampled-clearance-bound".into()),
        "{outcome:?}"
    );
    let record = &outcome.json.as_ref().unwrap()["records"][0];
    assert_eq!(record["verdict"], "INCONCLUSIVE");
    assert_eq!(num::produced(&record["measured"]["limit"]).unwrap(), 0.5);
    assert!(num::produced(&record["measured"]["uncertainty"]["lo"]).unwrap() < 0.5);

    // A sampled press fit inside its declared allowance is still uncertain when its bound crosses that allowance.
    let overlap_joints = r#"{"static":["fixed"],"contacts":[{"pair":["fixed","moving"],"joint_type":"press","expected_interference_mm":[0,0.05]}],"motion":[{"id":"sampled","range_deg":[0,1],"step_deg":1,"drivers":[{"part":"moving","type":"unsupported","axis":[0,0,1]}]}]}"#;
    let overlap = h4_run(
        &[
            ("moving", cube([0.0, 0.0, 0.0], [1.0; 3])),
            ("fixed", cube([0.0, 0.0, 0.9405], [1.0, 1.0, 1.9405])),
        ],
        overlap_joints,
    );
    assert_eq!(
        overlap.verdict,
        Verdict::Inconclusive("sampled-clearance-bound".into()),
        "{overlap:?}"
    );
    let overlap_record = &overlap.json.as_ref().unwrap()["records"][0];
    assert_eq!(overlap_record["verdict"], "INCONCLUSIVE");
    assert!((num::produced(&overlap_record["measured"]["limit"]).unwrap() + 0.06).abs() < 1e-12);
}

#[test]
fn sampled_record_keeps_the_overall_worst_clearance_when_another_pair_is_sampled() {
    let joints = r#"{"static":["fixed"],"motion":[{"id":"mixed","range_deg":[0,1],"step_deg":1,"min_clearance_mm":0.1,"drivers":[{"part":"sampled","type":"unsupported","axis":[0,0,1]},{"part":"continuous-a","type":"prismatic","axis":[0,0,1],"ratio":0},{"part":"continuous-b","type":"prismatic","axis":[0,0,1],"ratio":0}]}]}"#;
    let outcome = h4_run(
        &[
            ("fixed", cube([0.0, 0.0, 0.0], [1.0, 1.0, 1.0])),
            ("sampled", cube([10.0, 0.0, 0.0], [11.0, 1.0, 1.0])),
            ("continuous-a", cube([20.0, 0.0, 0.0], [21.0, 1.0, 1.0])),
            ("continuous-b", cube([21.2, 0.0, 0.0], [22.2, 1.0, 1.0])),
        ],
        joints,
    );
    let record = &outcome.json.as_ref().unwrap()["records"][0];
    let measured = num::produced(&record["measured"]["value"]).unwrap();
    assert!(
        measured < 1.0,
        "record must preserve the overall worst clearance: {record}"
    );
    assert!(record["measured"]["uncertainty"].is_null());
}

fn h4_refine(range: &str) -> Outcome {
    // decoy: 0.004 mm near miss at t=0 draws the refinement; the only clash is around t=18.
    h4_run(
        &[
            ("arm", cube([1.975, -0.025, -0.025], [2.025, 0.025, 0.025])),
            (
                "decoy",
                cube([2.029, -0.025, -0.025], [2.079, 0.025, 0.025]),
            ),
            ("fixed", small_rotating_target(18.0)),
        ],
        &format!(
            r#"{{"static":["fixed","decoy"],"motion":[{{"id":"arm","range_deg":{range},"step_deg":10,"drivers":[{{"part":"arm","type":"rotary","axis":[0,0,1]}}]}}]}}"#
        ),
    )
}

#[test]
fn h4_refinement_window_reaches_two_steps_past_the_worst_sample() {
    let outcome = h4_refine("[0,40]");
    assert_eq!(outcome.verdict, Verdict::Fail, "{outcome:?}");
}

#[test]
fn h4_refinement_window_is_sized_by_the_range_width_not_its_ends() {
    let outcome = h4_refine("[-40,40]");
    assert_eq!(outcome.verdict, Verdict::Fail, "{outcome:?}");
}

fn h4_square(range: &str, square: Mesh) -> Outcome {
    h4_run(
        &[
            ("square", square),
            ("block", cube([1.2, -0.2, -1.0], [2.0, 0.2, 1.0])),
        ],
        &format!(
            r#"{{"static":["block"],"motion":[{{"id":"square","range_deg":{range},"step_deg":2,"drivers":[{{"part":"square","type":"revolute","axis":[0,0,1],"teeth":4}}]}}]}}"#
        ),
    )
}

#[test]
fn h4_range_shorter_than_a_tooth_pitch_is_not_widened_from_zero() {
    // Corners reach the block from t = 13.1 deg on; [0, 10] is clear by 0.04 mm.
    let outcome = h4_square("[0,10]", cube([-1.0; 3], [1.0; 3]));
    let text = format!("{outcome:?}");
    assert!(outcome.verdict.is_pass(), "{text}");
    assert!(!text.contains("gear periodicity"), "{text}");
}

#[test]
fn h4_range_shorter_than_a_tooth_pitch_is_not_widened_from_a_full_turn() {
    let outcome = h4_square("[360,370]", cube([-1.0; 3], [1.0; 3]));
    let text = format!("{outcome:?}");
    assert!(outcome.verdict.is_pass(), "{text}");
    assert!(!text.contains("gear periodicity"), "{text}");
}

#[test]
fn h4_gear_shortcut_records_the_swept_period() {
    let outcome = h4_square("[0,360]", cube([-1.0; 3], [1.0; 3]));
    let records = outcome.json.as_ref().unwrap()["records"]
        .as_array()
        .unwrap();
    assert_eq!(
        records[0]["resolve"]["swept_deg"],
        json!([0.0, 90.0]),
        "{records:?}"
    );
}

#[test]
fn h4_slightly_asymmetric_gear_gets_no_shortcut() {
    // 2.000 x 2.002 mm: one tooth pitch on, the part is 0.001 mm off itself.
    let outcome = h4_square("[0,360]", cube([-1.0, -1.001, -1.0], [1.0, 1.001, 1.0]));
    let text = format!("{outcome:?}");
    assert_eq!(outcome.verdict, Verdict::Fail, "{text}");
    assert!(text.contains("gear periodicity refused"), "{text}");
}

fn h4_two_toothed_drivers(second_axis: &str) -> Outcome {
    h4_run(
        &[
            ("square", cube([-1.0; 3], [1.0; 3])),
            ("block", cube([1.2, -0.2, -1.0], [2.0, 0.2, 1.0])),
        ],
        &format!(
            r#"{{"static":["block"],"motion":[{{"id":"square","range_deg":[0,360],"step_deg":2,"drivers":[{{"part":"square","type":"revolute","axis":[0,0,1],"teeth":4}},{{"part":"square","type":"revolute","axis":{second_axis},"teeth":4}}]}}]}}"#
        ),
    )
}

#[test]
fn two_toothed_drivers_of_one_part_about_different_axes_get_no_period_shortcut() {
    let text = format!("{:?}", h4_two_toothed_drivers("[1,0,0]"));
    assert!(!text.contains("gear periodicity: sweeping"), "{text}");
    assert!(
        text.contains(
            "gear periodicity refused: a part has two revolute drivers about different axes"
        ),
        "{text}"
    );
}

#[test]
fn two_toothed_drivers_of_one_part_about_one_axis_keep_the_period_shortcut() {
    // Same line, opposite sense: the rotations commute, so the shortcut still holds.
    let text = format!("{:?}", h4_two_toothed_drivers("[0,0,-1]"));
    assert!(
        text.contains("gear periodicity: sweeping 90.000deg"),
        "{text}"
    );
    assert!(!text.contains("different axes"), "{text}");
}

fn h4_stops(range: &str, stops: &str) -> Outcome {
    h4_run(
        &[
            ("m", cube([0.0; 3], [1.0; 3])),
            ("s", cube([12.5, 0.0, 0.0], [13.5, 1.0, 1.0])),
        ],
        &format!(
            r#"{{"static":["s"],"motion":[{{"id":"slide","range_deg":{range},"step_deg":1{stops},"drivers":[{{"part":"m","type":"prismatic","axis":[1,0,0]}}]}}]}}"#
        ),
    )
}

#[test]
fn h4_stops_with_empty_ends_is_usage() {
    let outcome = h4_stops("[0,10]", r#","stops":{"ends":[],"within_deg":3}"#);
    assert!(matches!(outcome.verdict, Verdict::Usage(_)), "{outcome:?}");
}

#[test]
fn h4_stops_without_ends_is_usage() {
    let outcome = h4_stops("[0,10]", r#","stops":{"within_deg":3}"#);
    assert!(matches!(outcome.verdict, Verdict::Usage(_)), "{outcome:?}");
}

#[test]
fn h4_stops_with_zero_within_is_usage() {
    let outcome = h4_stops("[0,10]", r#","stops":{"ends":["high"],"within_deg":0}"#);
    assert!(matches!(outcome.verdict, Verdict::Usage(_)), "{outcome:?}");
}

#[test]
fn h4_a_range_far_from_zero_is_not_a_step_count_error() {
    let outcome = h4_stops("[1000000,1000001]", "");
    assert!(outcome.verdict.is_pass(), "{outcome:?}");
}

// Job 221 (audit fable-03, F-04): motion-sweep measures depth with the same
// `collisions::bounded_depth_geometry`. At a pose where a 0.4 mm fin sits 12 mm deep in the block,
// the overlap's thinnest dimension (0.400 mm) is not the penetration; a `[0, 0.4]` window must
// fail there. slab04 (a real 0.4 mm face overlap) keeps today's depth and passes.
#[allow(dead_code)]
#[path = "../../tests/support/buried_fin_meshes.rs"]
mod buried_fin_meshes;

const BURIED_FIN_JOINTS: &str = r#"{"static":["a"],"contacts":[{"pair":["a","b"],"joint_type":"press_fit","expected_interference_mm":[0,0.4],"derivation":"audit 03: snap bead 0.4 mm radial interference"}],"motion":[{"id":"arm","range_deg":[0,0],"step_deg":1,"drivers":[{"part":"b","type":"revolute","axis":[0,0,1]}]}]}"#;

#[test]
fn buried_fin_pose_fails_a_0_4_mm_press_fit_window() {
    let outcome = h4_run(
        &[
            ("a", buried_fin_meshes::cuboid([0.0; 3], [20.0; 3])),
            ("b", buried_fin_meshes::fin_part(9.8, 10.2)),
        ],
        BURIED_FIN_JOINTS,
    );
    assert_eq!(outcome.verdict, Verdict::Fail, "{outcome:?}");
}

#[test]
fn slab04_face_overlap_pose_passes_a_0_4_mm_press_fit_window() {
    let outcome = h4_run(
        &[
            ("a", buried_fin_meshes::cuboid([0.0; 3], [20.0; 3])),
            (
                "b",
                buried_fin_meshes::cuboid([19.6, 0.0, 0.0], [39.6, 20.0, 20.0]),
            ),
        ],
        BURIED_FIN_JOINTS,
    );
    assert!(outcome.verdict.is_pass(), "{outcome:?}");
}

/// Brute force: inside random cells no vertex moves farther from its place at the cell's middle than the bound allows.
/// The second revolute swings the part 200 mm away from the first one's axis, where a bound from the rest pose fails.
#[test]
fn combined_pair_speeds_cover_measured_movement_of_nested_motions() {
    let parts = [
        prepared_part("a.stl", cube([-0.5; 3], [0.5; 3])),
        prepared_part("b.stl", cube([300.0; 3], [301.0; 3])),
    ];
    let motion_parts = vec![
        vec![(json!({"type":"revolute","axis":[0,0,1]}), 0)],
        vec![(json!({"type":"prismatic","axis":[0,1,0],"ratio":2.0}), 0)],
        vec![(
            json!({"type":"revolute","axis":[0,0,1],"origin":[100,0,0]}),
            0,
        )],
    ];
    let ranges = [(0.0, 90.0), (-5.0, 20.0), (0.0, 180.0)];
    let pair = Pair {
        a: 0,
        b: 1,
        allow: None,
        required: 0.0,
        declared_joint_type: None,
        declared_window: None,
    };
    let speeds = combined_pair_speeds(&pair, &parts, &motion_parts, &ranges).unwrap();
    assert!(speeds[0] > 200f64.to_radians(), "{speeds:?}");
    let place = |values: &[f64]| -> Vec<_> {
        let pose = combined_transforms(&motion_parts, values).unwrap()[&0];
        parts[0]
            .mesh
            .vertices
            .iter()
            .map(|v| pose.transform_point(scad_mesh::query::QueryVector::new(v[0], v[1], v[2])))
            .collect()
    };
    let mut tightest: f64 = 0.0;
    for n in 0..12 * 12 * 12 {
        let cell = [n % 12, n / 12 % 12, n / 144];
        let half: [f64; 3] = std::array::from_fn(|i| (ranges[i].1 - ranges[i].0) / 24.0);
        let middle: [f64; 3] =
            std::array::from_fn(|i| ranges[i].0 + half[i] * f64::from(2 * cell[i] + 1));
        let bound: f64 = speeds
            .iter()
            .zip(half)
            .map(|(speed, half)| speed * half)
            .sum();
        let start = place(&middle);
        for corner in 0..8 {
            let end: [f64; 3] = std::array::from_fn(|i| {
                middle[i]
                    + if corner >> i & 1 == 1 {
                        half[i]
                    } else {
                        -half[i]
                    }
            });
            for (from, to) in start.iter().zip(place(&end)) {
                let moved = (to - *from).length();
                assert!(moved <= bound, "moved {moved} > bound {bound} at {end:?}");
                tightest = tightest.max(moved / bound);
            }
        }
    }
    assert!(tightest > 0.3, "the bound is uselessly wide: {tightest}");
}

/// A carriage and the tool on it share the first motion; only the second one moves them against each other.
#[test]
fn combined_pair_speeds_ignore_a_shared_carriage() {
    let parts = [
        prepared_part("a.stl", cube([0.0; 3], [1.0; 3])),
        prepared_part("b.stl", cube([0.0, 0.0, 5.0], [1.0, 1.0, 6.0])),
    ];
    let slide = |id: &str, axis: [i32; 3]| json!({"type":"prismatic","axis":axis,"_driver_id":id});
    let motion_parts = vec![
        vec![(slide("0.0", [1, 0, 0]), 0), (slide("0.0", [1, 0, 0]), 1)],
        vec![(slide("1.0", [0, 1, 0]), 1)],
    ];
    let pair = Pair {
        a: 0,
        b: 1,
        allow: None,
        required: 0.0,
        declared_joint_type: None,
        declared_window: None,
    };
    let speeds =
        combined_pair_speeds(&pair, &parts, &motion_parts, &[(0.0, 50.0), (0.0, 50.0)]).unwrap();
    assert_eq!(speeds, [0.0, 1.0]);
}
