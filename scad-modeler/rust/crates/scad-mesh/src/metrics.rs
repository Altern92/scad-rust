use crate::{Mesh, Point};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Metrics {
    pub bounds: Option<[Point; 2]>,
    pub area: f64,
    pub volume: f64,
    pub center_mass: Option<Point>,
}

impl Mesh {
    /// Measure the referenced surface and use the same x-directed volume
    /// integral as trimesh. The number for an open surface is not solid volume.
    pub fn metrics(&self) -> Metrics {
        let mut bounds = None;
        let mut area = 0.0;
        let mut volume = 0.0;
        let mut moment = [0.0; 3];
        for indices in &self.faces {
            let [a, b, c] = indices.map(|index| self.vertices[index as usize]);
            for point in [a, b, c] {
                let [min, max] = bounds.get_or_insert([point, point]);
                for i in 0..3 {
                    min[i] = min[i].min(point[i]);
                    max[i] = max[i].max(point[i]);
                }
            }
            let ab: Point = std::array::from_fn(|i| b[i] - a[i]);
            let ac: Point = std::array::from_fn(|i| c[i] - a[i]);
            let cross = [
                ab[1] * ac[2] - ab[2] * ac[1],
                ab[2] * ac[0] - ab[0] * ac[2],
                ab[0] * ac[1] - ab[1] * ac[0],
            ];
            area += (cross[0] * cross[0] + cross[1] * cross[1] + cross[2] * cross[2]).sqrt() / 2.0;
            let total: Point = std::array::from_fn(|i| a[i] + b[i] + c[i]);
            volume += cross[0] * total[0];
            for i in 0..3 {
                let term = a[i] * a[i] + b[i] * b[i] + a[i] * b[i] + c[i] * total[i];
                moment[i] += cross[i] * term;
            }
        }
        volume /= 6.0;
        let center_mass = (volume != 0.0)
            .then(|| moment.map(|value| (value / 24.0) / volume))
            .filter(|point| point.iter().all(|value| value.is_finite()));
        Metrics {
            bounds,
            area,
            volume,
            center_mass,
        }
    }
}
