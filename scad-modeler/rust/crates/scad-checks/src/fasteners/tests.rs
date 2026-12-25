use super::*;

#[test]
fn untraceable_fastener_results_use_inconclusive_exit_five() {
    for reason in ["fasteners-untraceable", "fasteners-tool-access-unknown"] {
        assert_eq!(EXIT_MAP.code_for(&Verdict::Inconclusive(reason.into())), 5);
    }
    assert_eq!(EXIT_MAP.code_for(&Verdict::Fail), 3);
}
use serde_json::json;

#[test]
fn plastic_engagement_warning_matches_reference_wording() {
    let fastener = json!({
        "name": "M5", "start": [0,0,0], "axis": [0,0,-1],
        "d": 5, "length": 6, "head_d": 8, "head_h": 2,
        "into": "part", "thread_from": 0
    });
    let target = positioned("part", cube([-10., -10., -20.], [10., 10., 0.]));
    let (_, warnings) = check_one(&fastener, &[target], &Value::Null);
    assert!(
        warnings.iter().any(|warning| {
            warning
                == "WARN thread engagement 6.0 mm < 1.5 d = 7.5 mm (plastic, ◇ unverified floor)"
        }),
        "{warnings:?}"
    );
}

fn cube(lo: Point, hi: Point) -> Mesh {
    let vertices = vec![
        [lo[0], lo[1], lo[2]],
        [hi[0], lo[1], lo[2]],
        [hi[0], hi[1], lo[2]],
        [lo[0], hi[1], lo[2]],
        [lo[0], lo[1], hi[2]],
        [hi[0], lo[1], hi[2]],
        [hi[0], hi[1], hi[2]],
        [lo[0], hi[1], hi[2]],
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

fn positioned(name: &str, mesh: Mesh) -> (String, std::rc::Rc<Mesh>, Containment) {
    let containment = Containment::new(&mesh).expect("closed fixture mesh");
    (name.into(), std::rc::Rc::new(mesh), containment)
}

#[test]
fn bolt_needs_two_pitches_past_the_nut() {
    let mut bolt = json!({
        "name": "bolt", "start": [0, 0, 0], "axis": [0, 0, 1],
        "d": 6, "pitch": 1, "length": 14, "nut_at": 8, "nut_h": 5
    });
    let (errors, _) = check_one(&bolt, &[], &Value::Null);
    assert!(
        errors
            .iter()
            .any(|error| error.contains("1.0 mm past the nut < 2P"))
    );
    bolt["length"] = json!(15);
    let (errors, _) = check_one(&bolt, &[], &Value::Null);
    assert!(!errors.iter().any(|error| error.contains("past the nut")));
    bolt["nut_h"] = Value::Null;
    assert!(nut_dimensions(&bolt).is_err());
}

#[test]
fn nut_envelope_checks_blockage_seating_and_modeled_nut_self_exclusion() {
    let fastener = json!({
        "name": "M10 seat", "start": [0,0,10], "axis": [0,0,-1],
        "d": 10, "length": 40, "head_d": 16, "nut_at": 20, "nut_h": 8
    });
    let seat = positioned("seat", cube([-12., -12., -9.97], [12., 12., -9.93]));
    let embedded = positioned("block", cube([5., -2., -14.], [7., 2., -13.]));
    let errors = check_nut(
        &fastener,
        &[seat, embedded],
        [0., 0., 10.],
        [0., 0., -1.],
        10.,
        16.,
        20.,
        8.,
    );
    assert!(
        errors
            .iter()
            .any(|e| e.contains("nut overlaps part material")
                && e.contains("block")
                && e.contains("mm³")),
        "{errors:?}"
    );
    assert!(
        !errors.iter().any(|e| e.contains("seats on nothing")),
        "{errors:?}"
    );

    let floating = positioned("seat", cube([-12., -12., -8.], [12., 12., -7.]));
    let errors = check_nut(
        &fastener,
        &[floating],
        [0., 0., 10.],
        [0., 0., -1.],
        10.,
        16.,
        20.,
        8.,
    );
    assert!(
        errors.iter().any(|e| e.contains("nut has no seat")),
        "{errors:?}"
    );

    let modeled = positioned("hex_nut", cube([-7., -7., -18.], [7., 7., -10.]));
    let missing_ref_seat = positioned("seat", cube([-12., -12., -9.97], [12., 12., -9.93]));
    let errors = check_nut(
        &json!({"nut_part":"absent"}),
        &[missing_ref_seat],
        [0., 0., 10.],
        [0., 0., -1.],
        10.,
        16.,
        20.,
        8.,
    );
    assert!(
        errors
            .iter()
            .any(|e| e.contains("matches no positioned STL")),
        "{errors:?}"
    );
    let modeled_seat = positioned("seat", cube([-12., -12., -9.97], [12., 12., -9.93]));
    let errors = check_nut(
        &json!({"nut_part":"HEX_NUT"}),
        &[modeled_seat, modeled],
        [0., 0., 10.],
        [0., 0., -1.],
        10.,
        16.,
        20.,
        8.,
    );
    assert!(
        errors.is_empty(),
        "modeled nut is not checked against itself: {errors:?}"
    );
    assert!(
        !errors.iter().any(|e| e.contains("nut blocked")),
        "modeled nut must not collide with itself: {errors:?}"
    );
    assert!(
        !errors.iter().any(|e| e.contains("seats on nothing")),
        "seat part must be detected with modeled nut excluded: {errors:?}"
    );
}

#[test]
fn iso_4032_m10_16_3_mm_space_fits_but_din_934_default_does_not() {
    // Walls leave 16.3 mm across flats around the nut. The generated nut prism clears
    // with ISO 4032's sourced 16 mm AF and intersects with DIN 934's sourced 17 mm AF.
    let fastener = json!({"d":10, "nut_at":20, "nut_h":8});
    let seat = positioned("seat", cube([-8.15, -8.15, -10.0], [8.15, 8.15, -9.8]));
    let wall_a = positioned("wall_a", cube([8.2, -10., -18.], [8.4, 10., -10.]));
    let wall_b = positioned("wall_b", cube([-8.4, -10., -18.], [-8.2, 10., -10.]));
    let meshes = [seat, wall_a, wall_b];
    let check = |standard: Option<&str>| {
        let mut f = fastener.clone();
        if let Some(standard) = standard {
            f["nut_standard"] = json!(standard);
        }
        check_nut(&f, &meshes, [0., 0., 10.], [0., 0., -1.], 10., 16., 20., 8.)
    };
    assert!(
        !check(Some("ISO 4032"))
            .iter()
            .any(|error| error.contains("nut overlaps part material"))
    );
    assert!(
        check(None)
            .iter()
            .any(|error| error.contains("nut overlaps part material"))
    );
}

#[test]
fn nut_size_missing_from_chosen_table_uses_the_other_sourced_table_then_1_8_d() {
    let warning = |d: f64, standard: &str| {
        let fastener = json!({"name":"n", "d":d, "nut_standard":standard, "nut_at":4, "nut_h":4.7});
        check_one(&fastener, &[], &Value::Null).1
    };
    // M4 is only in DIN 934, M20 only in ISO 4032 (Bossard BN 116 / BN 1983); before review M20 became 1.8*d = 36 mm.
    assert_eq!(
        nut_af(4.0, "ISO 4032"),
        nut_catalog_af(4.0, "DIN 934").unwrap()
    );
    assert_eq!(nut_af(20.0, "DIN 934"), 30.0);
    assert!(
        warning(20.0, "DIN 934")
            .iter()
            .any(|w| w == "nut AF for M20 not in DIN 934 table, using ISO 4032 (30 mm)")
    );
    assert!(
        warning(4.0, "ISO 4032")
            .iter()
            .any(|w| w.starts_with("nut AF for M4 not in ISO 4032 table, using DIN 934"))
    );
    // in neither table: the explicit guess stays, with its warning
    assert_eq!(nut_af(22.0, "DIN 934"), 1.8 * 22.0);
    assert!(
        warning(22.0, "ISO 4032")
            .iter()
            .any(|w| w == "nut AF not in ISO 4032 table, assumed 1.8*d")
    );
    // in the chosen table: no warning
    assert!(
        !warning(8.0, "ISO 4032")
            .iter()
            .any(|w| w.contains("nut AF"))
    );
}

#[test]
fn nut_standard_accepts_only_the_two_catalog_options() {
    assert!(fastener_numbers(&json!({"nut_standard":"DIN 934"})).is_ok());
    assert!(fastener_numbers(&json!({"nut_standard":"ISO 4032"})).is_ok());
    assert!(fastener_numbers(&json!({"nut_standard":"ISO 9999"})).is_err());
}

#[test]
fn m24_iso_4762_requires_explicit_tool_diameter() {
    let fastener = json!({
        "start": [0,0,0], "axis": [0,0,-1], "d": 24, "length": 40,
        "head_d": 36, "head_h": 16.8, "drive_type": "hex_key"
    });
    assert!(
        tool_access(&fastener, &[])
            .unwrap_err()
            .contains("no ISO 4762 hex key size for d=24 mm")
    );
}

#[test]
fn nut_inside_part_material_fails_with_part_and_measurements() {
    let fastener = json!({"name":"M10 bolt", "d":10, "nut_d":17, "nut_at":20, "nut_h":8});
    let part = positioned("housing", cube([-12., -12., -15.], [12., 12., -8.]));
    let errors = check_nut(
        &fastener,
        &[part],
        [0., 0., 10.],
        [0., 0., -1.],
        10.,
        16.,
        20.,
        8.,
    );
    assert!(
        errors
            .iter()
            .any(|e| e.contains("housing") && e.contains("overlap") && e.contains("mm³")),
        "{errors:?}"
    );
}

#[test]
fn nut_without_half_bearing_area_fails_but_supported_pocket_passes() {
    let fastener = json!({"name":"M10 bolt", "d":10, "nut_d":17, "nut_at":20, "nut_h":8});
    // A narrow post touches the bearing plane but supports less than half its area.
    let post = positioned("post", cube([-2., -2., -10.05], [2., 2., -9.95]));
    let errors = check_nut(
        &fastener,
        &[post],
        [0., 0., 10.],
        [0., 0., -1.],
        10.,
        16.,
        20.,
        8.,
    );
    assert!(
        errors
            .iter()
            .any(|e| e.contains("nut has no seat") && e.contains("post") && e.contains("50%")),
        "{errors:?}"
    );

    // Material below the bearing face supports the whole nut; the nut volume itself is clear.
    let seat = positioned("seat", cube([-12., -12., -10.0], [12., 12., -9.8]));
    let errors = check_nut(
        &fastener,
        &[seat],
        [0., 0., 10.],
        [0., 0., -1.],
        10.,
        16.,
        20.,
        8.,
    );
    assert!(
        !errors
            .iter()
            .any(|e| e.contains("nut has no seat") || e.contains("nut overlaps")),
        "{errors:?}"
    );
}

#[test]
fn scalar_geometry_and_legacy_repr_helpers_keep_signs_and_boundaries() {
    assert_eq!(sub([5., -2., 7.], [3., 4., -1.]), [2., -6., 8.]);
    assert_eq!(
        python_repr(&json!([null, true, "a'b", 2])),
        "[None, True, 'a\\'b', 2]"
    );
    assert!((seg_dist([0., 0., 0.], [1., 0., 0.], [2., 1., 0.], [2., -1., 0.]) - 1.).abs() < 1e-12);
    assert!(
        (seg_dist([0., 0., 0.], [1., 0., 0.], [2., 2., 0.], [2., 1., 0.]) - 2f64.sqrt()).abs()
            < 1e-12
    );
    // A point segment against a non-degenerate segment exercises the first
    // projection branch; the closest point is the segment endpoint at x=1.
    assert!((seg_dist([1., 1., 0.], [1., 1., 0.], [0., 0., 0.], [2., 0., 0.]) - 1.).abs() < 1e-12);
    // The symmetric branch clamps a projection before the first endpoint.
    assert!(
        (seg_dist([0., 0., 0.], [1., 0., 0.], [2., 1., 0.], [2., 1., 0.]) - 2f64.sqrt()).abs()
            < 1e-12
    );
}

#[test]
fn nut_dimensions_reject_equal_diameter_and_accept_valid_larger_nut() {
    let valid = json!({"name":"M5", "d":5, "nut_d":8, "nut_at":2, "nut_h":2});
    assert!(nut_dimensions(&valid).is_ok());
    let invalid = json!({"name":"M5", "d":5, "nut_d":5, "nut_at":2, "nut_h":2});
    assert!(nut_dimensions(&invalid).is_err());
}

#[test]
fn segment_distance_clamps_projection_using_squared_segment_length() {
    // The second segment projects before the start of the first; the nearest
    // point is therefore the first segment's start, regardless of its length.
    let distance = seg_dist([0., 0., 0.], [2., 0., 0.], [-1., 3., 0.], [-1., 4., 0.]);
    assert!((distance - 10f64.sqrt()).abs() < 1e-12);
}

#[test]
fn nut_bearing_annulus_uses_actual_radial_span() {
    let fastener = json!({"name":"M10", "d":10, "nut_d":17, "nut_at":20, "nut_h":8});
    let narrow_seat = positioned("seat", cube([-5.8, -5.8, -10.05], [5.8, 5.8, -9.95]));
    let errors = check_nut(
        &fastener,
        &[narrow_seat],
        [0., 0., 10.],
        [0., 0., -1.],
        10.,
        17.,
        20.,
        8.,
    );
    assert!(
        errors.iter().any(|e| e.contains("nut has no seat")),
        "{errors:?}"
    );
}

#[test]
fn mount_count_uses_half_diameter_plus_clearance_margin() {
    let fastener =
        json!({"name":"s", "start":[0,0,0], "axis":[0,0,1], "d":2, "length":2, "into":"host"});
    let narrow = positioned("part", cube([1.6, -0.1, 0.3], [1.8, 0.1, 1.7]));
    assert_eq!(
        mount_count(&json!({"part":"part", "on":"host"}), &[fastener], &[narrow]),
        Some(1)
    );
    let elsewhere =
        json!({"name":"s", "start":[10,10,0], "axis":[0,0,1], "d":2, "length":2, "into":"host"});
    let narrow = positioned("part", cube([1.6, -0.1, 0.3], [1.8, 0.1, 1.7]));
    assert_eq!(
        mount_count(
            &json!({"part":"part", "on":"host"}),
            &[elsewhere],
            &[narrow]
        ),
        Some(0)
    );
}

#[test]
fn crossing_margin_is_strict_and_inclusive_of_only_subthreshold_gaps() {
    let make = |name: &str, y: f64| json!({"name":name, "start":[0, y, 0], "axis":[1,0,0], "d":1, "length":10});
    let just_inside = vec![make("a", 0.), make("b", 1.8 + CROSS_MARGIN - 1e-6)];
    let just_outside = vec![make("a", 0.), make("b", 1.8 + CROSS_MARGIN + 1e-6)];
    assert_eq!(crossings(&just_inside).0.len(), 1);
    assert!(crossings(&just_outside).0.is_empty());
}

#[test]
fn crossing_verdict_count_includes_pairs_that_do_not_cross() {
    let fs = vec![
        json!({"name":"a", "start":[0,0,0], "axis":[1,0,0], "d":1, "length":10}),
        json!({"name":"b", "start":[100,0,0], "axis":[1,0,0], "d":1, "length":10}),
        json!({"name":"c", "start":[200,0,0], "axis":[1,0,0], "d":1, "length":10}),
    ];
    assert_eq!(crossings(&fs).1, 3);
}

/// One 3 mm screw down the Z axis through a lid (hole r 1.85, z -3..0) into a base
/// (pilot r 1.15). Each rule fails on its own defect and passes once the defect is fixed.
#[test]
fn screw_rules_each_fail_on_their_defect_and_pass_when_fixed() {
    let plate = |name: &str, hole: f64, bottom: f64, top: f64| {
        positioned(
            name,
            revolved(
                &[(15., bottom), (15., top), (hole, top), (hole, bottom)],
                64,
            ),
        )
    };
    let lid = || plate("lid", 1.85, -3., 0.);
    let base = || plate("base", 1.15, -12., -3.);
    let screw = |extra: Value| {
        let mut f = json!({"name": "s", "start": [0, 0, 0], "axis": [0, 0, -1],
                "d": 3, "head_d": 6, "head_h": 2, "length": 10});
        for (k, v) in extra.as_object().unwrap() {
            f[k] = v.clone();
        }
        f
    };
    let errors = |f: Value,
                  meshes: &[(String, std::rc::Rc<Mesh>, Containment)],
                  inserts: &Value| { check_one(&f, meshes, inserts).0 };
    let fails = |errs: Vec<String>, needle: &str| {
        assert!(
            errs.iter().any(|e| e.contains(needle)),
            "want {needle:?}: {errs:?}"
        );
    };
    let none = Value::Null;
    // position_tol on a through bolt (no thread): F + T over the whole length
    let through = |tol: f64| screw(json!({"length": 3, "position_tol": tol}));
    assert_eq!(errors(through(0.6), &[lid()], &none), Vec::<String>::new());
    fails(
        errors(through(0.8), &[lid()], &none),
        "clearance hole under F + T = 3.800",
    );
    // position_tol on a screw into a part: F + 2T over the clearance hole
    let fixed = |tol: f64| screw(json!({"into": "base", "thread_from": 3, "position_tol": tol}));
    assert_eq!(
        errors(fixed(0.3), &[lid(), base()], &none),
        Vec::<String>::new()
    );
    fails(
        errors(fixed(0.4), &[lid(), base()], &none),
        "clearance hole under F + 2T = 3.800",
    );
    // the tip meets a floor under a short pilot
    let short = || plate("base", 1.15, -8., -3.);
    let floor = || positioned("floor", cuboid([-15., -15., -12.], [15., 15., -8.]));
    let tapped = |length: f64| screw(json!({"into": "base", "thread_from": 3, "length": length}));
    assert_eq!(
        errors(tapped(5.), &[lid(), short(), floor()], &none),
        Vec::<String>::new()
    );
    fails(
        errors(tapped(10.), &[lid(), short(), floor()], &none),
        "screw bottoms out",
    );
    // nothing under the head, unless declared external; nothing around the shank
    let raised = screw(json!({"start": [0, 0, 1], "length": 4}));
    fails(
        errors(raised.clone(), &[lid()], &none),
        "head seats on nothing",
    );
    let mut external = raised;
    external["seat_external"] = json!("interface screw");
    assert!(
        !errors(external, &[lid()], &none)
            .iter()
            .any(|e| e.contains("seats on nothing"))
    );
    fails(
        errors(through(0.), &[], &none),
        "shank passes through no part",
    );
    // a heat-set insert longer than the screw reaches
    let inserts = json!({"M3x4": {"L": 4}});
    let insert = |length: f64| screw(json!({"insert": "M3x4", "thread_from": 3, "length": length}));
    assert_eq!(
        errors(insert(7.5), &[lid(), base()], &inserts),
        Vec::<String>::new()
    );
    fails(
        errors(insert(5.), &[lid(), base()], &inserts),
        "< insert length 4 mm",
    );
    // aluminium needs 2 d of thread
    let alu = |length: f64| {
        screw(
            json!({"into": "base", "thread_from": 3, "length": length, "into_material": "aluminium"}),
        )
    };
    assert_eq!(
        errors(alu(9.5), &[lid(), base()], &none),
        Vec::<String>::new()
    );
    fails(
        errors(alu(7.), &[lid(), base()], &none),
        "< 2 d = 6.0 mm (aluminium",
    );
}

#[test]
fn nut_dimensions_reject_negative_or_flat_nuts_and_empty_nut_part() {
    let nut = |extra: Value| {
        let mut f = json!({"name": "n", "d": 3, "nut_d": 5.5, "nut_at": 2, "nut_h": 2.4});
        for (k, v) in extra.as_object().unwrap() {
            f[k] = v.clone();
        }
        nut_dimensions(&f)
    };
    assert_eq!(nut(json!({"nut_at": 0})), Ok(Some((0., 2.4))));
    assert_eq!(nut(json!({"nut_part": "hex"})), Ok(Some((2., 2.4))));
    for bad in [
        json!({"nut_at": -1}),
        json!({"nut_h": 0}),
        json!({"nut_h": -1}),
        json!({"d": 0}),
        json!({"d": -3}),
        json!({"nut_part": ""}),
        json!({"nut_part": 7}),
    ] {
        assert!(nut(bad.clone()).is_err(), "{bad}");
    }
}

#[allow(clippy::cast_possible_truncation)]
/// Watertight solid of revolution about Z from a closed chain of (radius, z) rings.
fn revolved(profile: &[(f64, f64)], facets: usize) -> Mesh {
    let mut vertices = Vec::new();
    for &(radius, z) in profile {
        for index in 0..facets {
            let angle = std::f64::consts::TAU * index as f64 / facets as f64;
            vertices.push([radius * angle.cos(), radius * angle.sin(), z]);
        }
    }
    let mut faces = Vec::new();
    for ring in 0..profile.len() {
        let next_ring = (ring + 1) % profile.len();
        for index in 0..facets {
            let next = (index + 1) % facets;
            let a = (ring * facets + index) as u32;
            let b = (ring * facets + next) as u32;
            let c = (next_ring * facets + index) as u32;
            let d = (next_ring * facets + next) as u32;
            faces.extend([[a, b, d], [a, d, c]]);
        }
    }
    Mesh { vertices, faces }
}

/// Closed axis-aligned box from `lo` to `hi`, outward winding.
fn cuboid(lo: [f64; 3], hi: [f64; 3]) -> Mesh {
    let v =
        |x: usize, y: usize, z: usize| [[lo[0], hi[0]][x], [lo[1], hi[1]][y], [lo[2], hi[2]][z]];
    Mesh {
        vertices: vec![
            v(0, 0, 0),
            v(1, 0, 0),
            v(1, 1, 0),
            v(0, 1, 0),
            v(0, 0, 1),
            v(1, 0, 1),
            v(1, 1, 1),
            v(0, 1, 1),
        ],
        faces: vec![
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
        ],
    }
}

/// A 3 mm bracket plate on top of a round frame (z 0..10) that has a 4 mm hole through its axis.
fn mount_project(fasteners: &serde_json::Value) -> (PathBuf, Outcome) {
    let mut frame = revolved(&[(20.0, 0.0), (20.0, 10.0), (2.0, 10.0), (2.0, 0.0)], 64);
    // off the origin, so a hole is found by its extent, not by its coordinates
    for v in &mut frame.vertices {
        v[0] += 15.0;
        v[1] += 15.0;
    }
    let bracket = cuboid([7.0, 7.0, 10.0], [23.0, 23.0, 13.0]);
    mount_project_with(frame, bracket, fasteners)
}

fn mount_project_with(
    frame: Mesh,
    bracket: Mesh,
    fasteners: &serde_json::Value,
) -> (PathBuf, Outcome) {
    static SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let dir = std::env::temp_dir().join(format!(
        "scad-fasteners-mount-{}-{}",
        std::process::id(),
        SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    ));
    fs::create_dir_all(&dir).unwrap();
    let mut stls = Vec::new();
    for (name, mesh) in [("frame", frame), ("bracket", bracket)] {
        let path = dir.join(format!("{name}.stl"));
        scad_mesh::write_stl(&mut fs::File::create(&path).unwrap(), &mesh).unwrap();
        stls.push(path);
    }
    fs::write(dir.join("fasteners.json"), fasteners.to_string()).unwrap();
    let out = run(&dir, Path::new("fasteners.json"), &stls);
    (dir, out)
}

#[test]
fn case_only_duplicate_host_stls_are_an_ambiguous_usage_error() {
    // Two directories: a case-insensitive file system cannot hold Frame.stl and frame.stl.
    let dir =
        std::env::temp_dir().join(format!("scad-fasteners-dup-{}", scad_core::unique_suffix()));
    let mut stls = Vec::new();
    for (name, lo) in [("a/Frame", 0.0), ("b/frame", 40.0), ("c/bracket", 80.0)] {
        let path = dir.join(format!("{name}.stl"));
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        let mesh = cuboid([lo, 0.0, 0.0], [lo + 10.0, 10.0, 10.0]);
        scad_mesh::write_stl(&mut fs::File::create(&path).unwrap(), &mesh).unwrap();
        stls.push(path);
    }
    let screw = json!({"name": "s1", "start": [5, 5, 12], "axis": [0, 0, -1], "d": 3, "length": 8, "into": "FRAME"});
    fs::write(
        dir.join("fasteners.json"),
        json!({"fasteners": [screw]}).to_string(),
    )
    .unwrap();
    let out = run(&dir, Path::new("fasteners.json"), &stls);
    let _ = fs::remove_dir_all(dir);
    assert_eq!(EXIT_MAP.code_for(&out.verdict), 4, "{out:?}");
    assert!(out.stderr_lines.join(" ").contains("ambiguous"), "{out:?}");
}

#[test]
fn mount_counts_fasteners_through_the_part_against_its_minimum() {
    let screw = json!({"name": "s1", "start": [20, 20, 13], "axis": [0, 0, -1], "d": 3, "length": 8, "into": "frame"});
    for (min, ok) in [(1, true), (2, false)] {
        let (dir, out) = mount_project(&json!({
            "fasteners": [screw.clone()],
            "mounts": [{"part": "bracket", "on": "frame", "min": min, "covered_ok": [[15, 15, 10]]}]
        }));
        let text = out.lines.join("\n");
        if ok {
            assert!(
                text.contains("OK   mount bracket -> frame: 1 fastener(s)"),
                "{text}"
            );
        } else {
            assert!(
                text.contains("FAIL mount bracket -> frame: 1 fastener(s), need 2"),
                "{text}"
            );
        }
        let _ = fs::remove_dir_all(dir);
    }
}

#[test]
fn a_plate_covering_a_host_hole_fails_the_mount_unless_listed() {
    let screw = json!({"name": "s1", "start": [20, 20, 13], "axis": [0, 0, -1], "d": 3, "length": 8, "into": "frame"});
    let (dir, out) = mount_project(&json!({
        "fasteners": [screw.clone()],
        "mounts": [{"part": "bracket", "on": "frame", "min": 0}]
    }));
    let text = out.lines.join("\n");
    assert!(matches!(out.verdict, Verdict::Fail), "{out:?}");
    assert!(
        text.contains("covers host hole at (15.0, 15.0, 10.0)"),
        "{text}"
    );
    assert!(text.contains("mounts 0/1 OK"), "{text}");
    let _ = fs::remove_dir_all(dir);
    let (dir, out) = mount_project(&json!({
        "fasteners": [screw.clone()],
        "mounts": [{"part": "bracket", "on": "frame", "min": 0, "covered_ok": [[15, 15, 10]]}]
    }));
    let text = out.lines.join("\n");
    assert!(!text.contains("covers host hole"), "{text}");
    assert!(text.contains("mounts 1/1 OK"), "{text}");
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn a_small_host_hole_under_a_large_plate_is_still_found() {
    // A 2 mm hole under a 200 mm plate gets fewer than 3 of the 20 000 even surface samples, so
    // the contact plane must come from the touching samples, not the ones over the hole.
    let mut frame = revolved(&[(150.0, 0.0), (150.0, 10.0), (1.0, 10.0), (1.0, 0.0)], 64);
    for v in &mut frame.vertices {
        v[0] += 100.0;
        v[1] += 100.0;
    }
    let plate = cuboid([0.0, 0.0, 10.0], [200.0, 200.0, 13.0]);
    let screw = json!({"name": "s1", "start": [150, 150, 13], "axis": [0, 0, -1], "d": 3, "length": 8, "into": "frame"});
    let (dir, out) = mount_project_with(
        frame,
        plate,
        &json!({"fasteners": [screw], "mounts": [{"part": "bracket", "on": "frame", "min": 0}]}),
    );
    let text = out.lines.join("\n");
    let _ = fs::remove_dir_all(dir);
    assert_eq!(text.matches("covers host hole at (").count(), 1, "{text}");
    assert!(matches!(out.verdict, Verdict::Fail), "{out:?}");
}

#[test]
fn a_raised_step_beside_a_covered_hole_does_not_hide_it() {
    // The plate's underside steps up 0.5 mm just past the hole. Only faces in the contact plane
    // may be sampled: the step face is parallel, so taking it too merges the hole into one
    // 100 mm candidate group, which is then dropped as too large.
    let mut frame = revolved(&[(150.0, 0.0), (150.0, 10.0), (1.0, 10.0), (1.0, 0.0)], 64);
    for v in &mut frame.vertices {
        v[0] += 100.0;
        v[1] += 100.0;
    }
    let mut plate = cuboid([0.0, 0.0, 10.0], [101.05, 200.0, 13.0]);
    let step = cuboid([101.1, 0.0, 10.5], [200.0, 200.0, 13.0]);
    let base = u32::try_from(plate.vertices.len()).expect("fixture mesh fits STL indices");
    plate.vertices.extend(step.vertices);
    plate
        .faces
        .extend(step.faces.iter().map(|f| f.map(|i| i + base)));
    let screw = json!({"name": "s1", "start": [50, 150, 13], "axis": [0, 0, -1], "d": 3, "length": 8, "into": "frame"});
    let (dir, out) = mount_project_with(
        frame,
        plate,
        &json!({"fasteners": [screw], "mounts": [{"part": "bracket", "on": "frame", "min": 0}]}),
    );
    let text = out.lines.join("\n");
    let _ = fs::remove_dir_all(dir);
    assert_eq!(text.matches("covers host hole at (").count(), 1, "{text}");
}

#[test]
fn purchased_define_names_must_be_identifiers_and_nut_must_exceed_bolt() {
    let (dir, out) = mount_project(&json!({"fasteners": [], "purchased": {"m3": {"1len": 8}}}));
    assert!(matches!(out.verdict, Verdict::Usage(_)), "{out:?}");
    let _ = fs::remove_dir_all(dir);
    let nut = |nut_d: f64| json!({"name": "n", "d": 3, "nut_d": nut_d, "nut_at": 2, "nut_h": 2.4});
    assert!(nut_dimensions(&nut(2.5)).is_err());
    assert!(nut_dimensions(&nut(3.0)).is_err());
    assert!(nut_dimensions(&nut(5.5)).is_ok());
}

// P66: every fastener and mount result is a SAMPLED Validation Record with hashed inputs.
#[test]
fn fastener_and_mount_results_carry_sampled_records_with_hashed_inputs() {
    let screw = json!({"name": "s1", "start": [20, 20, 13], "axis": [0, 0, -1], "d": 3, "length": 8, "into": "frame", "head_d": 8, "head_h": 2, "drive_type": "hex_key"});
    for (min, mount_ok) in [(1, true), (2, false)] {
        let (dir, out) = mount_project(&json!({
            "fasteners": [screw.clone()],
            "mounts": [{"part": "bracket", "on": "frame", "min": min, "covered_ok": [[15, 15, 10]]}]
        }));
        let records = out.json.as_ref().unwrap()["records"]
            .as_array()
            .unwrap()
            .clone();
        let by_id = |id: &str| {
            records
                .iter()
                .find(|r| r["id"] == id)
                .unwrap_or_else(|| panic!("{id}: {records:#?}"))
                .clone()
        };
        // The record verdict is the checker's own result for that fastener / mount.
        let text = out.lines.join("\n");
        let fastener = by_id("fasteners s1");
        let fastener_ok = text.contains("OK   s1");
        assert_eq!(
            fastener["verdict"],
            if fastener_ok { "PASS" } else { "FAIL" },
            "{text}"
        );
        assert_eq!(fastener["evidence_class"], "SAMPLED");
        let geometry = fastener["derived_from"]["geometry"].as_array().unwrap();
        assert_eq!(geometry.len(), 2, "{fastener:#}");
        assert!(
            geometry
                .iter()
                .all(|g| g["sha256"].as_str().is_some_and(|h| h.len() == 64))
        );
        assert!(fastener["derived_from"]["requirement_source"]["sha256"].is_string());
        let tool = by_id("fasteners tool access s1");
        assert_eq!(tool["verdict"], "PASS", "{text}");
        assert_eq!(tool["evidence_class"], "MEASURED", "{tool:#}");
        assert_eq!(tool["measured"]["unit"], "mm^3");
        assert!(tool["measured"]["uncertainty"].is_object());
        let mount = by_id("fasteners mount bracket -> frame");
        assert_eq!(
            mount["verdict"],
            if mount_ok { "PASS" } else { "FAIL" },
            "{text}"
        );
        let all_pass = records.iter().all(|r| r["verdict"] == "PASS");
        assert_eq!(out.verdict.is_pass(), all_pass, "{out:?}");
        assert!(!mount_ok || all_pass == fastener_ok);
        let _ = fs::remove_dir_all(dir);
    }
}

#[test]
fn missing_drive_is_not_checked_but_explicit_unknown_drive_is_inconclusive() {
    let screw = json!({"name": "s1", "start": [20, 20, 13], "axis": [0, 0, -1], "d": 3, "length": 8, "thread_from": 8, "head_d": 8, "head_h": 2});
    let (dir, unchecked) = mount_project(&json!({"fasteners": [screw]}));
    let text = unchecked.lines.join("\n");
    assert!(
        !matches!(unchecked.verdict, Verdict::Inconclusive(_)),
        "{unchecked:?}"
    );
    assert!(
        text.contains("NOT CHECKED tool access s1: no drive_type"),
        "{text}"
    );
    // The test geometry already fails its shank clearance; a missing drive type must not hide that FAIL.
    assert!(matches!(unchecked.verdict, Verdict::Fail), "{unchecked:?}");
    assert!(
        text.contains("drive_type to hex_key, screwdriver, or wrench"),
        "{text}"
    );
    let _ = fs::remove_dir_all(dir);

    let mut screw = json!({"name": "s1", "start": [20, 20, 13], "axis": [0, 0, -1], "d": 3, "length": 8, "thread_from": 8, "head_d": 8, "head_h": 2});
    screw["drive_type"] = json!("ultrasonic");
    let (dir, unknown) = mount_project(&json!({"fasteners": [screw]}));
    let text = unknown.lines.join("\n");
    // This fixture already fails its legacy pilot check; FAIL retains priority over tool INCONCLUSIVE.
    assert!(matches!(unknown.verdict, Verdict::Fail), "{unknown:?}");
    assert!(
        text.contains("INCONCLUSIVE tool access s1: unknown drive_type"),
        "{text}"
    );
    let tool = unknown.json.as_ref().unwrap()["records"]
        .as_array()
        .unwrap()
        .iter()
        .find(|record| record["id"] == "fasteners tool access s1")
        .unwrap();
    assert_eq!(tool["verdict"], "INCONCLUSIVE");
    let _ = fs::remove_dir_all(dir);
}

// P66: a PASS whose geometry cannot be hashed is not recorded and becomes INCONCLUSIVE;
// a FAIL with the same gap stays a FAIL.
#[test]
fn untraceable_fastener_pass_is_inconclusive_and_fail_stays_fail() {
    let missing = std::env::temp_dir().join(format!(
        "scad-fasteners-missing-{}.stl",
        scad_core::unique_suffix()
    ));
    let spec = Path::new("fasteners.json");
    let mut records = Vec::new();
    let pass = sampled_record(
        "fasteners s1".into(),
        true,
        std::slice::from_ref(&missing),
        spec,
    );
    let message = scad_core::record::push(&pass, &mut records).unwrap_err();
    assert!(message.starts_with("INCONCLUSIVE: fasteners:"), "{message}");
    assert!(records.is_empty());
    let fail = sampled_record("fasteners s1".into(), false, &[missing], spec);
    assert_eq!(scad_core::record::push(&fail, &mut records), Ok(()));
}

#[test]
fn untraceable_fastener_wins_over_another_missing_drive_type() {
    let mut untraceable = vec!["INCONCLUSIVE: fasteners: missing hash".to_owned()];
    let mut lines = Vec::new();
    let verdict = super::finish_verdict(false, false, true, &mut untraceable, &mut lines, 1);
    assert!(
        matches!(verdict, Verdict::Inconclusive(ref reason) if reason == "fasteners-untraceable")
    );
    assert!(lines.iter().any(|line| line.contains("missing hash")));
}

#[test]
fn fastener_records_name_and_hash_the_requirement_and_missing_source_is_inconclusive() {
    let dir = std::env::temp_dir().join(format!(
        "scad-fasteners-source-{}",
        scad_core::unique_suffix()
    ));
    fs::create_dir_all(&dir).unwrap();
    let spec = dir.join("fasteners.json");
    let stl = dir.join("part.stl");
    fs::write(&spec, b"[]").unwrap();
    fs::write(&stl, b"mesh").unwrap();
    let record = sampled_record(
        "fasteners s1".into(),
        true,
        std::slice::from_ref(&stl),
        &spec,
    );
    let mut values = Vec::new();
    scad_core::record::push(&record, &mut values).unwrap();
    assert_eq!(
        values[0]["derived_from"]["requirement_source"]["name"],
        spec.display().to_string()
    );
    assert_eq!(
        values[0]["derived_from"]["requirement_source"]["sha256"]
            .as_str()
            .map(str::len),
        Some(64)
    );

    fs::remove_file(&spec).unwrap();
    for passed in [true, false] {
        let unsourced = sampled_record(
            "fasteners s1".into(),
            passed,
            std::slice::from_ref(&stl),
            &spec,
        );
        let mut records = Vec::new();
        scad_core::record::push(&unsourced, &mut records).unwrap();
        assert_eq!(
            records[0]["verdict"],
            if passed { "INCONCLUSIVE" } else { "FAIL" }
        );
    }
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn tool_access_skips_only_the_parts_declared_as_installed_later() {
    let screw = |before: serde_json::Value| {
        json!({"name":"bolt A", "start":[0,0,10], "axis":[0,0,-1], "d":4, "length":15, "head_d":8,
            "head_h":3, "drive_type":"hex_key", "into":"base", "installed_before":before})
    };
    let parts = [
        positioned("base", cube([-10., -10., -9.], [10., 10., 7.])),
        positioned("leg", cube([-10., -10., 14.], [10., 10., 20.])),
        positioned("lid", cube([-10., -10., 23.], [10., 10., 24.])),
    ];
    let blocked = |before| {
        let access = tool_access(&screw(before), &parts).unwrap();
        access.blocked.into_iter().map(|b| b.0).collect::<Vec<_>>()
    };
    assert_eq!(blocked(json!([])), ["leg", "lid"]);
    assert_eq!(blocked(json!(["leg"])), ["lid"]);
    assert!(blocked(json!(["leg", "lid"])).is_empty());
    for (bad, message) in [
        (json!("leg"), "list of part names"),
        (json!(["legg"]), "matches no positioned STL"),
        (json!(["base"]), "threads into"),
    ] {
        let error = tool_access(&screw(bad), &parts).unwrap_err();
        assert!(error.contains(message), "{error}");
    }
}

#[test]
fn tool_access_passes_open_plate_and_names_lid_ten_mm_above_head() {
    let fastener = json!({"name":"bolt A", "start":[0,0,10], "axis":[0,0,-1],
        "d":4, "length":15, "head_d":8, "head_h":3, "drive_type":"hex_key"});
    let plate_mesh = revolved(&[(10., 7.), (10., 10.), (2., 10.), (2., 7.)], 64);
    let plate = positioned("plate", plate_mesh.clone());
    let open = tool_access(&fastener, std::slice::from_ref(&plate)).unwrap();
    assert!(open.blocked.is_empty(), "{open:?}");
    assert_eq!(open.overlap_mm3, 0.0);

    // Head top is z=13; the lid begins at z=23, ten mm above it.
    let lid_mesh = cube([-10., -10., 23.], [10., 10., 24.]);
    let lid = positioned("lid", lid_mesh.clone());
    let blocked = tool_access(&fastener, &[plate, lid]).unwrap();
    assert!(
        blocked
            .blocked
            .iter()
            .any(|(part, distance, _)| { part == "lid" && (*distance - 10.0).abs() < 0.1 }),
        "{blocked:?}"
    );

    let dir = std::env::temp_dir().join(format!(
        "scad-fasteners-tool-{}",
        scad_core::unique_suffix()
    ));
    fs::create_dir_all(&dir).unwrap();
    fs::write(
        dir.join("fasteners.json"),
        json!({"fasteners":[fastener]}).to_string(),
    )
    .unwrap();
    let plate_path = dir.join("plate.stl");
    scad_mesh::write_stl(&mut fs::File::create(&plate_path).unwrap(), &plate_mesh).unwrap();
    let open_run = run(
        &dir,
        Path::new("fasteners.json"),
        std::slice::from_ref(&plate_path),
    );
    assert!(open_run.verdict.is_pass(), "{open_run:?}");
    assert!(
        open_run
            .lines
            .iter()
            .any(|line| line.contains("PASS tool access bolt A")),
        "{open_run:?}"
    );

    let lid_path = dir.join("lid.stl");
    scad_mesh::write_stl(&mut fs::File::create(&lid_path).unwrap(), &lid_mesh).unwrap();
    let blocked_run = run(&dir, Path::new("fasteners.json"), &[plate_path, lid_path]);
    let lines = blocked_run.lines.join("\n");
    assert_eq!(blocked_run.verdict, Verdict::Fail, "{blocked_run:?}");
    assert!(
        lines.contains("FAIL tool cannot reach bolt A: blocked by lid at 10.0 mm from the head"),
        "{lines}"
    );
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn hex_key_envelope_follows_the_iso_4762_key_size() {
    // M10 key is 8 mm AF (circumradius 4.62 mm). A collar above the head with a 3 mm bore blocks it;
    // the former fixed M3 key envelope (1.44 mm) slipped through.
    let m10 = json!({"name":"m10", "start":[0,0,10], "axis":[0,0,-1],
        "d":10, "length":30, "head_d":16, "head_h":10, "drive_type":"hex_key"});
    let collar = positioned(
        "collar",
        revolved(&[(10., 25.), (10., 28.), (3., 28.), (3., 25.)], 64),
    );
    let blocked = tool_access(&m10, std::slice::from_ref(&collar)).unwrap();
    assert!(
        blocked.blocked.iter().any(|(part, _, _)| part == "collar"),
        "{blocked:?}"
    );
    // An M3 key fits through the same 3 mm bore.
    let m3 = json!({"name":"m3", "start":[0,0,10], "axis":[0,0,-1],
        "d":3, "length":10, "head_d":5.5, "head_h":3, "drive_type":"hex_key"});
    assert!(
        tool_access(&m3, std::slice::from_ref(&collar))
            .unwrap()
            .blocked
            .is_empty()
    );
    // Unlisted size without an override is an input problem, not a PASS.
    let odd = json!({"name":"odd", "start":[0,0,10], "axis":[0,0,-1],
        "d":7, "length":10, "head_d":11, "head_h":7, "drive_type":"hex_key"});
    assert!(tool_access(&odd, &[]).unwrap_err().contains("tool_d_mm"));
    let overridden = json!({"name":"odd", "start":[0,0,10], "axis":[0,0,-1],
        "d":7, "length":10, "head_d":11, "head_h":7, "drive_type":"hex_key", "tool_d_mm":5});
    assert!(tool_access(&overridden, &[]).is_ok());
}

#[test]
fn unknown_tool_drive_is_inconclusive_input() {
    let fastener = json!({"name":"bolt A", "start":[0,0,0], "axis":[0,0,1],
        "head_d":8, "head_h":3, "drive_type":"sonic"});
    let error = tool_access(&fastener, &[]).unwrap_err();
    assert!(error.contains("unknown drive_type"), "{error}");
}

#[test]
fn tool_access_without_explicit_or_catalogued_drive_is_not_checked() {
    let fastener = json!({"name":"plain bolt", "start":[0,0,0], "axis":[0,0,1],
        "head_d":8, "head_h":3});
    assert_eq!(inferred_drive_type(&fastener), None);
    assert_eq!(tool_access(&fastener, &[]).unwrap_err(), "no drive_type");
    let cap = json!({"spec":"socket cap screw", "head_d":8, "head_h":3});
    assert_eq!(inferred_drive_type(&cap), Some("hex_key"));
}

#[test]
fn metal_parts_iso_4762_catalog_name_implies_hex_key_drive() {
    let catalog_entry = json!({"spec":"ISO 4762 hexagon socket head cap screw"});
    assert_eq!(inferred_drive_type(&catalog_entry), Some("hex_key"));
}

#[test]
fn tool_access_record_is_measured_and_missing_hash_does_not_hide_fail() {
    let missing = std::env::temp_dir().join(format!(
        "scad-fasteners-tool-missing-{}.stl",
        scad_core::unique_suffix()
    ));
    let record = tool_record(
        "fasteners tool access bolt".into(),
        std::slice::from_ref(&missing),
        &missing,
        2.0,
        0.1,
        true,
    );
    assert_eq!(record.evidence_class, EvidenceClass::Measured);
    assert_eq!(record.verdict, Judged::Fail);
    assert!(record.measured.as_ref().unwrap().uncertainty.is_some());
    let mut records = Vec::new();
    assert_eq!(scad_core::record::push(&record, &mut records), Ok(()));
    assert_eq!(records[0]["verdict"], "FAIL");
}

// H4 (bench/H4_MUTANTS.md): tests that kill FAIL->PASS mutants in covered_host_holes and run_with_assets.

#[test]
fn h4_unknown_tool_drive_on_an_otherwise_passing_screw_is_inconclusive() {
    let dir = std::env::temp_dir().join(format!(
        "scad-fasteners-h4-tool-{}",
        scad_core::unique_suffix()
    ));
    fs::create_dir_all(&dir).unwrap();
    let plate = dir.join("plate.stl");
    let mesh = revolved(&[(10., 7.), (10., 10.), (2., 10.), (2., 7.)], 64);
    scad_mesh::write_stl(&mut fs::File::create(&plate).unwrap(), &mesh).unwrap();
    let mut verdicts = Vec::new();
    for drive in ["hex_key", "sonic"] {
        let fastener = json!({"name":"bolt A", "start":[0,0,10], "axis":[0,0,-1],
            "d":4, "length":15, "head_d":8, "head_h":3, "drive_type": drive});
        fs::write(
            dir.join("fasteners.json"),
            json!({"fasteners":[fastener]}).to_string(),
        )
        .unwrap();
        verdicts.push(
            run(
                &dir,
                Path::new("fasteners.json"),
                std::slice::from_ref(&plate),
            )
            .verdict,
        );
    }
    let _ = fs::remove_dir_all(dir);
    assert!(verdicts[0].is_pass(), "control: {verdicts:?}");
    assert!(
        matches!(verdicts[1], Verdict::Inconclusive(_)),
        "{verdicts:?}"
    );
}

#[test]
fn h4_a_mount_naming_no_positioned_part_fails() {
    let dir = std::env::temp_dir().join(format!(
        "scad-fasteners-h4-mount-{}",
        scad_core::unique_suffix()
    ));
    fs::create_dir_all(&dir).unwrap();
    let plate = dir.join("plate.stl");
    let mesh = revolved(&[(10., 7.), (10., 10.), (2., 10.), (2., 7.)], 64);
    scad_mesh::write_stl(&mut fs::File::create(&plate).unwrap(), &mesh).unwrap();
    let fastener = json!({"name":"bolt A", "start":[0,0,10], "axis":[0,0,-1],
        "d":4, "length":15, "head_d":8, "head_h":3, "drive_type":"hex_key"});
    let mut verdicts = Vec::new();
    for mounts in [
        json!([]),
        json!([{"part": "no_such_part", "on": "plate", "min": 0}]),
    ] {
        fs::write(
            dir.join("fasteners.json"),
            json!({"fasteners":[fastener], "mounts": mounts}).to_string(),
        )
        .unwrap();
        let out = run(
            &dir,
            Path::new("fasteners.json"),
            std::slice::from_ref(&plate),
        );
        verdicts.push((out.verdict, out.lines.join("\n")));
    }
    let _ = fs::remove_dir_all(dir);
    assert!(verdicts[0].0.is_pass(), "control: {verdicts:?}");
    assert_eq!(
        verdicts[0].0,
        scad_core::Checked::new(2).map_or(Verdict::Done, Verdict::Passed),
        "one fastener and one required tool access were judged"
    );
    assert_eq!(verdicts[1].0, Verdict::Fail, "{verdicts:?}");
    assert!(
        verdicts[1].1.contains("part matches no positioned STL"),
        "{verdicts:?}"
    );
}

#[test]
fn h4_unmatched_mount_part_does_not_index_empty_matches() {
    let meshes = [positioned(
        "plate",
        revolved(&[(10., 7.), (10., 10.), (2., 10.), (2., 7.)], 64),
    )];
    assert!(covered_host_holes(&json!({"part":"missing_part", "on":"plate"}), &meshes).is_empty());
    let dir = std::env::temp_dir().join(format!(
        "scad-fasteners-h4-unmatched-mount-{}",
        scad_core::unique_suffix()
    ));
    fs::create_dir_all(&dir).unwrap();
    let plate = dir.join("plate.stl");
    let mesh = revolved(&[(10., 7.), (10., 10.), (2., 10.), (2., 7.)], 64);
    scad_mesh::write_stl(&mut fs::File::create(&plate).unwrap(), &mesh).unwrap();
    fs::write(
        dir.join("fasteners.json"),
        json!({
            "fasteners": [{"name":"bolt", "start":[0,0,10], "axis":[0,0,-1],
                "d":4, "length":12, "into":"missing_host"}],
            "mounts": [{"part":"missing_part", "on":"plate", "min":0}]
        })
        .to_string(),
    )
    .unwrap();
    let out = run(
        &dir,
        Path::new("fasteners.json"),
        std::slice::from_ref(&plate),
    );
    let _ = fs::remove_dir_all(dir);
    assert_eq!(EXIT_MAP.code_for(&out.verdict), 3, "{out:?}");
    assert!(
        out.lines
            .join("\n")
            .contains("part matches no positioned STL"),
        "{out:?}"
    );
}

#[test]
fn h4_existing_positioned_stl_is_used_without_declared_instances() {
    let dir = std::env::temp_dir().join(format!(
        "scad-fasteners-h4-positioned-stl-{}",
        scad_core::unique_suffix()
    ));
    let positioned_dir = dir.join("build/positioned");
    fs::create_dir_all(&positioned_dir).unwrap();
    let plate = positioned_dir.join("plate.stl");
    let mesh = revolved(&[(10., 7.), (10., 10.), (2., 10.), (2., 7.)], 64);
    scad_mesh::write_stl(&mut fs::File::create(&plate).unwrap(), &mesh).unwrap();
    fs::write(
        dir.join("fasteners.json"),
        json!({
            "instances": [],
            "fasteners": [{"name":"bolt", "start":[0,0,10], "axis":[0,0,-1],
                "d":4, "length":12, "into":"missing_host", "head_d":8, "head_h":3,
                "drive_type":"hex_key"}]
        })
        .to_string(),
    )
    .unwrap();
    let out = run(&dir, Path::new("fasteners.json"), &[]);
    let _ = fs::remove_dir_all(dir);
    assert_eq!(EXIT_MAP.code_for(&out.verdict), 3, "{out:?}");
    assert!(out.lines.join("\n").contains("FAIL"), "{out:?}");
}

#[test]
fn h4_no_fasteners_is_never_a_pass() {
    let (dir, out) = mount_project(&json!({"fasteners": []}));
    let _ = fs::remove_dir_all(dir);
    assert!(!out.verdict.is_pass(), "{out:?}");
}

fn h4_covered_hole(radius: f64, shift: [f64; 2]) -> Outcome {
    let mut frame = revolved(
        &[(20.0, 0.0), (20.0, 10.0), (radius, 10.0), (radius, 0.0)],
        64,
    );
    for v in &mut frame.vertices {
        v[0] += shift[0];
        v[1] += shift[1];
    }
    let (cx, cy) = (shift[0], shift[1]);
    let bracket = cuboid([cx - 8.0, cy - 8.0, 10.0], [cx + 8.0, cy + 8.0, 13.0]);
    let screw = json!({"name": "s1", "start": [cx + 5.0, cy + 5.0, 13], "axis": [0, 0, -1], "d": 3, "length": 8, "into": "frame"});
    let (dir, out) = mount_project_with(
        frame,
        bracket,
        &json!({"fasteners": [screw], "mounts": [{"part": "bracket", "on": "frame", "min": 0}]}),
    );
    let _ = fs::remove_dir_all(dir);
    out
}

#[test]
fn h4_a_hole_just_off_a_coordinate_plane_is_found() {
    // The hole spans x 0.05..4.05: its extent, not the ratio of its coordinates, decides.
    let out = h4_covered_hole(2.0, [2.05, 15.0]);
    assert!(out.lines.join("\n").contains("covers host hole"), "{out:?}");
}

#[test]
fn h4_a_one_millimetre_hole_is_found() {
    let out = h4_covered_hole(0.6, [15.0, 15.0]);
    assert!(out.lines.join("\n").contains("covers host hole"), "{out:?}");
}

#[test]
fn h4_a_one_millimetre_hole_on_a_sparse_contact_face_is_found() {
    let mut frame = revolved(&[(35.0, 0.0), (35.0, 10.0), (0.6, 10.0), (0.6, 0.0)], 64);
    for v in &mut frame.vertices {
        v[0] += 40.0;
        v[1] += 40.0;
    }
    let bracket = cuboid([0.0, 0.0, 10.0], [80.0, 80.0, 13.0]);
    let screw = json!({"name":"s1", "start":[45,45,13], "axis":[0,0,-1], "d":3,
        "length":8, "into":"frame"});
    let (dir, out) = mount_project_with(
        frame,
        bracket,
        &json!({"fasteners":[screw], "mounts":[{"part":"bracket", "on":"frame", "min":0}]}),
    );
    let _ = fs::remove_dir_all(dir);
    assert!(out.lines.join("\n").contains("covers host hole"), "{out:?}");
}

#[test]
fn h4_a_one_millimetre_hole_on_a_large_contact_face_is_found() {
    let mut frame = revolved(&[(190.0, 0.0), (190.0, 10.0), (0.6, 10.0), (0.6, 0.0)], 64);
    for v in &mut frame.vertices {
        v[0] += 200.0;
        v[1] += 200.0;
    }
    let bracket = cuboid([0.0, 0.0, 10.0], [400.0, 400.0, 13.0]);
    let screw = json!({"name":"s1", "start":[205,205,13], "axis":[0,0,-1], "d":3,
        "length":8, "into":"frame"});
    let (dir, out) = mount_project_with(
        frame,
        bracket,
        &json!({"fasteners":[screw], "mounts":[{"part":"bracket", "on":"frame", "min":0}]}),
    );
    let _ = fs::remove_dir_all(dir);
    assert!(out.lines.join("\n").contains("covers host hole"), "{out:?}");
}

#[test]
fn h4_unknown_into_material_is_inconclusive() {
    let dir = std::env::temp_dir().join(format!(
        "scad-fasteners-h4-material-{}",
        scad_core::unique_suffix()
    ));
    fs::create_dir_all(&dir).unwrap();
    let plate = dir.join("plate.stl");
    let mesh = revolved(&[(10., 7.), (10., 10.), (2., 10.), (2., 7.)], 64);
    scad_mesh::write_stl(&mut fs::File::create(&plate).unwrap(), &mesh).unwrap();
    let fastener = json!({"name":"bolt A", "start":[0,0,10], "axis":[0,0,-1],
        "d":4, "length":15, "head_d":8, "head_h":3, "drive_type":"hex_key",
        "into_material":"steel"});
    fs::write(
        dir.join("fasteners.json"),
        json!({"fasteners":[fastener]}).to_string(),
    )
    .unwrap();
    let out = run(
        &dir,
        Path::new("fasteners.json"),
        std::slice::from_ref(&plate),
    );
    let _ = fs::remove_dir_all(dir);
    assert!(matches!(out.verdict, Verdict::Inconclusive(_)), "{out:?}");
}

fn run_mount_case(frame: Mesh, bracket: Mesh, mounts: serde_json::Value) -> Outcome {
    let dir = std::env::temp_dir().join(format!(
        "scad-fasteners-mount-{}",
        scad_core::unique_suffix()
    ));
    fs::create_dir_all(&dir).unwrap();
    let mut plate = revolved(&[(10., 7.), (10., 10.), (2., 10.), (2., 7.)], 64);
    for v in &mut plate.vertices {
        v[0] += 300.0;
    }
    let mut stls = Vec::new();
    for (name, mesh) in [("frame", frame), ("bracket", bracket), ("plate", plate)] {
        let path = dir.join(format!("{name}.stl"));
        scad_mesh::write_stl(&mut fs::File::create(&path).unwrap(), &mesh).unwrap();
        stls.push(path);
    }
    let fastener = json!({"name":"bolt A", "start":[300,0,10], "axis":[0,0,-1],
        "d":4, "length":15, "head_d":8, "head_h":3, "drive_type":"hex_key"});
    fs::write(
        dir.join("fasteners.json"),
        json!({"fasteners":[fastener], "mounts": mounts}).to_string(),
    )
    .unwrap();
    let out = run(&dir, Path::new("fasteners.json"), &stls);
    let _ = fs::remove_dir_all(dir);
    out
}

fn frame_with_covered_hole() -> (Mesh, Mesh) {
    let mut frame = revolved(&[(20.0, 0.0), (20.0, 10.0), (2.0, 10.0), (2.0, 0.0)], 64);
    for v in &mut frame.vertices {
        v[0] += 15.0;
        v[1] += 15.0;
    }
    (frame, cuboid([7.0, 7.0, 10.0], [23.0, 23.0, 13.0]))
}

#[test]
fn no_mounts_passes_control_case() {
    let (frame, bracket) = frame_with_covered_hole();
    let out = run_mount_case(frame, bracket, json!([]));
    assert!(out.verdict.is_pass(), "{out:?}");
}

#[test]
fn covered_hole_mount_failure_is_not_lost_after_an_earlier_mount() {
    let (frame, bracket) = frame_with_covered_hole();
    let out = run_mount_case(frame, bracket, json!([{"part": "bracket", "on": "frame"}]));
    let text = out.lines.join("\n");
    assert_eq!(text.matches("covers host hole at (").count(), 1, "{text}");
    assert!(
        text.contains("no declared fastener goes through it"),
        "{text}"
    );
    assert!(text.contains("mounts 0/1 OK"), "{text}");
    assert_eq!(out.verdict, Verdict::Fail, "{text}");
    let records = out.json.as_ref().unwrap()["records"].as_array().unwrap();
    let mount_record = records
        .iter()
        .find(|record| record["id"] == "fasteners mount bracket -> frame")
        .expect("mount validation record");
    assert_eq!(mount_record["verdict"], "FAIL", "{mount_record}");
}

#[test]
fn missing_part_and_covered_hole_mounts_both_fail() {
    let (frame, bracket) = frame_with_covered_hole();
    let out = run_mount_case(
        frame,
        bracket,
        json!([{"part": "no_such", "on": "frame", "min": 0}, {"part": "bracket", "on": "frame", "min": 0}]),
    );
    let text = out.lines.join("\n");
    assert_eq!(text.matches("covers host hole at (").count(), 1, "{text}");
    assert!(text.contains("part matches no positioned STL"), "{text}");
    assert!(text.contains("mounts 0/2 OK"), "{text}");
    assert_eq!(out.verdict, Verdict::Fail, "{text}");
}

#[test]
fn too_few_fasteners_marks_mount_record_failed() {
    let (frame, bracket) = frame_with_covered_hole();
    let out = run_mount_case(
        frame,
        bracket,
        json!([{"part": "bracket", "on": "frame", "min": 1}]),
    );
    let text = out.lines.join("\n");
    assert!(
        text.contains("no declared fastener goes through it"),
        "{text}"
    );
    assert!(text.contains("mounts 0/1 OK"), "{text}");
    assert_eq!(out.verdict, Verdict::Fail, "{text}");
    let records = out.json.as_ref().unwrap()["records"].as_array().unwrap();
    let mount_record = records
        .iter()
        .find(|record| record["id"] == "fasteners mount bracket -> frame")
        .expect("mount validation record");
    assert_eq!(mount_record["verdict"], "FAIL", "{mount_record}");
}

#[test]
fn hole_in_vertical_contact_face_of_narrow_host_is_found() {
    // Host: tube along x (outer r 4.5, bore r 2.5, x 0..10) with its axis at y=0, z=6.
    // Bracket: 6.2 mm square pad on the x=10 end face, covering the bore.
    let ring = revolved(&[(4.5, 0.0), (4.5, 10.0), (2.5, 10.0), (2.5, 0.0)], 64);
    let frame = Mesh {
        vertices: ring
            .vertices
            .iter()
            .map(|v| [v[2], v[0], v[1] + 6.0])
            .collect(),
        faces: ring.faces.clone(),
    };
    let bracket = cuboid([10.0, -3.1, 2.9], [13.0, 3.1, 9.1]);
    let out = run_mount_case(
        frame,
        bracket,
        json!([{"part": "bracket", "on": "frame", "min": 0}]),
    );
    let text = out.lines.join("\n");
    assert!(text.contains("covers host hole"), "{text}");
    assert_eq!(out.verdict, Verdict::Fail, "{text}");
}

fn big_plate_hole_is_found(radius: f64, c: [f64; 2]) -> bool {
    let mut frame = revolved(
        &[(150.0, 0.0), (150.0, 10.0), (radius, 10.0), (radius, 0.0)],
        64,
    );
    for v in &mut frame.vertices {
        v[0] += c[0];
        v[1] += c[1];
    }
    let plate = cuboid([0.0, 0.0, 10.0], [200.0, 200.0, 13.0]);
    let out = run_mount_case(
        frame,
        plate,
        json!([{"part": "bracket", "on": "frame", "min": 0}]),
    );
    out.lines.join("\n").contains("covers host hole")
}

#[test]
fn small_holes_under_large_plate_are_found() {
    assert!(big_plate_hole_is_found(0.6, [90.0, 110.0]));
    assert!(big_plate_hole_is_found(0.7, [60.0, 120.0]));
}

#[test]
fn submillimetre_hole_samples_remain_distinct_under_large_plate() {
    for radius in [0.6, 0.65, 0.7, 0.8] {
        for center in [
            [100.0, 100.0],
            [100.0, 101.0],
            [90.0, 110.0],
            [60.0, 120.0],
            [100.25, 100.25],
        ] {
            assert!(
                big_plate_hole_is_found(radius, center),
                "missed radius {radius} at {center:?}"
            );
        }
    }
}

#[test]
fn sampled_fastener_record_carries_its_sampling_step_in_mm() {
    let spec = std::path::Path::new("fasteners.json");
    let value = sampled_record("fastener M5".into(), true, &[], spec)
        .to_value()
        .unwrap();
    assert_eq!(value["evidence_class"], "SAMPLED");
    assert_eq!(value["resolve"]["sampling_step_mm"], STEP);
    assert_eq!(value["resolve"]["ring_points"], 12);
}

fn h4_plate_run(extra: serde_json::Value, bolt_extra: serde_json::Value) -> Outcome {
    let dir =
        std::env::temp_dir().join(format!("scad-fasteners-h4-{}", scad_core::unique_suffix()));
    fs::create_dir_all(&dir).unwrap();
    let plate = dir.join("plate.stl");
    let mesh = revolved(&[(10., 7.), (10., 10.), (2., 10.), (2., 7.)], 64);
    scad_mesh::write_stl(&mut fs::File::create(&plate).unwrap(), &mesh).unwrap();
    let mut bolt = json!({"name":"bolt A", "start":[0,0,10], "axis":[0,0,-1],
        "d":4, "length":15, "head_d":8, "head_h":3, "drive_type":"hex_key"});
    for (k, v) in bolt_extra.as_object().unwrap() {
        bolt[k] = v.clone();
    }
    let mut data = json!({"fasteners":[bolt]});
    for (k, v) in extra.as_object().unwrap() {
        data[k] = v.clone();
    }
    fs::write(dir.join("fasteners.json"), data.to_string()).unwrap();
    let out = run(
        &dir,
        Path::new("fasteners.json"),
        std::slice::from_ref(&plate),
    );
    let _ = fs::remove_dir_all(dir);
    out
}

#[test]
fn h4_position_tol_into_a_part_without_thread_from_is_usage() {
    let out = h4_plate_run(json!({}), json!({"into":"plate", "position_tol":0.5}));
    assert!(matches!(out.verdict, Verdict::Usage(_)), "{out:?}");
}

#[test]
fn h4_position_tol_with_thread_from_is_judged() {
    let out = h4_plate_run(
        json!({}),
        json!({"into":"plate", "position_tol":0.5, "thread_from":3}),
    );
    assert!(!matches!(out.verdict, Verdict::Usage(_)), "{out:?}");
    assert!(out.lines.join("\n").contains("position_tol 0.5"), "{out:?}");
}

#[test]
fn h4_mount_without_on_is_usage() {
    let out = h4_plate_run(json!({"mounts":[{"part":"plate"}]}), json!({}));
    assert!(matches!(out.verdict, Verdict::Usage(_)), "{out:?}");
}

#[test]
fn h4_purchased_name_must_be_an_identifier() {
    let out = h4_plate_run(json!({"purchased":{"a-b":{"A":1}}}), json!({}));
    assert!(matches!(out.verdict, Verdict::Usage(_)), "{out:?}");
}

#[test]
fn h4_a_covered_slot_longer_than_20_mm_is_not_reported_as_a_hole() {
    // 32 x 2 mm elliptical slot through a 640 x 40 mm host (turned 15 deg), under a 50 x 16 mm bracket.
    let mut frame = revolved(&[(20.0, 0.0), (20.0, 10.0), (1.0, 10.0), (1.0, 0.0)], 64);
    // The slot runs at 15 deg, between the directions of the 12 ring probe points.
    let (sin, cos) = 15.0_f64.to_radians().sin_cos();
    for v in &mut frame.vertices {
        let (x, y) = (v[0] * 16.0, v[1]);
        v[0] = x * cos - y * sin;
        v[1] = x * sin + y * cos;
    }
    let bracket = cuboid([-25.0, -8.0, 10.0], [25.0, 8.0, 13.0]);
    let meshes = [positioned("frame", frame), positioned("bracket", bracket)];
    let holes = covered_host_holes(&json!({"part":"bracket", "on":"frame"}), &meshes);
    assert!(holes.is_empty(), "{holes:?}");
}

fn h4_merge(a: Mesh, b: Mesh) -> Mesh {
    let n = u32::try_from(a.vertices.len()).unwrap();
    let mut m = a;
    m.vertices.extend(b.vertices);
    m.faces
        .extend(b.faces.into_iter().map(|f| f.map(|i| i + n)));
    m
}

fn h4_foot_holes(s: f64, r: f64) -> Vec<Point> {
    // 2.5 x 2.5 mm foot under a 2s x 2s x 3 mm cap, standing on a host with a hole of radius r under the foot.
    let frame = revolved(&[(20.0, 0.0), (20.0, 10.0), (r, 10.0), (r, 0.0)], 64);
    let bracket = h4_merge(
        cuboid([-1.25, -1.25, 10.0], [1.25, 1.25, 12.0]),
        cuboid([-s, -s, 12.0], [s, s, 15.0]),
    );
    let meshes = [positioned("frame", frame), positioned("bracket", bracket)];
    covered_host_holes(&json!({"part":"bracket", "on":"frame"}), &meshes)
}

#[test]
fn a_covered_hole_under_a_small_foot_is_found_at_any_part_size() {
    for s in [52.0, 70.0, 200.0, 1000.0] {
        let holes = h4_foot_holes(s, 0.6);
        assert_eq!(holes.len(), 1, "s = {s}: {holes:?}");
    }
    // Control: a solid host has nothing to cover.
    assert!(h4_foot_holes(200.0, 0.0).is_empty());
}

fn plate_over_hole(size: f64, hole: f64, facets: usize, own_hole: Option<f64>) -> Vec<Point> {
    let host = size / 2.0 - 10.0;
    let ring = |bottom: f64, top: f64, outer: f64, inner: f64, n: usize| {
        revolved(
            &[(outer, bottom), (outer, top), (inner, top), (inner, bottom)],
            n,
        )
    };
    let bracket = match own_hole {
        Some(r) => ring(10.0, 13.0, size / 2.0, r, facets),
        None => cuboid(
            [-size / 2.0, -size / 2.0, 10.0],
            [size / 2.0, size / 2.0, 13.0],
        ),
    };
    let meshes = [
        positioned("frame", ring(0.0, 10.0, host, hole, facets)),
        positioned("bracket", bracket),
    ];
    covered_host_holes(&json!({"part":"bracket", "on":"frame"}), &meshes)
}

#[test]
fn a_covered_hole_is_found_whatever_the_face_size_and_facet_count() {
    for (size, hole, facets) in [
        (80.0, 0.6, 64),
        (1000.0, 0.6, 64),
        (4000.0, 3.0, 12),
        (4000.0, 3.0, 6),
    ] {
        let holes = plate_over_hole(size, hole, facets, None);
        assert_eq!(
            holes.len(),
            1,
            "size {size}, r {hole}, {facets} facets: {holes:?}"
        );
    }
}

#[test]
fn a_hole_the_part_leaves_open_is_not_covered() {
    // The part's own hole has the same size as the host's, or is larger: a bolt pattern, not a covered hole.
    for own in [1.7, 2.0] {
        let holes = plate_over_hole(80.0, 1.7, 64, Some(own));
        assert!(holes.is_empty(), "own hole r {own}: {holes:?}");
    }
}

#[test]
fn h4_a_hole_with_three_candidate_samples_is_reported() {
    // A 0.18 mm hole is far below the sampling distance.
    let mut frame = revolved(&[(20.0, 0.0), (20.0, 10.0), (0.09, 10.0), (0.09, 0.0)], 64);
    for v in &mut frame.vertices {
        v[0] += 15.0;
        v[1] += 15.0;
    }
    let bracket = cuboid([7.0, 7.0, 10.0], [23.0, 23.0, 13.0]);
    let meshes = [positioned("frame", frame), positioned("bracket", bracket)];
    let holes = covered_host_holes(&json!({"part":"bracket", "on":"frame"}), &meshes);
    assert_eq!(holes.len(), 1, "{holes:?}");
}

fn h4_lid_on_base(bolt_extra: serde_json::Value) -> Outcome {
    // Fixture of screw_rules_each_fail_on_their_defect_and_pass_when_fixed, through run():
    // lid with a 3.7 mm clearance hole (z -3..0) on a base with a 2.3 mm pilot (z -12..-3).
    let dir = std::env::temp_dir().join(format!(
        "scad-fasteners-h4-lid-{}",
        scad_core::unique_suffix()
    ));
    fs::create_dir_all(&dir).unwrap();
    let mut stls = Vec::new();
    for (name, hole, bottom, top) in [("lid", 1.85, -3., 0.), ("base", 1.15, -12., -3.)] {
        let path = dir.join(format!("{name}.stl"));
        let mesh = revolved(
            &[(15., bottom), (15., top), (hole, top), (hole, bottom)],
            64,
        );
        scad_mesh::write_stl(&mut fs::File::create(&path).unwrap(), &mesh).unwrap();
        stls.push(path);
    }
    let mut bolt = json!({"name": "s", "start": [0, 0, 0], "axis": [0, 0, -1],
        "d": 3, "head_d": 6, "head_h": 2, "length": 10, "into": "base"});
    for (k, v) in bolt_extra.as_object().unwrap() {
        bolt[k] = v.clone();
    }
    fs::write(
        dir.join("fasteners.json"),
        json!({"fasteners":[bolt]}).to_string(),
    )
    .unwrap();
    let out = run(&dir, Path::new("fasteners.json"), &stls);
    let _ = fs::remove_dir_all(dir);
    out
}

#[test]
fn h4_too_small_clearance_hole_is_never_a_pass_without_thread_from() {
    // 0.4 mm position tolerance needs a 3.8 mm clearance hole; the lid has 3.7 mm.
    let declared = h4_lid_on_base(json!({"position_tol": 0.4, "thread_from": 3}));
    assert_eq!(declared.verdict, Verdict::Fail, "{declared:?}");
    assert!(
        declared
            .lines
            .join("\n")
            .contains("clearance hole under F + 2T = 3.800"),
        "{declared:?}"
    );
    // Same screw, thread start given only as bite_from: the clearance check has no range to run on.
    let undeclared = h4_lid_on_base(json!({"position_tol": 0.4, "bite_from": 3}));
    assert!(
        matches!(undeclared.verdict, Verdict::Usage(_)),
        "{undeclared:?}"
    );
}
