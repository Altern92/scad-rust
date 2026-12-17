#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::{
    env, fs, io,
    path::PathBuf,
    process::Command,
    time::{SystemTime, UNIX_EPOCH},
};

use scad_mesh::{Point, load};

struct Scratch(PathBuf);

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn area(points: &[Point]) -> f64 {
    let sum: f64 = points
        .windows(2)
        .map(|pair| pair[0][0] * pair[1][1] - pair[0][1] * pair[1][0])
        .sum();
    sum.abs() / 2.0
}

fn openscad_or_skip(
    test: &str,
    openscad: Option<std::ffi::OsString>,
    require_tools: bool,
) -> Option<std::ffi::OsString> {
    let Some(openscad) = openscad else {
        assert!(!require_tools, "{test}: OPENSCAD is required");
        eprintln!("SKIP {test}: OPENSCAD is not set");
        return None;
    };
    let version = Command::new(&openscad).arg("--version").output();
    let has_banner = version.is_ok_and(|output| {
        let text = format!(
            "{}{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        text.contains("OpenSCAD")
    });
    if has_banner {
        return Some(openscad);
    }
    assert!(
        !require_tools,
        "{test}: OPENSCAD is missing or has no version banner"
    );
    eprintln!("SKIP {test}: OPENSCAD is missing");
    None
}

#[test]
fn missing_openscad_is_a_failure_when_tools_are_required() {
    let result = std::panic::catch_unwind(|| {
        openscad_or_skip(
            "golden_section_matches_bore_fixture_loops",
            Some("scad-openSCAD-deliberately-missing".into()),
            true,
        )
    });
    assert!(result.is_err(), "required missing OpenSCAD must fail");
}

#[test]
fn golden_section_matches_bore_fixture_loops() -> io::Result<()> {
    let openscad = openscad_or_skip(
        "golden_section_matches_bore_fixture_loops",
        env::var_os("OPENSCAD"),
        env::var("SCAD_TEST_REQUIRE_TOOLS").as_deref() == Ok("1"),
    );
    let Some(openscad) = openscad else {
        return Ok(());
    };
    let scratch = Scratch(std::env::temp_dir().join(format!(
        "scad-section-{}-{}",
        std::process::id(),
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("system clock is after UNIX epoch")
            .as_nanos()
    )));
    fs::create_dir(&scratch.0)?;
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../");
    for line in include_str!("data/mesh_sections.tsv").lines().skip(1) {
        let fields: Vec<_> = line.split('\t').collect();
        assert_eq!(fields.len(), 3, "invalid golden row: {line}");
        let name = fields[0];
        let z: f64 = fields[1]
            .parse()
            .unwrap_or_else(|error| panic!("invalid section height {line}: {error}"));
        let source = root.join("tests/fixtures").join(name).join("part.scad");
        let rendered = scratch.0.join(format!("{name}.stl"));
        if !rendered.is_file() {
            let status = Command::new(&openscad)
                .args(["-q", "-o"])
                .arg(&rendered)
                .arg(&source)
                .status()?;
            assert!(
                status.success(),
                "OpenSCAD could not render {name}: {status}"
            );
        }
        let mesh = load(rendered)?;
        let section = mesh
            .section([0.0, 0.0, z], [0.0, 0.0, 1.0])
            .unwrap_or_else(|| panic!("missing fixture section: {line}"));
        assert!(
            section.open.is_empty(),
            "{line}: section contains open paths"
        );
        let mut measured: Vec<_> = section
            .closed
            .iter()
            .map(|points| {
                assert_eq!(points.first(), points.last(), "{line}: polygon must close");
                area(points)
            })
            .collect();
        measured.sort_by(f64::total_cmp);
        let expected: Vec<f64> = fields[2]
            .split(',')
            .map(|number| {
                number
                    .parse()
                    .unwrap_or_else(|error| panic!("bad loop area {number}: {error}"))
            })
            .collect();
        assert_eq!(measured.len(), expected.len(), "{line}");
        for (got, want) in measured.into_iter().zip(expected) {
            assert!(
                (got - want).abs() <= want.abs().max(1.0) * 1e-6,
                "{line}: measured {got}, expected {want}"
            );
        }
    }
    Ok(())
}
