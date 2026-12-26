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

// Run the proof harnesses with: cargo kani -p scad-core -Z stubbing
#[cfg(kani)]
mod checked_proofs {
    use super::Checked;
    #[kani::proof]
    fn checked_new_is_nonzero() {
        let value: usize = kani::any();
        let result = Checked::new(value);
        if let Some(checked) = result {
            kani::assert(
                checked.get() != 0 && checked.get() == value,
                "checked is positive and unchanged",
            );
        }
    }
    #[kani::proof]
    fn checked_add_is_nonzero_and_monotonic() {
        let a: usize = kani::any();
        let b: usize = kani::any();
        kani::assume(a > 0 && b > 0);
        let sum = Checked::new(a).unwrap().add(Checked::new(b).unwrap()).get();
        kani::assert(
            sum != 0 && sum >= a && sum >= b,
            "checked add is positive and monotonic",
        );
    }
}

#[cfg(test)]
mod component_registry;

/// Semantic result of a checker, independent of its process exit convention.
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
    fn reason_matches(name: &str, reason: &str) -> bool {
        name == reason
    }

    #[must_use]
    pub fn code_for(self, verdict: &Verdict) -> i32 {
        match verdict {
            Verdict::Pass(_) | Verdict::Done => self.pass,
            Verdict::Fail => self.fail,
            Verdict::Degraded(_) => self.degraded.unwrap_or(self.fail),
            Verdict::Inconclusive(reason) => self
                .extra
                .iter()
                .find_map(|(name, code)| Self::reason_matches(name, reason).then_some(*code))
                .unwrap_or(self.fail),
            Verdict::NotApplicable(reason) => self
                .extra
                .iter()
                .find_map(|(name, code)| Self::reason_matches(name, reason).then_some(*code))
                .unwrap_or(self.fail),
            Verdict::Usage(_) => self.usage,
        }
    }
}

#[cfg(kani)]
mod exit_map_proofs {
    use super::{Checked, ExitMap, Verdict};

    #[allow(dead_code)]
    fn any_reason_match(_: &str, _: &str) -> bool {
        kani::any()
    }

    #[kani::proof]
    #[kani::stub(ExitMap::reason_matches, any_reason_match)]
    fn only_success_verdicts_return_pass_code() {
        let pass: i32 = kani::any();
        let fail: i32 = kani::any();
        let degraded: i32 = kani::any();
        let has_degraded: bool = kani::any();
        let usage: i32 = kani::any();
        let extras: [i32; 6] = kani::any();
        kani::assume(pass != fail && pass != usage);
        kani::assume(!has_degraded || pass != degraded);
        for code in extras {
            kani::assume(pass != code);
        }
        let extra = Box::leak(Box::new([
            ("e0", extras[0]),
            ("e1", extras[1]),
            ("e2", extras[2]),
            ("e3", extras[3]),
            ("e4", extras[4]),
            ("e5", extras[5]),
        ]));
        let map = ExitMap {
            pass,
            fail,
            degraded: has_degraded.then_some(degraded),
            usage,
            extra,
        };
        let code = |v: Verdict| map.code_for(&v);
        kani::assert(code(Verdict::Fail) != pass, "fail code differs");
        kani::assert(
            code(Verdict::Degraded(String::new())) != pass,
            "degraded code differs",
        );
        kani::assert(
            code(Verdict::Usage(String::new())) != pass,
            "usage code differs",
        );
        kani::assert(
            code(Verdict::Inconclusive("e0".into())) != pass,
            "extra code differs",
        );
        kani::assert(
            code(Verdict::NotApplicable("e1".into())) != pass,
            "extra code differs",
        );
        kani::assert(
            code(Verdict::Inconclusive("e2".into())) != pass,
            "extra code differs",
        );
        kani::assert(
            code(Verdict::Inconclusive("e3".into())) != pass,
            "extra code differs",
        );
        kani::assert(
            code(Verdict::Inconclusive("e4".into())) != pass,
            "extra code differs",
        );
        kani::assert(
            code(Verdict::Inconclusive("e5".into())) != pass,
            "extra code differs",
        );
        kani::assert(
            code(Verdict::NotApplicable("unknown".into())) != pass,
            "unknown extra falls back to fail",
        );
        kani::assert(
            code(Verdict::Inconclusive("unknown".into())) != pass,
            "unknown extra falls back to fail",
        );
        kani::assert(
            code(Verdict::Pass(Checked::new(1).unwrap())) == pass,
            "pass maps to pass code",
        );
        kani::assert(code(Verdict::Done) == pass, "done maps to pass code");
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
