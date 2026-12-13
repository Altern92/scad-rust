//! Points tagged with their coordinate frame. A part-local point reaches the world frame
//! only through [`Pose::to_world`]; comparing or measuring across frames does not compile:
//!
//! ```compile_fail
//! use scad_core::frame::{PartLocal, Point, World};
//! let local = Point::<PartLocal>::new([0.0; 3]);
//! let world = Point::<World>::new([0.0; 3]);
//! let _ = local == world;
//! ```
use std::marker::PhantomData;

/// The assembly frame shared by `build/positioned/*.stl` and the declarations.
#[derive(Clone, Copy, Debug)]
pub struct World;

/// The frame of one part as modelled in `parts/<x>.scad`, before placement.
#[derive(Clone, Copy, Debug)]
pub struct PartLocal;

/// A point in millimetres in frame `F`.
#[derive(Clone, Copy, Debug)]
pub struct Point<F> {
    pub xyz: [f64; 3],
    frame: PhantomData<F>,
}

impl<F> Point<F> {
    /// ```
    /// use scad_core::frame::{Point, World};
    /// assert!(Point::<World>::new([1.0; 3]) == Point::<World>::new([1.0; 3]));
    /// ```
    #[must_use]
    pub fn new(xyz: [f64; 3]) -> Self {
        Self {
            xyz,
            frame: PhantomData,
        }
    }

    /// Euclidean distance in mm to a point of the same frame.
    #[must_use]
    pub fn distance(&self, other: &Self) -> f64 {
        (0..3)
            .map(|i| (self.xyz[i] - other.xyz[i]).powi(2))
            .sum::<f64>()
            .sqrt()
    }
}

impl<F> PartialEq for Point<F> {
    fn eq(&self, other: &Self) -> bool {
        self.xyz == other.xyz
    }
}

/// Rigid placement of a part: a 3x4 column-major matrix (columns x, y, z, translation),
/// the same layout as `scad_mesh::boolean::PreparedSolid::transformed`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pose(pub [f64; 12]);

impl Pose {
    pub const IDENTITY: Self = Self([1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0]);

    /// The only conversion between frames.
    #[must_use]
    pub fn to_world(&self, point: Point<PartLocal>) -> Point<World> {
        let m = &self.0;
        let [x, y, z] = point.xyz;
        Point::new(std::array::from_fn(|i| {
            m[i] * x + m[3 + i] * y + m[6 + i] * z + m[9 + i]
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn has_cross_frame_compile_fail_doctest(source: &str) -> bool {
        source.split("```compile_fail").skip(1).any(|example| {
            let body = example.split("```").next().unwrap_or_default();
            body.contains("Point::<PartLocal>")
                && body.contains("Point::<World>")
                && body.contains("local == world")
                && !body.contains("to_world")
        })
    }

    #[test]
    fn source_keeps_compile_fail_example_for_cross_frame_comparison() {
        let source = include_str!("frame.rs");
        assert!(has_cross_frame_compile_fail_doctest(source));
        assert!(!has_cross_frame_compile_fail_doctest(
            &source.replace("let _ = local == world;", "// comparison removed")
        ));
    }

    #[test]
    fn to_world_applies_rotation_then_translation() {
        // 90 deg about z, then +10 mm along x.
        let pose = Pose([0.0, 1.0, 0.0, -1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 10.0, 0.0, 0.0]);
        let world = pose.to_world(Point::new([1.0, 0.0, 2.0]));
        assert!(world.distance(&Point::new([10.0, 1.0, 2.0])) < 1e-12);
        assert!(
            Pose::IDENTITY.to_world(Point::new([1.0, 2.0, 3.0])) == Point::new([1.0, 2.0, 3.0])
        );
    }
}
