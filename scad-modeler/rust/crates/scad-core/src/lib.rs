pub mod components;
pub mod convergence;
pub mod formula;
pub mod frame;
pub mod manufacturing_profiles;
pub mod markers;
pub mod materials;
pub mod model;
pub mod num;
pub mod record;
pub mod tessellation;
pub mod units;

/// Minimum length for a human approval quote.
pub const MIN_QUOTE: usize = 8;

/// A positive count of judged items.
///
/// ```
/// use scad_core::Checked;
/// let count = Checked::new(1).unwrap();
/// assert_eq!(count.get(), 1);
/// ```
///
/// ```compile_fail
/// use scad_core::Checked;
/// let _count = Checked(std::num::NonZeroUsize::new(1).unwrap());
/// ```
///
/// ```
/// use scad_core::{Checked, Verdict};
/// let _verdict = Verdict::Pass(Checked::new(1).unwrap());
/// ```
///
/// ```compile_fail
/// use scad_core::Verdict;
/// let _verdict: Verdict = Verdict::Pass;
/// ```
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Checked(std::num::NonZeroUsize);

impl Checked {
    /// Creates a checked count, rejecting zero.
    #[must_use]
    pub const fn new(value: usize) -> Option<Self> {
        match std::num::NonZeroUsize::new(value) {
            Some(value) => Some(Self(value)),
            None => None,
        }
    }

    /// Returns the number of judged items.
    #[must_use]
    pub const fn get(self) -> usize {
        self.0.get()
    }

    /// Adds two counts without overflowing or producing zero.
    #[must_use]
    pub const fn add(self, other: Self) -> Self {
        let sum = self.get().saturating_add(other.get());
        // Both inputs are positive, so saturating addition cannot produce zero.
        Self(match std::num::NonZeroUsize::new(sum) {
            Some(value) => value,
            None => std::num::NonZeroUsize::MIN,
        })
    }
}

#[cfg(test)]
mod component_registry;

/// Semantic result of a checker, independent of its process exit convention.
/// A non-zero number of items that were actually judged.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Checked(std::num::NonZeroUsize);

impl Checked {
    #[must_use]
    pub const fn new(count: usize) -> Option<Self> {
        match std::num::NonZeroUsize::new(count) {
            Some(count) => Some(Self(count)),
            None => None,
        }
    }

    #[must_use]
    pub const fn get(self) -> usize {
        self.0.get()
    }

    #[must_use]
    pub const fn add(self, other: Self) -> Self {
        match Self::new(self.get() + other.get()) {
            Some(count) => count,
            None => unreachable!(),
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Verdict {
    Pass(Checked),
    Done,
    Fail,
    Degraded(String),
    Inconclusive(String),
    /// The check's subject is absent or not declared, so no assessment applies.
    NotApplicable(String),
    Usage(String),
}

impl Verdict {
    /// Whether this verdict represents a successful judgment.
    #[must_use]
    pub const fn is_pass(&self) -> bool {
        matches!(self, Self::Pass(_))
    }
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

/// Per-command exit-code contract: PASS=0, not checked=2, FAIL=3, usage=4,
/// inconclusive=5, crash=1; some commands keep legacy codes (`scad-check list --exit-map`).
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
            Verdict::Pass(_) | Verdict::Done => self.pass,
            Verdict::Fail => self.fail,
            Verdict::Degraded(_) => self.degraded.unwrap_or(self.fail),
            Verdict::Inconclusive(reason) => self
                .extra
                .iter()
                .find_map(|(name, code)| (*name == reason).then_some(*code))
                .unwrap_or(self.fail),
            Verdict::NotApplicable(reason) => self
                .extra
                .iter()
                .find_map(|(name, code)| (*name == reason).then_some(*code))
                .unwrap_or(self.fail),
            Verdict::Usage(_) => self.usage,
        }
    }
}

/// Process-unique suffix for scratch paths: wall-clock nanoseconds plus a counter.
/// macOS clocks tick in microseconds, so the time alone repeats between parallel tests.
pub fn unique_suffix() -> String {
    static COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let n = COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    // nextest runs every test in its own process, so the counter alone repeats across processes and
    // macOS clocks tick in microseconds: the pid keeps simultaneous tests out of each other's dirs.
    format!("{}-{nanos}-{n}", std::process::id())
}

#[cfg(test)]
mod tests {
    use super::Checked;

    #[test]
    fn checked_rejects_zero_and_preserves_positive_counts() {
        assert_eq!(Checked::new(0), None);
        assert_eq!(Checked::new(3).unwrap().get(), 3);
        assert_eq!(
            Checked::new(2).unwrap().add(Checked::new(4).unwrap()).get(),
            6
        );
    }

    #[test]
    fn unique_suffix_names_the_process_so_parallel_test_processes_never_share_a_dir() {
        let a = unique_suffix();
        assert!(a.starts_with(&format!("{}-", std::process::id())), "{a}");
        assert_ne!(a, unique_suffix());
    }
    use super::{Checked, ExitMap, Verdict, unique_suffix};

    #[test]
    fn checked_rejects_zero_and_saturates_addition() {
        assert_eq!(Checked::new(0), None);
        let max = Checked::new(usize::MAX).unwrap();
        assert_eq!(max.add(Checked::new(1).unwrap()).get(), usize::MAX);
    }

    #[test]
    fn verdict_is_pass_excludes_done() {
        assert!(Verdict::Pass(Checked::new(1).unwrap()).is_pass());
        assert!(!Verdict::Done.is_pass());
    }

    #[test]
    fn unique_suffix_never_repeats_within_a_process() {
        let mut seen = std::collections::HashSet::new();
        assert!((0..10_000).all(|_| seen.insert(unique_suffix())));
    }

    #[test]
    fn not_applicable_uses_the_command_specific_extra_code() {
        let map = ExitMap {
            pass: 0,
            fail: 3,
            degraded: None,
            usage: 4,
            extra: &[("none", 0)],
        };
        assert_eq!(map.code_for(&Verdict::NotApplicable("none".into())), 0);
        assert_eq!(map.code_for(&Verdict::NotApplicable("unknown".into())), 3);
    }
}
