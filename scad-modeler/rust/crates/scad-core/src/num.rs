//! Numbers at the input boundary. Two steps kept apart: syntax (a finite number of the right
//! JSON type, or finite CLI text), then the physical range of each field. Errors name the
//! field and the value; callers report them as usage errors.
use serde_json::Value;

/// A finite JSON number. Strings, bools, null, arrays and objects are rejected like NaN or inf
/// (with `arbitrary_precision`, `1e999` has no f64 and is rejected here too).
pub fn finite(value: &Value, field: &str) -> Result<f64, String> {
    value
        .as_f64()
        .filter(|x| x.is_finite())
        .ok_or_else(|| format!("{field} must be a finite number (got {value})"))
}

/// A number this program wrote itself (check records, reports, test assertions) or a value only
/// formatted or type-dispatched: `None` when absent, not a number or not finite. Not for declared
/// input: it names no field, so a bad declaration would vanish silently; use [`finite`] there.
pub fn produced(value: &Value) -> Option<f64> {
    value.as_f64().filter(|x| x.is_finite())
}

/// Absent is `None`; anything present, null included, must pass [`finite`] (null is not a default).
pub fn optional(value: Option<&Value>, field: &str) -> Result<Option<f64>, String> {
    value.map(|value| finite(value, field)).transpose()
}

/// A list of exactly `N` finite numbers, such as `[x, y, z]`.
pub fn finite_array<const N: usize>(value: &Value, field: &str) -> Result<[f64; N], String> {
    let items = value
        .as_array()
        .filter(|items| items.len() == N)
        .ok_or_else(|| format!("{field} must be a list of {N} finite numbers (got {value})"))?;
    let mut out = [0.0; N];
    for (slot, item) in out.iter_mut().zip(items) {
        *slot = finite(item, field)?;
    }
    Ok(out)
}

/// A finite number from text: CLI flags (also usable as a clap `value_parser`).
pub fn parse_finite(text: &str) -> Result<f64, String> {
    text.trim()
        .parse::<f64>()
        .ok()
        .filter(|x| x.is_finite())
        .ok_or_else(|| format!("must be a finite number (got {text})"))
}

/// Range helpers also reject NaN and inf, so they are safe on values from any source.
/// Range: strictly positive (diameters, forces, moduli, safety factors).
pub fn positive(x: f64, field: &str) -> Result<f64, String> {
    if x.is_finite() && x > 0.0 {
        Ok(x)
    } else {
        Err(positive_error(x, field))
    }
}

/// Range: zero or more (tolerances, clearances, lengths that may vanish).
pub fn nonneg(x: f64, field: &str) -> Result<f64, String> {
    if x.is_finite() && x >= 0.0 {
        Ok(x)
    } else {
        Err(nonneg_error(x, field))
    }
}

/// Range: `lo <= x <= hi` (angles, fractions, percentages).
pub fn in_range(x: f64, field: &str, lo: f64, hi: f64) -> Result<f64, String> {
    if x.is_finite() && (lo..=hi).contains(&x) {
        Ok(x)
    } else {
        Err(in_range_error(x, field, lo, hi))
    }
}

fn positive_error(x: f64, field: &str) -> String {
    format!("{field} must be > 0 (got {x})")
}

fn nonneg_error(x: f64, field: &str) -> String {
    format!("{field} must be >= 0 (got {x})")
}

fn in_range_error(x: f64, field: &str, lo: f64, hi: f64) -> String {
    format!("{field} must be in [{lo}, {hi}] (got {x})")
}

#[cfg(kani)]
mod proofs {
    use super::*;

    #[allow(dead_code)]
    fn error_stub(_: f64, _: &str) -> String {
        String::new()
    }

    #[allow(dead_code)]
    fn range_error_stub(_: f64, _: &str, _: f64, _: f64) -> String {
        String::new()
    }

    #[kani::proof]
    #[kani::stub(positive_error, error_stub)]
    fn positive_ok_is_finite_positive_unchanged() {
        let x: f64 = kani::any();
        if let Ok(y) = positive(x, "x") {
            kani::assert(
                y.is_finite() && y > 0.0 && y == x,
                "positive result contract",
            );
        }
    }
    #[kani::proof]
    #[kani::stub(nonneg_error, error_stub)]
    fn nonneg_ok_is_finite_nonnegative_unchanged() {
        let x: f64 = kani::any();
        if let Ok(y) = nonneg(x, "x") {
            kani::assert(
                y.is_finite() && y >= 0.0 && y == x,
                "nonneg result contract",
            );
        }
    }
    #[kani::proof]
    #[kani::stub(in_range_error, range_error_stub)]
    fn in_range_ok_is_finite_in_range_unchanged() {
        let x: f64 = kani::any();
        let lo: f64 = kani::any();
        let hi: f64 = kani::any();
        if let Ok(y) = in_range(x, "x", lo, hi) {
            kani::assert(
                y.is_finite() && lo <= y && y <= hi && y == x,
                "range result contract",
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn finite_accepts_only_finite_json_numbers() {
        assert_eq!(finite(&json!(-2.5), "x"), Ok(-2.5));
        assert_eq!(finite(&json!(3), "x"), Ok(3.0));
        for bad in [
            json!("1.5"),
            json!("nan"),
            json!(true),
            json!(null),
            json!([1]),
            json!({}),
        ] {
            let err = finite(&bad, "d_mm").unwrap_err();
            assert!(err.starts_with("d_mm must be a finite number"), "{err}");
        }
        let huge: Value = serde_json::from_str("1e999").unwrap();
        assert!(finite(&huge, "x").is_err());
    }

    #[test]
    fn produced_reads_only_finite_numbers() {
        assert_eq!(produced(&json!(0.25)), Some(0.25));
        assert_eq!(produced(&json!(3)), Some(3.0));
        let huge: Value = serde_json::from_str("1e999").unwrap();
        for bad in [json!("1"), json!(null), json!(true), json!([1]), huge] {
            assert_eq!(produced(&bad), None, "{bad}");
        }
    }

    #[test]
    fn optional_accepts_absence_but_not_null_or_wrong_types() {
        assert_eq!(optional(None, "x"), Ok(None));
        assert!(optional(Some(&json!(null)), "x").is_err());
        assert_eq!(optional(Some(&json!(-1)), "x"), Ok(Some(-1.0)));
        assert!(optional(Some(&json!("1")), "x").is_err());
    }

    #[test]
    fn finite_array_checks_length_and_every_item() {
        assert_eq!(
            finite_array::<3>(&json!([1, -2, 3.5]), "at"),
            Ok([1.0, -2.0, 3.5])
        );
        assert!(finite_array::<3>(&json!([1, 2]), "at").is_err());
        assert!(finite_array::<3>(&json!([1, 2, "3"]), "at").is_err());
        assert!(finite_array::<3>(&json!("1,2,3"), "at").is_err());
    }

    #[test]
    fn parse_finite_rejects_nan_inf_and_garbage() {
        assert_eq!(parse_finite(" -0.25 "), Ok(-0.25));
        for bad in ["nan", "NaN", "inf", "-inf", "infinity", "", "1mm", "1e999"] {
            assert!(parse_finite(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn range_helpers_reject_edges_and_nan() {
        assert_eq!(positive(0.1, "f"), Ok(0.1));
        assert_eq!(positive(0.0, "f"), Err("f must be > 0 (got 0)".into()));
        assert!(positive(-1.0, "f").is_err() && positive(f64::NAN, "f").is_err());
        assert_eq!(nonneg(0.0, "t"), Ok(0.0));
        assert!(nonneg(-1e-12, "t").is_err() && nonneg(f64::NAN, "t").is_err());
        assert_eq!(in_range(90.0, "a", 0.0, 90.0), Ok(90.0));
        assert_eq!(in_range(0.0, "a", 0.0, 90.0), Ok(0.0));
        assert!(in_range(90.0001, "a", 0.0, 90.0).is_err());
        assert!(in_range(-0.1, "a", 0.0, 90.0).is_err());
        assert!(in_range(f64::NAN, "a", 0.0, 90.0).is_err());
        assert!(positive(f64::INFINITY, "f").is_err() && nonneg(f64::INFINITY, "t").is_err());
        assert!(in_range(f64::INFINITY, "a", 0.0, f64::INFINITY).is_err());
    }

    #[test]
    fn range_errors_name_the_field_and_rejected_value() {
        let nonneg_error = nonneg(-2.5, "clearance").unwrap_err();
        assert!(nonneg_error.contains("clearance"), "{nonneg_error}");
        assert!(nonneg_error.contains("-2.5"), "{nonneg_error}");

        let in_range_error = in_range(12.5, "angle", 0.0, 10.0).unwrap_err();
        assert!(in_range_error.contains("angle"), "{in_range_error}");
        assert!(in_range_error.contains("12.5"), "{in_range_error}");
    }
}
