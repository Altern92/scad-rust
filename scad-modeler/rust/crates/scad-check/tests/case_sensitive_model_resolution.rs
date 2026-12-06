#![allow(clippy::unwrap_used)]

use std::{fs, path::PathBuf, process::Command};

struct Project(PathBuf);

impl Project {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!(
            "scad-case-resolution-{}-{}",
            std::process::id(),
            scad_core::unique_suffix()
        ));
        fs::create_dir_all(path.join("parts")).unwrap();
        fs::create_dir_all(path.join("build")).unwrap();
        Self(path)
    }

    fn supports_case_only_filesystem(&self) -> bool {
        let probe = self.0.join("CaseProbe");
        fs::write(&probe, "probe").unwrap();
        let insensitive = self.0.join("caseprobe").exists();
        let _ = fs::remove_file(probe);
        if cfg!(target_os = "linux") {
            assert!(!insensitive, "Linux CI filesystem must be case-sensitive");
        }
        if insensitive {
            eprintln!(
                "skipping case-sensitive name-resolution test: filesystem is case-insensitive"
            );
            return false;
        }
        true
    }

    fn command(&self, args: &[&str]) -> std::process::Output {
        Command::new(env!("CARGO_BIN_EXE_scad-check"))
            .current_dir(&self.0)
            .args(args)
            .output()
            .unwrap()
    }

    fn parts(&self) {
        fs::write(self.0.join("parts/Lid.stl"), "first").unwrap();
        fs::write(self.0.join("parts/lid.stl"), "second").unwrap();
        fs::write(self.0.join("parts/Lid.scad"), "cube(1);").unwrap();
        fs::write(self.0.join("parts/lid.scad"), "cube(1);").unwrap();
    }
}

impl Drop for Project {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn validate_name_resolution_handles_case_only_part_names_for_all_three_checks() {
    let project = Project::new();
    if !project.supports_case_only_filesystem() {
        return;
    }
    project.parts();

    // An exact spelling selects Lid even though lid is also a case-insensitive candidate.
    // Exit 4 for another reason (a missing file) would hide the rule, so the exact case must
    // never mention ambiguity, and any file it reads is the exact `Lid` spelling.
    fs::create_dir_all(project.0.join("build/positioned")).unwrap();
    fs::write(project.0.join("build/positioned/Lid.stl"), tetrahedron()).unwrap();
    fs::write(
        project.0.join("behavior.json"),
        r#"{"bodies":{"body":{"render":[{"PART":"Lid"}]}}}"#,
    )
    .unwrap();
    let exact = project.command(&[
        "check-behavior",
        "--project-dir",
        project.0.to_str().unwrap(),
    ]);
    assert_exact(&exact);

    fs::write(
        project.0.join("dynamics.json"),
        r#"{"bodies":[{"part":"Lid","density_kg_m3":1000}]}"#,
    )
    .unwrap();
    let exact = project.command(&[
        "check-dynamics",
        "--project-dir",
        project.0.to_str().unwrap(),
    ]);
    assert_exact(&exact);

    fs::write(project.0.join("build/Lid.stl"), tetrahedron()).unwrap();
    fs::write(project.0.join("drawing.json"), r#"{"parts":{"Lid":{}}}"#).unwrap();
    let exact = project.command(&[
        "check-drawing",
        "--project-dir",
        project.0.to_str().unwrap(),
        "--all",
    ]);
    assert_exact(&exact);

    let cases = [
        (
            "behavior",
            "behavior.json",
            r#"{"bodies":{"body":{"render":[{"PART":"LID"}]}}}"#,
            "check-behavior",
        ),
        (
            "dynamics",
            "dynamics.json",
            r#"{"bodies":[{"part":"LID","density_kg_m3":1000}]}"#,
            "check-dynamics",
        ),
        (
            "drawing",
            "drawing.json",
            r#"{"parts":{"LID":{}}}"#,
            "check-drawing",
        ),
    ];
    for (name, declaration, contents, command) in cases {
        fs::write(project.0.join(declaration), contents).unwrap();
        let mut argv = vec![command, "--project-dir", project.0.to_str().unwrap()];
        if name == "drawing" {
            argv.push("--all");
        }
        let output = project.command(&argv);
        assert_eq!(output.status.code(), Some(4), "{name}: {output:?}");
        let diagnostic = String::from_utf8_lossy(&output.stderr);
        assert!(diagnostic.contains("ambiguous"), "{name}: {diagnostic}");
        assert!(diagnostic.contains("Lid"), "{name}: {diagnostic}");
        assert!(diagnostic.contains("lid"), "{name}: {diagnostic}");
    }
}

fn assert_exact(output: &std::process::Output) {
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(!stderr.contains("ambiguous"), "{output:?}");
    assert!(
        !stderr.contains("/lid."),
        "exact Lid resolved to lid: {output:?}"
    );
    assert_ne!(output.status.code(), Some(4), "{output:?}");
}

fn tetrahedron() -> &'static str {
    // Closed, outward-wound tetrahedron: dynamics refuses open meshes.
    "solid t\nfacet normal 0 0 0\nouter loop\nvertex 0 0 0\nvertex 0 1 0\nvertex 1 0 0\nendloop\nendfacet\nfacet normal 0 0 0\nouter loop\nvertex 0 0 0\nvertex 1 0 0\nvertex 0 0 1\nendloop\nendfacet\nfacet normal 0 0 0\nouter loop\nvertex 0 0 0\nvertex 0 0 1\nvertex 0 1 0\nendloop\nendfacet\nfacet normal 0 0 0\nouter loop\nvertex 1 0 0\nvertex 0 1 0\nvertex 0 0 1\nendloop\nendfacet\nendsolid t\n"
}
