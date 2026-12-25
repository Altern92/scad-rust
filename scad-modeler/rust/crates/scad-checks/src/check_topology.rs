use regex::Regex;
use scad_core::{Checked, ExitMap, Outcome, Verdict, markers};
use std::{fs, path::Path, sync::LazyLock};

pub const EXIT_MAP: ExitMap = ExitMap {
    pass: 0,
    fail: 3,
    degraded: None,
    usage: 4,
    extra: &[("none", 0)],
};

pub(crate) static DECLARATION: LazyLock<Regex> =
    LazyLock::new(|| crate::static_regex(r"(?m)^\s*//\s*EXPECTED_THROUGH_HOLES\s*:\s*([0-9]+)"));

fn usage(message: String) -> Outcome {
    Outcome::new(Verdict::Usage(message.clone()), Vec::new()).with_stderr(vec![message])
}

pub fn run(stl: &Path, scad: &Path) -> Outcome {
    run_impl(stl, scad, None)
}

pub(crate) fn run_with_mesh(stl: &Path, scad: &Path, mesh: &scad_mesh::Mesh) -> Outcome {
    run_impl(stl, scad, Some(mesh))
}

fn run_impl(stl: &Path, scad: &Path, shared: Option<&scad_mesh::Mesh>) -> Outcome {
    for path in [stl, scad] {
        if !path.is_file() {
            return usage(format!("ERROR: file not found: {}", path.display()));
        }
    }

    let bad = match markers::unparsed(scad, "EXPECTED_THROUGH_HOLES", &DECLARATION) {
        Ok(bad) => bad,
        Err(error) => return usage(format!("ERROR: cannot read {}: {error}", scad.display())),
    };
    if !bad.is_empty() {
        let lines = bad.into_iter().map(|line| {
            format!(
                "FAIL: cannot read declaration `{line}` in {} -- write it as the documented form (numbers, not placeholders); an unreadable declaration is not a measured one -- Hint: write `// EXPECTED_THROUGH_HOLES: <integer>`",
                scad.display()
            )
        }).collect();
        return Outcome::new(Verdict::Fail, lines);
    }
    let contents = match fs::read(scad) {
        Ok(contents) => contents,
        Err(error) => return usage(format!("ERROR: cannot read {}: {error}", scad.display())),
    };
    let text = String::from_utf8_lossy(&contents)
        .replace("\r\n", "\n")
        .replace('\r', "\n");
    let expected = text.lines().find_map(|line| {
        DECLARATION
            .captures(line)
            .and_then(|capture| capture.get(1).map(|value| value.as_str()))
    });
    let Some(expected) = expected else {
        return Outcome::new(
            Verdict::NotApplicable("none".into()),
            vec![format!(
                "SKIP: topology, {} declares no // EXPECTED_THROUGH_HOLES: N",
                scad.display()
            )],
        );
    };
    let expected = expected.trim_start_matches('0');
    let expected = if expected.is_empty() { "0" } else { expected };

    let loaded;
    let mesh = if let Some(mesh) = shared {
        mesh
    } else {
        loaded = match scad_mesh::load(stl) {
            Ok(mesh) => mesh,
            Err(error) => {
                return usage(format!(
                    "ERROR: cannot load mesh {}: {error}",
                    stl.display()
                ));
            }
        };
        &loaded
    };
    if mesh.faces.is_empty() {
        return Outcome::new(
            Verdict::Fail,
            vec![format!(
                "FAIL: topology, {} is empty -- Hint: make the part's .scad produce geometry (check its MODE/PART selection)",
                stl.display()
            )],
        );
    }
    let topology = mesh.topology();
    if !topology.is_watertight {
        return Outcome::new(
            Verdict::Fail,
            vec![format!(
                "FAIL: topology, genus undefined: mesh not watertight ({}); cannot count through-holes on an open surface -- Hint: close the mesh (fix the non-manifold edges / coincident faces in the .scad)",
                stl.display()
            )],
        );
    }
    let count = (2 * topology.split_count as i64 - topology.euler_number).div_euclid(2);
    let detail = format!(
        "chi={}, components={}",
        topology.euler_number, topology.split_count
    );
    if count.to_string() != expected {
        return Outcome::new(
            Verdict::Fail,
            vec![format!(
                "FAIL: topology, {}: expected {expected} through-hole(s), found {count} ({detail}). Fewer = a bore is blind or sealed by a skin; more = an unintended opening or crossing bores. Hint: fix the bores in the .scad, or correct EXPECTED_THROUGH_HOLES.",
                stl.file_name().and_then(|n| n.to_str()).unwrap_or("part")
            )],
        );
    }
    Outcome::new(
        Verdict::Passed(
            Checked::new(3).unwrap_or_else(|| unreachable!("three topology checks were judged")),
        ),
        vec![format!(
            "PASS: topology, {count} through-hole(s) ({detail})"
        )],
    )
}

#[cfg(test)]
mod tests {
    use super::{EXIT_MAP, run};
    use std::path::Path;

    #[test]
    fn missing_mesh_is_usage_error() {
        let path = Path::new("unavailable/topology.stl");
        let output = run(path, Path::new("model.scad"));
        assert_eq!(EXIT_MAP.code_for(&output.verdict), 4);
        assert_eq!(
            output.stderr_lines,
            ["ERROR: file not found: unavailable/topology.stl"]
        );
    }

    #[test]
    fn topology_count_includes_each_successful_check() {
        use scad_core::{Checked, Verdict};
        use scad_mesh::Mesh;
        let dir =
            std::env::temp_dir().join(format!("scad-topo-count-{}", scad_core::unique_suffix()));
        std::fs::create_dir_all(&dir).unwrap();
        let (stl, scad) = (dir.join("part.stl"), dir.join("part.scad"));
        std::fs::write(&stl, "solid x\nendsolid x\n").unwrap();
        std::fs::write(&scad, "// EXPECTED_THROUGH_HOLES: 0\ncube(1);\n").unwrap();
        let tetrahedron = Mesh {
            vertices: vec![[0., 0., 0.], [1., 0., 0.], [0., 1., 0.], [0., 0., 1.]],
            faces: vec![[0, 2, 1], [0, 1, 3], [0, 3, 2], [1, 2, 3]],
        };
        let outcome = super::run_with_mesh(&stl, &scad, &tetrahedron);
        assert_eq!(
            outcome.verdict,
            Verdict::Passed(Checked::new(3).unwrap_or_else(|| unreachable!("three checks passed")))
        );
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn open_or_non_manifold_mesh_fails_topology_although_winding_numbers_call_it_solid() {
        use scad_core::{Checked, Verdict};
        use scad_mesh::{Containment, Mesh};
        let dir =
            std::env::temp_dir().join(format!("scad-topo-gwn-{}", scad_core::unique_suffix()));
        std::fs::create_dir_all(&dir).unwrap();
        let (stl, scad) = (dir.join("part.stl"), dir.join("part.scad"));
        std::fs::write(&stl, "solid x\nendsolid x\n").unwrap();
        std::fs::write(&scad, "// EXPECTED_THROUGH_HOLES: 0\ncube(1);\n").unwrap();
        let vertices = vec![
            [0., 0., 0.],
            [1., 0., 0.],
            [1., 1., 0.],
            [0., 1., 0.],
            [0., 0., 1.],
            [1., 0., 1.],
            [1., 1., 1.],
            [0., 1., 1.],
        ];
        let closed = vec![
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
        let solid = Mesh {
            vertices: vertices.clone(),
            faces: closed.clone(),
        };
        // Top face removed: an open box.
        let open = Mesh {
            vertices: vertices.clone(),
            faces: [&closed[..2], &closed[4..]].concat(),
        };
        // A fin sharing the cube's edge 0-1: three faces on one edge.
        let mut fin_vertices = vertices;
        fin_vertices.push([0.5, -1., 0.]);
        let non_manifold = Mesh {
            vertices: fin_vertices,
            faces: [closed, vec![[0, 1, 8]]].concat(),
        };
        let centre = [0.5, 0.5, 0.5];
        assert_eq!(
            super::run_with_mesh(&stl, &scad, &solid).verdict,
            Verdict::Passed(
                Checked::new(3)
                    .unwrap_or_else(|| unreachable!("three topology checks were judged"))
            )
        );
        for mesh in [&open, &non_manifold] {
            // Generalized winding numbers still classify the centre as inside ...
            assert!(Containment::new(mesh).unwrap().contains(centre));
            assert!(!mesh.topology().is_watertight);
            // ... but that robustness never lets the mesh pass the topology check.
            let outcome = super::run_with_mesh(&stl, &scad, mesh);
            assert_eq!(outcome.verdict, Verdict::Fail, "{:?}", outcome.lines);
            assert!(
                outcome.lines[0].contains("not watertight"),
                "{:?}",
                outcome.lines
            );
        }
        let _ = std::fs::remove_dir_all(dir);
    }
}

#[cfg(test)]
mod formula_registry_tests {
    use scad_mesh::Mesh;
    #[test]
    fn formula_top_003_reference_tetrahedron_incidence() {
        let mesh = Mesh {
            vertices: vec![[0., 0., 0.], [1., 0., 0.], [0., 1., 0.], [0., 0., 1.]],
            faces: vec![[0, 2, 1], [0, 1, 3], [1, 2, 3], [2, 0, 3]],
        };
        assert!(mesh.topology().is_watertight);
    }
    #[test]
    fn formula_top_003_negative_open_cube_boundary_edge() {
        let mesh = Mesh {
            vertices: vec![
                [0., 0., 0.],
                [1., 0., 0.],
                [1., 1., 0.],
                [0., 1., 0.],
                [0., 0., 1.],
                [1., 0., 1.],
                [1., 1., 1.],
                [0., 1., 1.],
            ],
            faces: vec![
                [0, 2, 1],
                [0, 3, 2],
                [0, 1, 5],
                [0, 5, 4],
                [1, 2, 6],
                [1, 6, 5],
                [2, 3, 7],
                [2, 7, 6],
                [3, 0, 4],
                [3, 4, 7],
            ],
        };
        assert!(!mesh.topology().is_watertight);
    }
}
