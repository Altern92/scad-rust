use regex::Regex;
use scad_core::{Checked, ExitMap, Outcome, Verdict};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::env;
use std::ffi::{OsStr, OsString};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

pub const EXIT_MAP: ExitMap = ExitMap {
    pass: 0,
    fail: 5,
    degraded: None,
    usage: 2,
    extra: &[("io", 1)],
};

const LIBRARIES: &[(&str, &str)] = &[
    ("BOSL2", "std.scad"),
    ("MCAD", "involute_gears.scad"),
    ("NopSCADlib", "core.scad"),
    ("Round-Anything", "polyround.scad"),
    ("dotSCAD", "src/line2d.scad"),
];
const INSTALL_OPENSCAD: &str =
    "  fix: install OpenSCAD and put it on PATH, or set OPENSCAD=/path/to/openscad";

pub(crate) static LIB_INCLUDE: LazyLock<Regex> =
    LazyLock::new(|| crate::static_regex(r"(?m)^\s*(?:include|use)\s*<\s*([^/>]+)/"));
pub(crate) static BOSL_VERSION: LazyLock<Regex> = LazyLock::new(|| {
    crate::static_regex(r"BOSL_VERSION\s*=\s*\[\s*([0-9]+)\s*,\s*([0-9]+)\s*,\s*([0-9]+)\s*\]")
});

#[derive(Clone, Copy)]
pub enum Mode {
    Check,
    WriteLock,
    LibrariesJson,
}

pub fn library_roots(search: Option<&OsStr>, user: Option<&OsStr>) -> Vec<PathBuf> {
    let mut roots: Vec<_> = search.into_iter().flat_map(env::split_paths).collect();
    roots.retain(|path| !path.as_os_str().is_empty());
    if let Some(user) = user {
        let standard = if cfg!(target_os = "macos") {
            "Documents/OpenSCAD/libraries"
        } else {
            ".local/share/OpenSCAD/libraries"
        };
        roots.push(Path::new(user).join(standard));
    }
    if !cfg!(target_os = "macos") {
        roots.push(PathBuf::from("/usr/share/openscad/libraries"));
    }
    roots.retain(|path| path.is_dir());
    roots
}

fn scad_paths(root: &Path, skip_build: bool) -> Vec<PathBuf> {
    let mut folders = vec![root.to_path_buf()];
    let mut files = Vec::new();
    while let Some(folder) = folders.pop() {
        let Ok(entries) = fs::read_dir(folder) else {
            continue;
        };
        for entry in entries.flatten() {
            let name = entry.file_name();
            if name.to_string_lossy().starts_with('.') || (skip_build && name == "build") {
                continue;
            }
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            let path = entry.path();
            if kind.is_dir() {
                folders.push(path);
            } else if name.to_string_lossy().ends_with(".scad") {
                files.push(path);
            }
        }
    }
    files.sort();
    files
}

fn project_libraries(project: &Path) -> Vec<(String, PathBuf)> {
    let mut used = Vec::new();
    for path in scad_paths(project, true) {
        let Ok(data) = fs::read(&path) else { continue };
        for capture in LIB_INCLUDE.captures_iter(&String::from_utf8_lossy(&data)) {
            let name = &capture[1];
            if LIBRARIES.iter().any(|(lib, _)| *lib == name)
                && !used.iter().any(|(lib, _)| lib == name)
            {
                used.push((
                    name.to_owned(),
                    path.strip_prefix(project).unwrap_or(&path).to_path_buf(),
                ));
            }
        }
    }
    used
}

fn library_identity(name: &str, path: &Path) -> io::Result<String> {
    if name == "BOSL2"
        && let Ok(version) = fs::read_to_string(path.join("version.scad"))
        && let Some(captures) = BOSL_VERSION.captures(&version)
    {
        return Ok(format!(
            "{}.{}.{}",
            &captures[1], &captures[2], &captures[3]
        ));
    }
    let mut hash = Sha256::new();
    for file in scad_paths(path, false) {
        let relative = file.strip_prefix(path).unwrap_or(&file);
        hash.update(relative.as_os_str().as_encoded_bytes());
        hash.update([0]);
        hash.update(fs::read(file)?);
    }
    let digest = format!("{:x}", hash.finalize());
    Ok(format!("tree:{}", &digest[..12]))
}

fn library_path(roots: &[PathBuf], name: &str) -> Option<PathBuf> {
    library_marker(name)?;
    roots
        .iter()
        .map(|root| root.join(name))
        .find(|path| path.is_dir())
}

fn library_marker(name: &str) -> Option<&'static str> {
    LIBRARIES
        .iter()
        .find_map(|(lib, marker)| (*lib == name).then_some(*marker))
}

fn installed_identity(name: &str, path: Option<&Path>) -> io::Result<Option<String>> {
    if let (Some(path), Some(marker)) = (path, library_marker(name))
        && path.join(marker).is_file()
    {
        return library_identity(name, path).map(Some);
    }
    Ok(None)
}

fn locked_libraries(project: &Path) -> Vec<(String, String)> {
    let Ok(contents) = fs::read_to_string(project.join("libs.lock")) else {
        return Vec::new();
    };
    let mut locks: Vec<(String, String)> = Vec::new();
    for line in contents.lines() {
        let uncommented = line.split('#').next().unwrap_or_default();
        let mut fields = uncommented.split_whitespace();
        let (Some(name), Some(version), None) = (fields.next(), fields.next(), fields.next())
        else {
            continue;
        };
        if let Some((_, current)) = locks.iter_mut().find(|(lib, _)| lib == name) {
            *current = version.into();
        } else {
            locks.push((name.into(), version.into()));
        }
    }
    locks
}

fn executable(path: &Path) -> bool {
    let Ok(metadata) = path.metadata() else {
        return false;
    };
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        metadata.is_file() && metadata.permissions().mode() & 0o111 != 0
    }
    #[cfg(not(unix))]
    {
        metadata.is_file()
    }
}

fn openscad_available(name: &OsStr, search: Option<&OsStr>) -> bool {
    let path = Path::new(name);
    if path
        .parent()
        .is_some_and(|parent| !parent.as_os_str().is_empty())
    {
        return executable(path);
    }
    search.into_iter().flat_map(env::split_paths).any(|root| {
        let file = root.join(path);
        executable(&file)
    })
}

fn evaluate(
    project: &Path,
    openscad: &OsStr,
    mode: Mode,
    roots: &[PathBuf],
    search: Option<&OsStr>,
    runtime: &Path,
) -> io::Result<Outcome> {
    let used = project_libraries(project);
    let mut checked = usize::from(!matches!(mode, Mode::LibrariesJson)) + used.len();
    let mut identities = BTreeMap::new();
    let mut problems = Vec::new();
    if !matches!(mode, Mode::LibrariesJson) && !openscad_available(openscad, search) {
        problems.push(format!(
            "OpenSCAD not found ({})\n{INSTALL_OPENSCAD}",
            openscad.to_string_lossy()
        ));
    }
    for (name, source) in used {
        let path = library_path(roots, &name);
        if let Some(identity) = installed_identity(&name, path.as_deref())? {
            identities.insert(name, identity);
        } else if !matches!(mode, Mode::LibrariesJson) {
            let status = match (path, library_marker(&name)) {
                (Some(_), Some(marker)) => format!(
                    "incomplete (directory exists but {marker} is missing -- this is NOT a working install)"
                ),
                _ => "missing (not in any OpenSCAD library path)".into(),
            };
            problems.push(format!(
                "library {name} is included by {} but is {status}\n  fix: install {name} into ~/Documents/OpenSCAD/libraries (macOS) or set OPENSCADPATH",
                source.display()
            ));
        }
    }
    if matches!(mode, Mode::LibrariesJson) {
        return Ok(Outcome::new(
            Verdict::Done,
            vec![serde_json::to_string(&identities)?],
        ));
    }
    if matches!(mode, Mode::WriteLock) {
        let mut lock = String::from(
            "# library versions this project was validated with (env_gate.py --write-lock)\n",
        );
        for (name, identity) in &identities {
            use std::fmt::Write;
            let _ = writeln!(lock, "{name} {identity}");
        }
        fs::write(project.join("libs.lock"), lock)?;
    }
    for (name, want) in locked_libraries(project) {
        checked += 1;
        let path = library_path(roots, &name);
        let have = match identities.get(&name) {
            Some(identity) => identity.clone(),
            None => installed_identity(&name, path.as_deref())?.unwrap_or_else(|| "missing".into()),
        };
        if have != want {
            let location = path
                .as_ref()
                .map_or_else(|| "None".into(), |p| p.display().to_string());
            problems.push(format!(
                "library {name} is {have} at {location}, but libs.lock wants {want}\n  fix: install {name} {want} first on the library path (git checkout in the clone), or re-validate and re-lock with --write-lock if the change is intended"
            ));
        }
    }
    let mut lines = vec![format!("ENV rust={}", runtime.display())];
    if problems.is_empty() {
        lines.push("CHECK_RESULT env=PASS".into());
        return Ok(Outcome::new(
            Checked::new(checked).map_or(Verdict::Done, Verdict::Passed),
            lines,
        ));
    }
    lines.push("CHECK_RESULT env=FAIL".into());
    lines.extend(
        problems
            .into_iter()
            .map(|problem| format!("ENV_FAIL: {problem}")),
    );
    lines.push(
        "STOP: no check result below would be about the geometry. Fix the environment and re-run."
            .into(),
    );
    Ok(Outcome::new(Verdict::Fail, lines))
}

pub fn run(project: &Path, openscad: Option<OsString>, mode: Mode) -> Outcome {
    let openscad = openscad
        .or_else(|| env::var_os("OPENSCAD"))
        .unwrap_or_else(|| "openscad".into());
    let home = env::home_dir();
    let roots = library_roots(
        env::var_os("OPENSCADPATH").as_deref(),
        home.as_deref().map(Path::as_os_str),
    );
    let result = env::current_exe().and_then(|runtime| {
        evaluate(
            project,
            &openscad,
            mode,
            &roots,
            env::var_os("PATH").as_deref(),
            &runtime,
        )
    });
    match result {
        Ok(outcome) => outcome,
        Err(error) => Outcome::new(Verdict::Inconclusive("io".into()), Vec::new()).with_stderr(
            vec![format!("ERROR: cannot complete environment gate: {error}")],
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    static NEXT_TEST: AtomicUsize = AtomicUsize::new(0);

    struct Scratch(PathBuf);

    impl Scratch {
        fn new() -> io::Result<Self> {
            let id = NEXT_TEST.fetch_add(1, Ordering::Relaxed);
            let path = env::temp_dir().join(format!("scad-env-gate-{}-{id}", std::process::id()));
            fs::create_dir(&path)?;
            Ok(Self(path))
        }

        fn write(&self, name: &str, content: &str) -> io::Result<()> {
            let path = self.0.join(name);
            if let Some(parent) = path.parent() {
                fs::create_dir_all(parent)?;
            }
            fs::write(path, content)
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn env_gate_usage_reports_missing_openscad_and_skips_generated_scad() -> io::Result<()> {
        let scratch = Scratch::new()?;
        scratch.write("build/model.scad", "include <BOSL2/std.scad>\n")?;
        let gate = evaluate(
            &scratch.0,
            OsStr::new("no-such-openscad"),
            Mode::Check,
            &[],
            None,
            Path::new("/native/scad-check"),
        )?;
        assert_eq!(EXIT_MAP.code_for(&gate.verdict), 5);
        assert_eq!(gate.lines[1], "CHECK_RESULT env=FAIL");
        assert!(gate.lines[2].contains("OpenSCAD not found"));
        assert_eq!(gate.lines.len(), 4);
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn env_gate_count_includes_tool_and_used_library() -> io::Result<()> {
        use std::os::unix::fs::PermissionsExt;

        let scratch = Scratch::new()?;
        scratch.write("project/assembly.scad", "include <BOSL2/std.scad>\n")?;
        scratch.write("libs/BOSL2/std.scad", "// standard\n")?;
        scratch.write("libs/BOSL2/version.scad", "BOSL_VERSION = [2, 0, 750];\n")?;
        let openscad = scratch.0.join("openscad");
        fs::write(&openscad, "#!/bin/sh\nexit 0\n")?;
        fs::set_permissions(&openscad, fs::Permissions::from_mode(0o755))?;
        let project = scratch.0.join("project");
        let roots = [scratch.0.join("libs")];
        let outcome = evaluate(
            &project,
            openscad.as_os_str(),
            Mode::Check,
            &roots,
            None,
            Path::new("/native/scad-check"),
        )?;
        assert_eq!(
            outcome.verdict,
            Checked::new(2).map_or(Verdict::Done, Verdict::Passed)
        );
        Ok(())
    }

    #[test]
    fn env_gate_lists_library_versions_and_fails_on_lock_mismatch() -> io::Result<()> {
        let scratch = Scratch::new()?;
        scratch.write("project/assembly.scad", "include <BOSL2/std.scad>\n")?;
        scratch.write("libs/BOSL2/std.scad", "// standard\n")?;
        scratch.write("libs/BOSL2/version.scad", "BOSL_VERSION = [2, 0, 750];\n")?;
        scratch.write("project/libs.lock", "BOSL2 2.0.782 # stale\n")?;
        let project = scratch.0.join("project");
        let roots = [scratch.0.join("libs")];
        let json = evaluate(
            &project,
            OsStr::new("missing"),
            Mode::LibrariesJson,
            &roots,
            None,
            Path::new("/native/scad-check"),
        )?;
        assert_eq!(EXIT_MAP.code_for(&json.verdict), 0);
        assert_eq!(json.lines, [r#"{"BOSL2":"2.0.750"}"#]);
        let gate = evaluate(
            &project,
            OsStr::new("missing"),
            Mode::Check,
            &roots,
            None,
            Path::new("/native/scad-check"),
        )?;
        assert_eq!(EXIT_MAP.code_for(&gate.verdict), 5);
        assert!(
            gate.lines
                .iter()
                .any(|line| line.contains("but libs.lock wants 2.0.782"))
        );
        Ok(())
    }
}
