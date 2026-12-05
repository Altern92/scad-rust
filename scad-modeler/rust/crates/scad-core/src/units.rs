//! Physical quantities with their unit fixed by type: Length (mm), Angle (deg), Force (N),
//! Stress (MPa). Only same-type values add or subtract, so mm + N does not compile.
//! Constructors reject NaN and inf; inner loops keep plain f64 via `.get()`.
//!
//! ```compile_fail
//! use scad_core::units::{Force, Length};
//! fn expects_length(_: Length) {}
//! expects_length(Force::new(1.0).unwrap());
//! ```
use std::ops::{Add, Mul, Sub};

macro_rules! quantity {
    ($(#[$doc:meta])* $name:ident, $unit:literal) => {
        $(#[$doc])*
        #[derive(Clone, Copy, Debug, PartialEq, PartialOrd)]
        pub struct $name(f64);

        impl $name {
            #[doc = concat!("A finite value in ", $unit, "; NaN and inf are rejected.")]
            pub fn new(value: f64) -> Result<Self, String> {
                if value.is_finite() {
                    Ok(Self(value))
                } else {
                    Err(format!(
                        concat!(stringify!($name), " must be a finite number of ", $unit, " (got {})"),
                        value
                    ))
                }
            }

            #[doc = concat!("The value in ", $unit, ".")]
            #[must_use]
            pub fn get(self) -> f64 {
                self.0
            }
        }

        impl Add for $name {
            type Output = Self;
            fn add(self, other: Self) -> Self {
                Self(self.0 + other.0)
            }
        }

        impl Sub for $name {
            type Output = Self;
            fn sub(self, other: Self) -> Self {
                Self(self.0 - other.0)
            }
        }

        impl Mul<f64> for $name {
            type Output = Self;
            fn mul(self, factor: f64) -> Self {
                Self(self.0 * factor)
            }
        }
    };
}

quantity!(
    /// Length in millimetres.
    Length,
    "mm"
);
quantity!(
    /// Angle in degrees.
    Angle,
    "deg"
);
quantity!(
    /// Force in newtons.
    Force,
    "N"
);
quantity!(
    /// Stress in megapascals (N/mm^2).
    Stress,
    "MPa"
);

impl Angle {
    /// The angle in radians.
    #[must_use]
    pub fn rad(self) -> f64 {
        self.0.to_radians()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn constructors_reject_non_finite_values() {
        assert!(Length::new(f64::NAN).is_err());
        assert!(Angle::new(f64::INFINITY).is_err());
        assert!(Force::new(f64::NEG_INFINITY).is_err());
        let err = Stress::new(f64::NAN).unwrap_err();
        assert!(
            err.starts_with("Stress must be a finite number of MPa"),
            "{err}"
        );
        assert_eq!(Length::new(-2.5).map(Length::get), Ok(-2.5));
    }

    #[test]
    fn same_type_arithmetic_and_radians() -> Result<(), String> {
        let sum = Length::new(1.5)? + Length::new(2.0)? - Length::new(0.5)?;
        assert_eq!(sum, Length::new(3.0)?);
        assert_eq!(Force::new(2.0)? * 3.0, Force::new(6.0)?);
        assert!((Angle::new(180.0)?.rad() - std::f64::consts::PI).abs() < 1e-12);
        assert!(Stress::new(1.0)? < Stress::new(2.0)?);
        Ok(())
    }
}
