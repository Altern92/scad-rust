//! Tool-level commands: version, doctor, selftest, the MCP server and Claude Code hooks.

use crate::output::CliOutput;
use std::path::PathBuf;

pub(crate) fn version() -> CliOutput {
    CliOutput {
        stdout: format!("scad-check {}\n", env!("CARGO_PKG_VERSION")),
        stderr: String::new(),
        exit_code: 0,
        ..Default::default()
    }
}

#[derive(Debug, clap::Args)]
pub(crate) struct Doctor {
    #[arg(long)]
    json: bool,
}

impl Doctor {
    pub(crate) fn run(self) -> CliOutput {
        doctor(self.json)
    }
}

#[derive(Debug, clap::Args)]
pub(crate) struct Mcp {
    /// Project root every tool path must stay inside (default: current directory).
    #[arg(long)]
    root: Option<PathBuf>,
}

impl Mcp {
    pub(crate) fn run(self) -> CliOutput {
        let mut output = CliOutput {
            exit_code: crate::mcp::serve(self.root.as_deref()),
            ..Default::default()
        };
        // Serving until stdin closes is the only PASS; exit 4 is a usage error.
        if output.exit_code == 0 {
            output.verdict = (&scad_core::Verdict::Done).into();
        }
        output
    }
}

#[derive(Debug, clap::Args)]
pub(crate) struct Hook {
    #[command(subcommand)]
    action: HookCommand,
}

#[derive(Debug, clap::Subcommand)]
enum HookCommand {
    /// Gate session stop on validation receipts.
    StopGate,
}

impl Hook {
    pub(crate) fn run(self) -> CliOutput {
        match self.action {
            HookCommand::StopGate => CliOutput {
                stdout: crate::stop_gate::run(),
                stderr: String::new(),
                exit_code: 0,
                ..Default::default()
            },
        }
    }
}

fn doctor(json: bool) -> CliOutput {
    use std::{env, fs, process::Command};
    let candidates = [
        env::var_os("OPENSCAD"),
        Some("openscad".into()),
        Some("openscad-nightly".into()),
        Some("OpenSCAD".into()),
        Some("/Applications/OpenSCAD.app/Contents/MacOS/OpenSCAD".into()),
        Some("/Applications/OpenSCAD-nightly.app/Contents/MacOS/OpenSCAD".into()),
    ];
    let openscad = candidates.into_iter().flatten().find_map(|candidate| {
        let output = Command::new(&candidate).arg("--version").output().ok()?;
        output.status.success().then(|| {
            let version = String::from_utf8_lossy(&output.stdout).trim().to_owned();
            let help = Command::new(&candidate).arg("--help").output().ok();
            let help = help
                .map(|o| {
                    format!(
                        "{}{}",
                        String::from_utf8_lossy(&o.stdout),
                        String::from_utf8_lossy(&o.stderr)
                    )
                    .to_lowercase()
                })
                .unwrap_or_default();
            (
                candidate.to_string_lossy().into_owned(),
                if version.is_empty() {
                    String::from_utf8_lossy(&output.stderr).trim().to_owned()
                } else {
                    version
                },
                help.contains("backend"),
                help.contains("--summary"),
            )
        })
    });
    let calibration_candidates = [
        PathBuf::from("printer_profile.json"),
        PathBuf::from("calibration/printer_profile.json"),
        env::var_os("HOME")
            .map(PathBuf::from)
            .unwrap_or_default()
            .join(".config/openscad-skills/printer_profile.json"),
    ];
    let calibration = calibration_candidates.into_iter().find(|p| p.is_file());
    let today = env::var("SCAD_CHECK_TODAY")
        .ok()
        .or_else(|| {
            Command::new("date")
                .arg("+%Y-%m-%d")
                .output()
                .ok()
                .filter(|o| o.status.success())
                .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_owned())
        })
        .unwrap_or_default();
    let (cal_status, cal_reason) = match calibration {
        None => ("none", "no calibration profile".to_owned()),
        Some(path) => {
            let result = fs::read_to_string(&path)
                .ok()
                .and_then(|s| serde_json::from_str::<serde_json::Value>(&s).ok());
            match result {
                None => ("invalid", format!("{} unreadable", path.display())),
                Some(doc)
                    if doc["material"].as_str().unwrap_or("").trim().is_empty()
                        || !doc["holes"].as_array().is_some_and(|hs| {
                            !hs.is_empty()
                                && hs.iter().all(|h| {
                                    scad_core::num::finite(&h["nominal"], "nominal").is_ok()
                                        && scad_core::num::finite(&h["measured"], "measured")
                                            .is_ok()
                                })
                        }) =>
                {
                    (
                        "invalid",
                        format!("{}: invalid calibration profile", path.display()),
                    )
                }
                Some(doc) if !today.is_empty() && doc["measured"].as_str() == Some(&today) => (
                    "ok",
                    format!(
                        "{} coupon measured today",
                        doc["material"].as_str().unwrap_or("")
                    ),
                ),
                Some(doc) => (
                    "stale",
                    format!(
                        "{} measured {}",
                        path.display(),
                        doc["measured"].as_str().unwrap_or("unknown")
                    ),
                ),
            }
        }
    };
    let mut roots = env::var_os("OPENSCADPATH")
        .map(|v| env::split_paths(&v).collect::<Vec<_>>())
        .unwrap_or_default();
    let home = env::var_os("HOME").map(PathBuf::from).unwrap_or_default();
    if cfg!(target_os = "macos") {
        roots.push(home.join("Documents/OpenSCAD/libraries"));
    } else {
        roots.push(home.join(".local/share/OpenSCAD/libraries"));
        roots.push(PathBuf::from("/usr/share/openscad/libraries"));
    }
    let bosl = roots
        .iter()
        .map(|root| root.join("BOSL2").join("std.scad"))
        .find(|p| p.is_file());
    let tier = if openscad.is_none() {
        0
    } else if cal_status == "ok" {
        5
    } else {
        2
    };
    let openscad_found = openscad.is_some();
    let mut stdout = String::new();
    if json {
        stdout = serde_json::json!({"openscad": openscad.as_ref().map(|(p,v,manifold,summary)| serde_json::json!({"path":p,"version":v,"manifold":manifold,"summary":summary})), "bosl2": bosl.as_ref().map(|p|p.display().to_string()), "scad_check_version": env!("CARGO_PKG_VERSION"), "gmsh": Command::new("gmsh").arg("--version").output().ok().filter(|o|o.status.success()).map(|o|String::from_utf8_lossy(&o.stdout).trim().to_owned()), "calibration_status":cal_status,"calibration_reason":cal_reason,"max_tier":tier}).to_string()+"\n";
    } else {
        stdout.push_str("OpenSCAD\n");
        if let Some((path, version, manifold, summary)) = openscad {
            stdout.push_str(&format!(
                "  path      {path}\n  version   {version}\n  Manifold  {}\n  --summary {}\n",
                if manifold { "yes" } else { "no (older build)" },
                if summary { "yes" } else { "no" }
            ));
        } else {
            stdout.push_str("  NOT FOUND -- install it before anything else.\n");
        }
        stdout.push_str(&format!("\nBOSL2: {}\nscad-check: {}\nGmsh: {}\n\nCalibration profile: {cal_status} -- {cal_reason}\n\nHighest supportable tier: {tier}\n", bosl.map_or_else(|| "missing".to_owned(), |p| p.display().to_string()), env!("CARGO_PKG_VERSION"), if Command::new("gmsh").arg("--version").output().is_ok_and(|o|o.status.success()) {"available"} else {"missing"}));
    }
    CliOutput {
        stdout,
        stderr: String::new(),
        exit_code: if tier == 0 {
            3
        } else if cal_status != "ok" {
            2
        } else {
            0
        },
        verdict: if tier == 0 {
            (&scad_core::Verdict::Fail).into()
        } else if cal_status != "ok" {
            (&scad_core::Verdict::Degraded("calibration is not ok".into())).into()
        } else {
            let count = usize::from(openscad_found) + 1;
            (&scad_core::Checked::new(count)
                .map_or(scad_core::Verdict::Done, scad_core::Verdict::Pass))
                .into()
        },
        ..Default::default()
    }
}

pub(crate) fn selftest() -> CliOutput {
    use std::{fs, process::Command};
    const PLATE: &str = r#"// selftest plate -- generated, do not edit
use <patterns.scad>
$fa = 2; $fs = 0.3;
plate_w = 40; plate_d = 20; plate_h = 10; bore_d = 8;
// EXPECTED_BBOX: [40, 20, 10]
// EXPECTED_HOLE: [-10, 0, 5, "Z", 8]
difference() {
    translate([-plate_w/2, -plate_d/2, 0]) cube([plate_w, plate_d, plate_h]);
    translate([-10, 0, -1]) true_hole(d = bore_d, h = plate_h + 2);
    translate([10, 0, -1]) { $fa = 12; $fs = 2; cylinder(d = bore_d, h = plate_h + 2); }
}

"#;
    let openscad = std::env::var_os("OPENSCAD").unwrap_or_else(|| "openscad".into());
    let version = Command::new(&openscad).arg("--version").output();
    let Ok(version) = version else {
        return CliOutput {
            stdout: "INCONCLUSIVE: OpenSCAD is required for selftest.\n".into(),
            stderr: String::new(),
            exit_code: 5,
            ..Default::default()
        };
    };
    if !version.status.success() {
        return CliOutput {
            stdout: "INCONCLUSIVE: OpenSCAD is required for selftest.\n".into(),
            stderr: String::new(),
            exit_code: 5,
            ..Default::default()
        };
    }
    let help = Command::new(&openscad).arg("--help").output().ok();
    let capabilities = help
        .map(|o| {
            format!(
                "{}{}",
                String::from_utf8_lossy(&o.stdout),
                String::from_utf8_lossy(&o.stderr)
            )
            .to_lowercase()
        })
        .unwrap_or_default();
    let patterns = std::env::current_exe()
        .ok()
        .and_then(|exe| {
            exe.parent()
                .map(|bin| bin.join("../../openscad-cad/references/patterns.scad"))
        })
        .into_iter()
        .chain([
            PathBuf::from("openscad-cad/references/patterns.scad"),
            PathBuf::from("../openscad-cad/references/patterns.scad"),
        ])
        .chain(
            std::env::var_os("HOME")
                .map(PathBuf::from)
                .into_iter()
                .flat_map(|home| {
                    [
                        home.join(".claude/skills/openscad-cad/references/patterns.scad"),
                        home.join(".dsh/skills/openscad-cad/references/patterns.scad"),
                    ]
                }),
        )
        .find(|path| path.is_file());
    let Some(patterns) = patterns else {
        return CliOutput {
            stdout: String::new(),
            stderr: "FAIL: patterns.scad not found -- is the openscad-cad skill present?\n".into(),
            exit_code: 3,
            verdict: (&scad_core::Verdict::Fail).into(),
            ..Default::default()
        };
    };
    let dir = std::env::temp_dir().join(format!(
        "scad-selftest-{}-{}",
        std::process::id(),
        scad_core::unique_suffix()
    ));
    let source = dir.join("smoke.scad");
    let bad_source = dir.join("smoke_badbore.scad");
    let mesh = dir.join("smoke.stl");
    let pattern_copy = dir.join("patterns.scad");
    if let Err(error) = fs::create_dir_all(&dir)
        .and_then(|_| fs::copy(&patterns, &pattern_copy).map(|_| ()))
        .and_then(|_| fs::write(&source, PLATE))
        .and_then(|_| fs::write(&bad_source, PLATE.replace("[-10, 0, 5", "[10, 0, 5")))
    {
        return CliOutput {
            stdout: String::new(),
            stderr: format!("ERROR: selftest setup failed: {error}\n"),
            exit_code: 1,
            ..Default::default()
        };
    }
    let mut command = Command::new(&openscad);
    if capabilities.contains("backend") {
        command.arg("--backend=Manifold");
    }
    let rendered = command
        .args(["-o"])
        .arg(&mesh)
        .args(["--export-format=binstl"])
        .arg(&source)
        .output();
    let result = match rendered {
        Ok(output)
            if output.status.success()
                && mesh.is_file()
                && fs::metadata(&mesh).is_ok_and(|m| m.len() > 84) =>
        {
            let dims = scad_checks::dimensions::run(
                &mesh,
                &source,
                None,
                Some(2.0),
                Some(0.3),
                None,
                None,
                0.005,
            );
            let dimensions = scad_checks::dimensions::EXIT_MAP.code_for(&dims.verdict) == 0;
            let good_features = scad_checks::check_features::run(&mesh, &source, 0.05);
            let positive =
                scad_checks::check_features::EXIT_MAP.code_for(&good_features.verdict) == 0;
            let bad_features = scad_checks::check_features::run(&mesh, &bad_source, 0.05);
            let negative =
                scad_checks::check_features::EXIT_MAP.code_for(&bad_features.verdict) == 3;
            let mut stdout = format!(
                "OpenSCAD: {}\n\n1. Does patterns.scad render at all?\n  {}  true_hole() parses and renders\n\n2. Do the checkers reach the right verdicts?\n  {}  envelope check passes on a correct plate\n  {}  compensated bore passes\n  {}  UNcompensated bore fails, as it must\n\n3. OpenSCAD summary support: {}\n\n{}/4 passed\n",
                String::from_utf8_lossy(&version.stdout).trim(),
                "PASS",
                if dimensions { "PASS" } else { "FAIL" },
                if positive { "PASS" } else { "FAIL" },
                if negative { "PASS" } else { "FAIL" },
                if capabilities.contains("--summary") {
                    "supported"
                } else {
                    "not supported"
                },
                1 + usize::from(dimensions) + usize::from(positive) + usize::from(negative)
            );
            if capabilities.contains("--summary") {
                stdout.push_str("Summary support is informational; the STL export remains required for mesh checks.\n");
            }
            CliOutput {
                stdout,
                stderr: String::new(),
                exit_code: if dimensions && positive && negative {
                    0
                } else {
                    3
                },
                verdict: if dimensions && positive && negative {
                    (&scad_core::Checked::new(
                        usize::from(dimensions) + usize::from(positive) + usize::from(negative),
                    )
                    .map_or(scad_core::Verdict::Done, scad_core::Verdict::Pass))
                        .into()
                } else {
                    (&scad_core::Verdict::Fail).into()
                },
                ..Default::default()
            }
        }
        Ok(output) => CliOutput {
            stdout: String::new(),
            stderr: format!(
                "FAIL: OpenSCAD export failed: {}\n",
                String::from_utf8_lossy(&output.stderr).trim()
            ),
            exit_code: 3,
            verdict: (&scad_core::Verdict::Fail).into(),
            ..Default::default()
        },
        Err(error) => CliOutput {
            stdout: String::new(),
            stderr: format!("FAIL: could not run OpenSCAD: {error}\n"),
            exit_code: 3,
            verdict: (&scad_core::Verdict::Fail).into(),
            ..Default::default()
        },
    };
    let _ = fs::remove_dir_all(dir);
    result
}

#[cfg(test)]
mod verdict_tests {
    #[test]
    fn selftest_missing_openscad_is_explicitly_inconclusive() {
        let output = super::selftest();
        if output.stdout.contains("OpenSCAD is required") {
            assert_eq!(output.exit_code, 5);
            assert_eq!(output.verdict.name(), None);
        }
    }
}
