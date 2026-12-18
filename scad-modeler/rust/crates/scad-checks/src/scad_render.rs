use std::{
    env, fs, io,
    path::{Path, PathBuf},
    process::Command,
    sync::atomic::{AtomicUsize, Ordering},
    time::Duration,
};

static NEXT_SCRATCH: AtomicUsize = AtomicUsize::new(0);

pub(crate) struct Scratch(PathBuf);

impl Scratch {
    pub(crate) fn new() -> io::Result<Self> {
        Self::new_in(&env::temp_dir())
    }

    pub(crate) fn new_under_project_build(project: &Path) -> io::Result<Self> {
        let parent = crate::validate::build_directory(project);
        crate::validate::guard_build_path(project, &parent)?;
        fs::create_dir_all(&parent)?;
        Self::new_in(&parent)
    }

    fn new_in(parent: &Path) -> io::Result<Self> {
        loop {
            let id = NEXT_SCRATCH.fetch_add(1, Ordering::Relaxed);
            let path = parent.join(format!("scad-render-{}-{id}", std::process::id()));
            let builder = fs::DirBuilder::new();
            #[cfg(unix)]
            let builder = {
                use std::os::unix::fs::DirBuilderExt;
                let mut builder = builder;
                builder.mode(0o700);
                builder
            };
            match builder.create(&path) {
                Ok(()) => return Ok(Self(path)),
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(error) => return Err(error),
            }
        }
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn trim_fraction(value: &str) -> &str {
    if value.contains('.') {
        value.trim_end_matches('0').trim_end_matches('.')
    } else {
        value
    }
}

pub(crate) fn general_six(diameter: f64) -> String {
    significant(diameter, 6)
}

pub(crate) fn significant(value: f64, digits: u32) -> String {
    let precision = (digits - 1) as usize;
    let scientific = format!("{value:.precision$e}");
    let Some((mantissa, exponent)) = scientific.split_once('e') else {
        return scientific;
    };
    let exponent: i32 = exponent.parse().unwrap_or(0);
    if (-4..digits as i32).contains(&exponent) {
        let decimals = (digits as i32 - 1 - exponent) as usize;
        let fixed = format!("{value:.decimals$}");
        trim_fraction(&fixed).to_owned()
    } else {
        format!("{}e{exponent:+03}", trim_fraction(mantissa))
    }
}

pub(crate) enum RenderError {
    Io(io::Error),
    TimedOut,
    Failed(String),
}

fn failure_detail(stderr: &str, status: std::process::ExitStatus) -> String {
    let tail = stderr.trim();
    if tail.is_empty() {
        return format!("OpenSCAD exited with {status}");
    }
    let start = tail
        .char_indices()
        .rev()
        .nth(299)
        .map_or(0, |(index, _)| index);
    tail[start..].to_owned()
}

impl From<io::Error> for RenderError {
    fn from(error: io::Error) -> Self {
        Self::Io(error)
    }
}

impl Scratch {
    pub(crate) fn join(&self, name: impl AsRef<Path>) -> PathBuf {
        self.0.join(name)
    }

    /// Keep a scratch render when a validation record refers to its measured mesh.
    pub(crate) fn keep(self) {
        std::mem::forget(self);
    }

    pub(crate) fn render(
        &self,
        scad: &Path,
        destination: &Path,
        define: Option<&str>,
        timeout: Duration,
    ) -> Result<(), RenderError> {
        let defines = define.into_iter().map(str::to_owned).collect::<Vec<_>>();
        self.render_many(scad, destination, &defines, timeout)
    }

    pub(crate) fn render_many(
        &self,
        scad: &Path,
        destination: &Path,
        defines: &[String],
        timeout: Duration,
    ) -> Result<(), RenderError> {
        let stderr = self.join("stderr.txt");
        let mut command = Command::new(crate::process::openscad());
        command.arg("-q");
        for define in defines {
            command.args(["-D", define]);
        }
        let output = crate::process::run_with_timeout(
            command.args(["-o"]).arg(destination).arg(scad),
            timeout,
        )
        .map_err(|error| match error {
            crate::process::RunError::Io(error) => RenderError::Io(error),
            crate::process::RunError::TimedOut => RenderError::TimedOut,
        })?;
        fs::write(&stderr, &output.stderr)?;
        let status = output.status;
        if output.truncated || !status.success() || !destination.is_file() {
            let text = fs::read_to_string(stderr).unwrap_or_default();
            return Err(RenderError::Failed(failure_detail(&text, status)));
        }
        Ok(())
    }

    /// Export OpenSCAD's evaluated CSG tree without invoking a mesh backend.
    pub(crate) fn export_csg(
        &self,
        scad: &Path,
        destination: &Path,
        defines: &[String],
        timeout: Duration,
    ) -> Result<(), RenderError> {
        let stderr = self.join("stderr.txt");
        let mut command = Command::new(crate::process::openscad());
        command.arg("-q");
        for define in defines {
            command.arg("-D").arg(define);
        }
        let output =
            crate::process::run_with_timeout(command.arg("-o").arg(destination).arg(scad), timeout)
                .map_err(|error| match error {
                    crate::process::RunError::Io(error) => RenderError::Io(error),
                    crate::process::RunError::TimedOut => RenderError::TimedOut,
                })?;
        fs::write(&stderr, &output.stderr)?;
        if output.truncated || !output.status.success() || !destination.is_file() {
            let text = fs::read_to_string(stderr).unwrap_or_default();
            return Err(RenderError::Failed(failure_detail(&text, output.status)));
        }
        Ok(())
    }
}

#[cfg(test)]
mod scratch_tests {
    use super::*;
    static BUILD_OVERRIDE_TEST_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

    #[test]
    fn project_scratch_is_created_under_guarded_build_directory() {
        let _guard = BUILD_OVERRIDE_TEST_LOCK.lock().unwrap();
        let root = env::temp_dir().join(format!("scad-scratch-{}", scad_core::unique_suffix()));
        fs::create_dir_all(&root).unwrap();
        let scratch = Scratch::new_under_project_build(&root).unwrap();
        assert!(scratch.0.starts_with(root.join("build")));
        drop(scratch);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn project_scratch_honors_build_directory_override() {
        let _guard = BUILD_OVERRIDE_TEST_LOCK.lock().unwrap();
        let root = env::temp_dir().join(format!(
            "scad-build-override-{}",
            scad_core::unique_suffix()
        ));
        fs::create_dir_all(&root).unwrap();
        let previous =
            crate::validate::replace_build_dir_override_for_test(Some(PathBuf::from("artifacts")));
        let scratch = Scratch::new_under_project_build(&root).unwrap();
        assert!(scratch.0.starts_with(root.join("artifacts")));
        drop(scratch);
        crate::validate::replace_build_dir_override_for_test(previous);
        fs::remove_dir_all(root).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn empty_stderr_failure_reports_exit_status() {
        let status = std::process::Command::new("sh")
            .args(["-c", "exit 17"])
            .status()
            .unwrap();
        assert!(failure_detail("", status).contains("17"));
    }
}
