#![deny(clippy::unwrap_used, clippy::expect_used)]

pub mod markers;
pub mod tessellation;

/// Semantic result of a checker, independent of its process exit convention.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Verdict {
    Pass,
    Fail,
    Degraded(String),
    Inconclusive(String),
    Usage(String),
}

/// Output contract shared by checkers and the CLI renderer.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Outcome {
    pub verdict: Verdict,
    pub lines: Vec<String>,
    pub stderr_lines: Vec<String>,
    pub json: Option<serde_json::Value>,
}

impl Outcome {
    #[must_use]
    pub fn new(verdict: Verdict, lines: Vec<String>) -> Self {
        Self {
            verdict,
            lines,
            stderr_lines: Vec::new(),
            json: None,
        }
    }

    #[must_use]
    pub fn with_stderr(mut self, stderr_lines: Vec<String>) -> Self {
        self.stderr_lines = stderr_lines;
        self
    }
}

/// Per-command exit-code contract. No global verdict-to-code assumptions.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ExitMap {
    pub pass: i32,
    pub fail: i32,
    pub degraded: Option<i32>,
    pub usage: i32,
    pub extra: &'static [(&'static str, i32)],
}

impl ExitMap {
    #[must_use]
    pub fn code_for(self, verdict: &Verdict) -> i32 {
        match verdict {
            Verdict::Pass => self.pass,
            Verdict::Fail => self.fail,
            Verdict::Degraded(_) => self.degraded.unwrap_or(self.fail),
            Verdict::Inconclusive(reason) => self
                .extra
                .iter()
                .find_map(|(name, code)| (*name == reason).then_some(*code))
                .unwrap_or(self.fail),
            Verdict::Usage(_) => self.usage,
        }
    }
}
