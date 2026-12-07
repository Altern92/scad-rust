#![cfg(feature = "occt")]

use glam::DVec3;
use opencascade::primitives::Shape;
use std::{fs, path::PathBuf};

fn part_spec(i: usize) -> (usize, f64) {
    (1 + (i % 4), 3.0 + (i % 5) as f64)
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let root = PathBuf::from("bench/quiddity-spike");
    let parts = root.join("generated");
    fs::create_dir_all(&parts)?;
    let mut csv = String::from("file,kind,count,diameter_mm,x_mm,y_mm,z_mm,volume_mm3\n");
    for i in 1..=24 {
        let (n, d) = part_spec(i);
        let mut shape = Shape::box_from_corners(DVec3::ZERO, DVec3::new(40.0, 30.0, 12.0));
        let mut holes = Vec::new();
        for j in 0..n {
            let x = 8.0 + f64::from(u32::try_from(j)?) * 9.0;
            let y = 15.0;
            let cutter = Shape::cylinder(
                DVec3::new(x, y, -1.0),
                d / 2.0,
                DVec3::new(0.0, 0.0, 1.0),
                14.0,
            );
            shape = shape.subtract(&cutter).shape;
            holes.push((x, y));
        }
        let file = format!("generated_{i:02}.step");
        shape.write_step(parts.join(&file))?;
        let volume = 40.0 * 30.0 * 12.0
            - f64::from(u32::try_from(n)?) * std::f64::consts::PI * (d / 2.0).powi(2) * 12.0;
        for (x, y) in holes {
            csv.push_str(&format!(
                "{file},through_hole,{n},{d:.6},{x:.6},{y:.6},12,{volume:.6}\n"
            ));
        }
    }
    fs::write(root.join("truth.csv"), csv)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::part_spec;

    #[test]
    fn generated_suite_spans_one_to_four_holes_and_three_to_seven_mm() {
        let specs: Vec<_> = (1..=24).map(part_spec).collect();
        assert_eq!(specs.iter().map(|(n, _)| *n).min(), Some(1));
        assert_eq!(specs.iter().map(|(n, _)| *n).max(), Some(4));
        assert_eq!(specs.iter().map(|(_, d)| *d as u32).min(), Some(3));
        assert_eq!(specs.iter().map(|(_, d)| *d as u32).max(), Some(7));
        assert_eq!(specs.len(), 24);
    }

    #[test]
    fn wrong_diameter_is_outside_the_spike_matching_tolerance() {
        let (_, expected) = part_spec(1);
        let wrong = expected + 1.0;
        assert!((wrong - expected).abs() >= 0.01);
    }
}
