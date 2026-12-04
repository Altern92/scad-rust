//! OpenSCAD circular facet counts and the resulting geometric error bounds.

/// OpenSCAD's small-radius short-circuit threshold (`2^-20`).
pub const GRID_FINE: f64 = 0.000_000_953_674_316_406_25;
pub const DEFAULT_FA: f64 = 12.0;
pub const DEFAULT_FS: f64 = 2.0;
pub const DEFAULT_FN: f64 = 0.0;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TessellationError {
    NonFinite,
    InvalidFa,
    InvalidFs,
    CountOverflow,
}

/// Mirrors `scad_tessellation.fragments_for_r` from the pinned Python oracle.
#[allow(clippy::cast_possible_truncation)]
pub fn fragments_for_r(r: f64, fn_: f64, fa: f64, fs: f64) -> Result<u32, TessellationError> {
    if !r.is_finite() || !fn_.is_finite() || !fa.is_finite() || !fs.is_finite() {
        return Err(TessellationError::NonFinite);
    }
    if r < GRID_FINE {
        return Ok(3);
    }
    if fn_ > 0.0 {
        let n = fn_.trunc().max(3.0);
        return if n <= f64::from(u32::MAX) {
            Ok(n as u32)
        } else {
            Err(TessellationError::CountOverflow)
        };
    }
    if fa == 0.0 {
        return Err(TessellationError::InvalidFa);
    }
    if fs == 0.0 {
        return Err(TessellationError::InvalidFs);
    }
    let raw = (360.0 / fa)
        .min(r * 2.0 * std::f64::consts::PI / fs)
        .max(5.0)
        .ceil();
    if !raw.is_finite() || raw > f64::from(u32::MAX) {
        Err(TessellationError::CountOverflow)
    } else {
        Ok(raw as u32)
    }
}

pub fn across_flats_deficit(d: f64, fn_: f64, fa: f64, fs: f64) -> Result<f64, TessellationError> {
    let n = fragments_for_r(d / 2.0, fn_, fa, fs)?;
    Ok(d * (1.0 - (std::f64::consts::PI / f64::from(n)).cos()))
}

pub fn bbox_error_bound(dim: f64, fn_: f64, fa: f64, fs: f64) -> Result<f64, TessellationError> {
    let r = dim.abs() / 2.0;
    let n = fragments_for_r(r, fn_, fa, fs)?;
    Ok(2.0 * r * (1.0 - (std::f64::consts::PI / f64::from(n)).cos()))
}
