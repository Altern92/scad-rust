//! Embeds this checker build's identity (#109): the git commit plus a dirty flag, and the
//! `scad-check` binary version. Without git (crates.io / tarball builds) the identity is empty and
//! `build_identity()` falls back to the SHA-256 of the running executable.
use std::{env, fs, path::Path, process::Command};

fn git(dir: &Path, args: &[&str]) -> Option<String> {
    let output = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(args)
        .output()
        .ok()
        .filter(|output| output.status.success())?;
    Some(String::from_utf8(output.stdout).ok()?.trim().to_owned())
}

fn main() {
    let manifest = env::var("CARGO_MANIFEST_DIR").unwrap_or_default();
    let manifest = Path::new(&manifest);
    // Any source the checker is built from; a change reruns this script so the dirty flag is fresh.
    for input in [
        "..",
        "../../Cargo.toml",
        "../../Cargo.lock",
        "../../../formulas",
        "../../../components",
    ] {
        let path = manifest.join(input);
        if path.exists() {
            println!("cargo:rerun-if-changed={}", path.display());
        }
    }
    let mut identity = String::new();
    if let Some(sha) = git(manifest, &["rev-parse", "HEAD"]).filter(|sha| !sha.is_empty()) {
        // HEAD, the branch ref it names, packed refs and the index move on checkout and commit.
        // `--git-path` resolves them for a plain checkout and a worktree (.git is a file) alike.
        let mut watched = vec!["HEAD".to_owned(), "index".into(), "packed-refs".into()];
        watched.extend(git(manifest, &["symbolic-ref", "-q", "HEAD"]));
        for name in watched {
            if let Some(path) = git(manifest, &["rev-parse", "--git-path", &name]) {
                let path = manifest.join(path);
                if path.exists() {
                    println!("cargo:rerun-if-changed={}", path.display());
                }
            }
        }
        let dirty = git(manifest, &["status", "--porcelain"]).is_none_or(|s| !s.is_empty());
        identity = if dirty { format!("{sha}-dirty") } else { sha };
    }
    println!("cargo:rustc-env=SCAD_CHECK_GIT_IDENTITY={identity}");
    // The records carry the scad-check binary version, not this library crate's 0.1.0.
    let binary = fs::read_to_string(manifest.join("../scad-check/Cargo.toml"))
        .ok()
        .and_then(|text| {
            text.lines()
                .find_map(|line| line.trim().strip_prefix("version = \"")?.strip_suffix('"'))
                .map(str::to_owned)
        })
        .unwrap_or_else(|| env::var("CARGO_PKG_VERSION").unwrap_or_default());
    println!("cargo:rustc-env=SCAD_CHECK_BINARY_VERSION={binary}");
}
