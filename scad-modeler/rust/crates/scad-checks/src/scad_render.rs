use std::{
    env,
    fs::{self, File},
    io,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::atomic::{AtomicUsize, Ordering},
    time::{Duration, Instant},
};

static NEXT_SCRATCH: AtomicUsize = AtomicUsize::new(0);

pub(crate) struct Scratch(PathBuf);

impl Scratch {
    pub(crate) fn new() -> io::Result<Self> {
        loop {
            let id = NEXT_SCRATCH.fetch_add(1, Ordering::Relaxed);
            let path = env::temp_dir().join(format!("scad-render-{}-{id}", std::process::id()));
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

fn openscad() -> PathBuf {
    if let Some(executable) = env::var_os("OPENSCAD").filter(|exe| !exe.is_empty()) {
        return PathBuf::from(executable);
    }
    if let Some(paths) = env::var_os("PATH") {
        for dir in env::split_paths(&paths) {
            let path = dir.join(if cfg!(windows) {
                "openscad.exe"
            } else {
                "openscad"
            });
            if !path.is_file() {
                continue;
            }
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                if !path
                    .metadata()
                    .is_ok_and(|m| m.permissions().mode() & 0o111 != 0)
                {
                    continue;
                }
            }
            return path;
        }
    }
    PathBuf::from("/Applications/OpenSCAD.app/Contents/MacOS/OpenSCAD")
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

impl From<io::Error> for RenderError {
    fn from(error: io::Error) -> Self {
        Self::Io(error)
    }
}

impl Scratch {
    pub(crate) fn join(&self, name: impl AsRef<Path>) -> PathBuf {
        self.0.join(name)
    }

    pub(crate) fn render(
        &self,
        scad: &Path,
        destination: &Path,
        define: Option<&str>,
        timeout: Duration,
    ) -> Result<(), RenderError> {
        let stderr = self.join("stderr.txt");
        let log = File::create(&stderr)?;
        let mut command = Command::new(openscad());
        command.arg("-q");
        if let Some(define) = define {
            command.args(["-D", define]);
        }
        let mut child = command
            .args(["-o"])
            .arg(destination)
            .arg(scad)
            .stdout(Stdio::null())
            .stderr(log)
            .spawn()?;
        let started = Instant::now();
        let status = loop {
            if let Some(status) = child.try_wait()? {
                break status;
            }
            if started.elapsed() >= timeout {
                let _ = child.kill();
                let _ = child.wait();
                return Err(RenderError::TimedOut);
            }
            std::thread::sleep(Duration::from_millis(20));
        };
        if !status.success() || !destination.is_file() {
            let text = fs::read_to_string(stderr).unwrap_or_default();
            let tail = text.trim();
            let start = tail
                .char_indices()
                .rev()
                .nth(299)
                .map_or(0, |(index, _)| index);
            return Err(RenderError::Failed(tail[start..].to_owned()));
        }
        Ok(())
    }
}
