//! Deterministic area-weighted samples matching the pinned Trimesh oracle.

use crate::{Mesh, Point};
use std::collections::{HashMap, HashSet};

// State from NumPy PCG64 initialized with SeedSequence(0). These gates
// deliberately share the oracle's seed so measured extrema are reproducible.
struct SurfaceRng(u128);

impl SurfaceRng {
    const INITIAL: u128 = 0x1aa1_b534_5996_452d_0958_5eb7_a695_61e3;
    const MULTIPLIER: u128 = 0x2360_ed05_1fc6_5da4_4385_df64_9fcc_f645;
    const INCREMENT: u128 = 0x418d_dadb_3af7_1a82_5881_33bc_4478_73a9;

    #[allow(clippy::cast_possible_truncation)]
    fn word(&mut self) -> u64 {
        self.0 = self
            .0
            .wrapping_mul(Self::MULTIPLIER)
            .wrapping_add(Self::INCREMENT);
        let mixed = (self.0 >> 64) as u64 ^ self.0 as u64;
        mixed.rotate_right((self.0 >> 122) as u32)
    }

    fn unit(&mut self) -> f64 {
        (self.word() >> 11) as f64 / (1_u64 << 53) as f64
    }
}

struct ChoiceRng {
    stream: SurfaceRng,
    spare: Option<u32>,
}

impl ChoiceRng {
    fn new() -> Self {
        Self {
            stream: SurfaceRng(SurfaceRng::INITIAL),
            spare: None,
        }
    }

    #[allow(clippy::cast_possible_truncation)]
    fn word32(&mut self) -> u32 {
        if let Some(word) = self.spare.take() {
            return word;
        }
        let raw = self.stream.word();
        self.spare = Some((raw >> 32) as u32);
        raw as u32
    }

    #[allow(clippy::cast_possible_truncation)]
    fn inclusive(&mut self, maximum: usize) -> usize {
        if maximum == 0 {
            return 0;
        }
        if maximum == u32::MAX as usize {
            return self.word32() as usize;
        }
        if maximum < u32::MAX as usize {
            let size = maximum as u32 + 1;
            let threshold = size.wrapping_neg() % size;
            loop {
                let product = u64::from(self.word32()) * u64::from(size);
                if product as u32 >= threshold {
                    return (product >> 32) as usize;
                }
            }
        }
        let size = maximum as u64 + 1;
        let threshold = size.wrapping_neg() % size;
        loop {
            let product = u128::from(self.stream.word()) * u128::from(size);
            if product as u64 >= threshold {
                return (product >> 64) as usize;
            }
        }
    }

    fn shuffle_tail(&mut self, values: &mut [usize], first: usize) {
        for i in (first.max(1)..values.len()).rev() {
            let j = self.inclusive(i);
            values.swap(i, j);
        }
    }
}

/// Draw unique face indices in the order emitted by pinned NumPy choice().
#[must_use]
pub fn sample_face_indices_seed_zero(population: usize, count: usize) -> Vec<usize> {
    if count == 0 || count > population {
        return Vec::new();
    }
    let mut rng = ChoiceRng::new();
    let first = population - count;
    if population > 10_000 && count > population / 50 {
        let mut ids: Vec<_> = (0..population).collect();
        rng.shuffle_tail(&mut ids, first);
        return ids.split_off(first);
    }
    let mut result = Vec::with_capacity(count);
    let mut seen = HashSet::with_capacity(count);
    for upper in first..population {
        let value = rng.inclusive(upper);
        if seen.insert(value) {
            result.push(value);
        } else {
            seen.insert(upper);
            result.push(upper);
        }
    }
    rng.shuffle_tail(&mut result, 0);
    result
}

#[derive(Clone, Copy)]
struct Triangle {
    origin: Point,
    edge_a: Point,
    edge_b: Point,
    cumulative_area: f64,
}

/// Draw a repeatable surface sample with area-weighted face selection.
/// Returns an empty sample if the mesh has no finite positive surface area.
#[must_use]
pub fn sample_surface_seed_zero(mesh: &Mesh, count: usize) -> Vec<Point> {
    sample_surface_with_faces_seed_zero(mesh, count)
        .into_iter()
        .map(|sample| sample.point)
        .collect()
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SurfaceSample {
    pub point: Point,
    pub face: usize,
}

/// Draw oracle-compatible surface samples and keep the original face indices.
#[must_use]
pub fn sample_surface_with_faces_seed_zero(mesh: &Mesh, count: usize) -> Vec<SurfaceSample> {
    let mut area_sum = 0.0;
    let mut triangles = Vec::with_capacity(mesh.faces.len());
    for &[i, j, k] in &mesh.faces {
        let (Some(&origin), Some(&b), Some(&c)) = (
            mesh.vertices.get(i as usize),
            mesh.vertices.get(j as usize),
            mesh.vertices.get(k as usize),
        ) else {
            return Vec::new();
        };
        let [a0, a1, a2] = std::array::from_fn(|axis| b[axis] - origin[axis]);
        let [b0, b1, b2] = std::array::from_fn(|axis| c[axis] - origin[axis]);
        let cross = [a1 * b2 - a2 * b1, a2 * b0 - a0 * b2, a0 * b1 - a1 * b0];
        area_sum += 0.5 * cross.iter().map(|value| value * value).sum::<f64>().sqrt();
        triangles.push(Triangle {
            origin,
            edge_a: [a0, a1, a2],
            edge_b: [b0, b1, b2],
            cumulative_area: area_sum,
        });
    }
    if !area_sum.is_finite() || area_sum <= 0.0 {
        return Vec::new();
    }

    let mut rng = SurfaceRng(SurfaceRng::INITIAL);
    // Trimesh draws every face index before drawing any barycentric weights.
    let selected: Vec<_> = (0..count)
        .map(|_| {
            let target = rng.unit() * area_sum;
            triangles.partition_point(|triangle| triangle.cumulative_area < target)
        })
        .collect();
    selected
        .into_iter()
        .map(|index| {
            let triangle = triangles[index];
            let (mut u, mut v) = (rng.unit(), rng.unit());
            if u + v > 1.0 {
                u = 1.0 - u;
                v = 1.0 - v;
            }
            let point = std::array::from_fn(|axis| {
                (u * triangle.edge_a[axis] + v * triangle.edge_b[axis]) + triangle.origin[axis]
            });
            SurfaceSample { point, face: index }
        })
        .collect()
}

/// Draw up to `count` seed-zero samples using Trimesh's density rejection.
/// A mesh with tightly clustered candidates can yield fewer than `count`.
#[must_use]
#[allow(clippy::cast_possible_truncation)]
pub fn sample_surface_even_seed_zero(mesh: &Mesh, count: usize) -> Vec<SurfaceSample> {
    let Some(oversample) = count.checked_mul(3).filter(|count| *count > 0) else {
        return Vec::new();
    };
    let radius_squared = mesh.metrics().area / oversample as f64;
    let radius = radius_squared.sqrt();
    if radius <= 0.0 || !radius.is_finite() {
        return Vec::new();
    }
    let candidates = sample_surface_with_faces_seed_zero(mesh, oversample);
    let mut cells: HashMap<[i64; 3], Vec<usize>> = HashMap::new();
    let mut degrees = vec![0; candidates.len()];
    let mut pairs = Vec::new();
    for (index, sample) in candidates.iter().enumerate() {
        let cell = sample.point.map(|axis| (axis / radius).floor() as i64);
        for dx in -1..=1 {
            for dy in -1..=1 {
                for dz in -1..=1 {
                    let neighbor = [
                        cell[0].saturating_add(dx),
                        cell[1].saturating_add(dy),
                        cell[2].saturating_add(dz),
                    ];
                    for &other in cells.get(&neighbor).into_iter().flatten() {
                        let distance_squared = sample
                            .point
                            .iter()
                            .zip(candidates[other].point)
                            .map(|(a, b)| (a - b).powi(2))
                            .sum::<f64>();
                        if distance_squared <= radius_squared {
                            pairs.push((other, index));
                            degrees[index] += 1;
                            degrees[other] += 1;
                        }
                    }
                }
            }
        }
        cells.entry(cell).or_default().push(index);
    }
    let mut keep = vec![true; candidates.len()];
    for (earlier, later) in pairs {
        // For each pair, the oracle removes the point with more neighbors.
        // Ties remove the earlier index.
        keep[if degrees[earlier] >= degrees[later] {
            earlier
        } else {
            later
        }] = false;
    }
    candidates
        .into_iter()
        .zip(keep)
        .filter_map(|(sample, keep)| keep.then_some(sample))
        .take(count)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::{
        sample_face_indices_seed_zero, sample_surface_even_seed_zero, sample_surface_seed_zero,
    };
    use crate::Mesh;

    #[test]
    fn sampler_matches_trimesh_seed_zero_bits() {
        let mesh = Mesh {
            vertices: vec![[0.0, 0.0, 0.0], [2.0, 0.0, 0.0], [0.0, 2.0, 0.0]],
            faces: vec![[0, 1, 2]],
        };
        let expected = [
            [0x3fd7_e6c2_c3e9_90d8, 0x3fc6_55a6_8659_bfe8, 0],
            [0x3fe9_2ce1_239f_c494, 0x3fe1_4fed_a801_df5a, 0],
            [0x3fed_353f_8617_88e2, 0x3fc0_9f17_f870_a948, 0],
            [0x3ffa_1b78_e9a8_e006, 0x3f76_6f0d_1577_d200, 0],
        ];
        let measured: Vec<_> = sample_surface_seed_zero(&mesh, expected.len())
            .into_iter()
            .map(|point| point.map(f64::to_bits))
            .collect();
        assert_eq!(measured, expected);
    }

    fn square() -> Mesh {
        Mesh {
            vertices: vec![
                [0.0, 0.0, 0.0],
                [2.0, 0.0, 0.0],
                [0.0, 2.0, 0.0],
                [2.0, 2.0, 0.0],
            ],
            faces: vec![[0, 1, 2], [1, 3, 2]],
        }
    }

    #[test]
    fn sampler_even_matches_trimesh_bits_and_face_indices() {
        let samples = sample_surface_even_seed_zero(&square(), 6);
        let expected = [
            (0, [0x3fac_ffd4_f59c_ea80, 0x3fcf_d107_6001_5ec8, 0]),
            (0, [0x3fe5_147d_55bf_7846, 0x3fe6_9472_715e_5c48, 0]),
            (0, [0x3ff3_b13c_1e08_3bcc, 0x3fe8_8e2c_4cf0_e646, 0]),
            (1, [0x3fff_6300_cad9_c278, 0x3fa6_7b4c_aeef_b540, 0]),
            (1, [0x3ff4_d08f_f8de_6738, 0x3ff5_3f7a_48b5_73ba, 0]),
            (1, [0x3ffc_76af_30d7_0096, 0x3ff3_fd5a_36fb_7689, 0]),
        ];
        let measured: Vec<_> = samples
            .into_iter()
            .map(|sample| (sample.face, sample.point.map(f64::to_bits)))
            .collect();
        assert_eq!(measured, expected);
    }

    #[test]
    fn sampler_face_indices_match_numpy_floyd_and_tail_shuffle() {
        let cases = [
            (12, 12, [9, 1, 0, 7, 2, 3], 66),
            (2048, 1500, [1950, 221, 707, 229, 621, 2042], 1_544_007),
            (12000, 10, [10199, 9759, 7638, 6130, 3235, 491], 44_347),
            (
                12000,
                1500,
                [2710, 11396, 8906, 4062, 1299, 4142],
                9_168_340,
            ),
            (
                12000,
                12000,
                [5168, 1528, 4717, 11787, 6356, 10257],
                71_994_000,
            ),
        ];
        for (population, count, prefix, sum) in cases {
            let measured = sample_face_indices_seed_zero(population, count);
            assert_eq!(measured.len(), count);
            assert_eq!(measured.iter().sum::<usize>(), sum);
            assert_eq!(&measured[..prefix.len()], &prefix);
        }
    }

    #[test]
    fn sampler_deterministic() {
        let mesh = square();
        let first = sample_surface_even_seed_zero(&mesh, 4000);
        let second = sample_surface_even_seed_zero(&mesh, 4000);
        assert_eq!(first, second);
        assert!(first.len() > 3500);
    }
}
