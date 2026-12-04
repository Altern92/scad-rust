#[cfg(unix)]
#[test]
fn slicer_oracle_stub_matches_reference_missed_and_flattens_profiles()
-> Result<(), Box<dyn std::error::Error>> {
    use std::{fs, os::unix::fs::PermissionsExt, process::Command};

    let root = std::env::temp_dir().join(format!("slicer-oracle-cli-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    for kind in ["machine", "process", "filament"] {
        fs::create_dir_all(root.join("profiles").join(kind))?;
        fs::write(
            root.join("profiles").join(kind).join("base.json"),
            r#"{"inherited":"yes","enable_support":"0"}"#,
        )?;
    }
    for (kind, name) in [("machine", "M"), ("process", "P"), ("filament", "F")] {
        fs::write(
            root.join("profiles")
                .join(kind)
                .join(format!("{name}.json")),
            r#"{"inherits":"base","leaf":"yes"}"#,
        )?;
    }
    let stl = root.join("cube.stl");
    fs::write(
        &stl,
        r#"solid cube
facet normal 0 0 -1
outer loop
vertex 0 0 0
vertex 0 1 0
vertex 1 1 0
endloop
endfacet
facet normal 0 0 -1
outer loop
vertex 0 0 0
vertex 1 1 0
vertex 1 0 0
endloop
endfacet
facet normal 0 0 1
outer loop
vertex 0 0 1
vertex 1 1 1
vertex 0 1 1
endloop
endfacet
facet normal 0 0 1
outer loop
vertex 0 0 1
vertex 1 0 1
vertex 1 1 1
endloop
endfacet
endsolid cube
"#,
    )?;
    let capture = root.join("process_seen.json");
    let stub = root.join("slicer-stub.sh");
    fs::write(
        &stub,
        r#"#!/bin/sh
out=""; settings=""
while [ "$#" -gt 0 ]; do
  case "$1" in
    --outputdir) out=$2; shift;;
    --load-settings) settings=$2; shift;;
    --load-filaments|--slice) shift;;
  esac
  shift
done
process=${settings#*;}
cp "$process" "$PROFILE_CAPTURE"
printf '{"sliced_plates":[{"feature_type_times":{"Support":20,"Outer wall":10}}]}' > "$out/result.json"
"#,
    )?;
    let mut permissions = fs::metadata(&stub)?.permissions();
    permissions.set_mode(0o755);
    fs::set_permissions(&stub, permissions)?;
    let output = Command::new(env!("CARGO_BIN_EXE_scad-check"))
        .arg("slicer-oracle")
        .arg(&stl)
        .args(["--machine", "M", "--process", "P", "--filament", "F"])
        .env("SLICER_BIN", &stub)
        .env("SLICER_PROFILES", root.join("profiles"))
        .env("PROFILE_CAPTURE", &capture)
        .output()?;
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(3), "{stdout}\n{stderr}");
    assert!(
        stdout.contains("MISSED   cube.stl: slicer support 20.0 s"),
        "{stdout}"
    );
    assert!(
        stdout.contains("SLICER_ORACLE: 1 part(s), 1 missed"),
        "{stdout}"
    );
    let process: serde_json::Value = serde_json::from_slice(&fs::read(capture)?)?;
    assert_eq!(process["inherited"], "yes");
    assert_eq!(process["leaf"], "yes");
    assert_eq!(process["enable_support"], "1");
    fs::remove_dir_all(root)?;
    Ok(())
}
