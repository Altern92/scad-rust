use super::mesh::Tetrahedra;
use scad_mesh::Point;
use std::collections::{BTreeMap, HashMap};

pub(super) const EDGES: [[usize; 2]; 6] = [[0, 1], [0, 2], [0, 3], [1, 2], [1, 3], [2, 3]];
pub(super) const FACES: [[usize; 3]; 4] = [[0, 1, 2], [0, 1, 3], [0, 2, 3], [1, 2, 3]];

#[derive(Clone, Copy)]
pub(super) enum StressComponent {
    VonMises,
    Xx,
    Yy,
    Zz,
    Xy,
    Yz,
    Zx,
}

impl StressComponent {
    pub fn from_name(name: &str) -> Result<Self, String> {
        match name {
            "von_mises" => Ok(Self::VonMises),
            "xx" => Ok(Self::Xx),
            "yy" => Ok(Self::Yy),
            "zz" => Ok(Self::Zz),
            "xy" => Ok(Self::Xy),
            "yz" => Ok(Self::Yz),
            "zx" => Ok(Self::Zx),
            _ => Err(format!("unsupported stress_component '{name}'")),
        }
    }

    pub fn value(self, tensor: [[f64; 3]; 3]) -> f64 {
        match self {
            Self::VonMises => {
                let diagonal = [tensor[0][0], tensor[1][1], tensor[2][2]];
                let shear = [tensor[0][1], tensor[1][2], tensor[2][0]];
                let normal =
                    [[0, 1], [1, 2], [2, 0]].map(|[a, b]| (diagonal[a] - diagonal[b]).powi(2));
                (0.5 * normal.iter().sum::<f64>() + 3.0 * dot(shear, shear)).sqrt()
            }
            Self::Xx => tensor[0][0],
            Self::Yy => tensor[1][1],
            Self::Zz => tensor[2][2],
            Self::Xy => tensor[0][1],
            Self::Yz => tensor[1][2],
            Self::Zx => tensor[2][0],
        }
    }
}

pub(super) struct QuadraticMesh {
    pub points: Vec<Point>,
    pub corner_count: usize,
    pub cells: Vec<[usize; 10]>,
    pub boundary: Vec<[usize; 6]>,
}

fn edge(a: usize, b: usize) -> [usize; 2] {
    [a.min(b), a.max(b)]
}

impl QuadraticMesh {
    pub fn from_linear(linear: Tetrahedra, max_dofs: usize) -> Result<Self, usize> {
        let mut points = linear.points;
        let corner_count = points.len();
        if corner_count.saturating_mul(3) > max_dofs {
            return Err(corner_count.saturating_mul(3));
        }
        let mut edges = HashMap::new();
        let mut face_counts = BTreeMap::<[usize; 3], usize>::new();
        let mut cells = Vec::new();
        for cell in linear.cells {
            let mut element = [0; 10];
            element[..4].copy_from_slice(&cell);
            for (slot, [a, b]) in EDGES.iter().copied().enumerate() {
                let [a, b] = [cell[a], cell[b]];
                element[4 + slot] = *edges.entry(edge(a, b)).or_insert_with(|| {
                    let index = points.len();
                    points.push(std::array::from_fn(|axis| {
                        points[a][axis].midpoint(points[b][axis])
                    }));
                    index
                });
            }
            if points.len().saturating_mul(3) > max_dofs {
                return Err(points.len().saturating_mul(3));
            }
            cells.push(element);
            for face in FACES {
                let mut key = face.map(|i| cell[i]);
                key.sort_unstable();
                *face_counts.entry(key).or_default() += 1;
            }
        }
        let boundary = face_counts
            .into_iter()
            .filter(|(_, count)| *count == 1)
            .map(|([a, b, c], _)| {
                [
                    a,
                    b,
                    c,
                    edges[&edge(a, b)],
                    edges[&edge(a, c)],
                    edges[&edge(b, c)],
                ]
            })
            .collect();
        Ok(Self {
            points,
            corner_count,
            cells,
            boundary,
        })
    }
}

pub(super) fn subtract(a: Point, b: Point) -> Point {
    std::array::from_fn(|i| a[i] - b[i])
}

pub(super) fn cross(a: Point, b: Point) -> Point {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

pub(super) fn dot(a: Point, b: Point) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

pub(super) fn barycentric_gradients([a, b, c, d]: [Point; 4]) -> Result<([Point; 4], f64), String> {
    let [x, y, z] = [subtract(b, a), subtract(c, a), subtract(d, a)];
    let determinant = dot(x, cross(y, z));
    if determinant == 0.0 || !determinant.is_finite() {
        return Err("mesh contains a degenerate tetrahedron".into());
    }
    let [gx, gy, gz] =
        [cross(y, z), cross(z, x), cross(x, y)].map(|v| v.map(|value| value / determinant));
    let ga = std::array::from_fn(|i| -gx[i] - gy[i] - gz[i]);
    Ok(([ga, gx, gy, gz], determinant.abs() / 6.0))
}

pub(super) fn shape_gradients(barycentric: [Point; 4], point: [f64; 4]) -> [Point; 10] {
    std::array::from_fn(|i| {
        if i < 4 {
            barycentric[i].map(|gradient| (4.0 * point[i] - 1.0) * gradient)
        } else {
            let [a, b] = EDGES[i - 4];
            std::array::from_fn(|j| {
                4.0 * (point[a] * barycentric[b][j] + point[b] * barycentric[a][j])
            })
        }
    })
}

pub(super) fn stiffness(
    barycentric: [Point; 4],
    volume: f64,
    lambda: f64,
    mu: f64,
) -> [[[[f64; 3]; 3]; 10]; 10] {
    let mut result = [[[[0.0; 3]; 3]; 10]; 10];
    let outer = (5.0 + 3.0 * 5.0_f64.sqrt()) / 20.0;
    let inner = (5.0 - 5.0_f64.sqrt()) / 20.0;
    for q in 0..4 {
        let mut point = [inner; 4];
        point[q] = outer;
        let gradients = shape_gradients(barycentric, point);
        for (i, &left) in gradients.iter().enumerate() {
            for (j, &right) in gradients.iter().enumerate() {
                let diagonal = mu * dot(left, right);
                for a in 0..3 {
                    for b in 0..3 {
                        let coupling = lambda * left[a] * right[b] + mu * left[b] * right[a];
                        result[i][j][a][b] +=
                            volume / 4.0 * (coupling + if a == b { diagonal } else { 0.0 });
                    }
                }
            }
        }
    }
    result
}

pub(super) fn stress_tensor(
    gradients: [Point; 10],
    displacement: [Point; 10],
    lambda: f64,
    mu: f64,
) -> [[f64; 3]; 3] {
    let derivative: [[f64; 3]; 3] = std::array::from_fn(|a| {
        std::array::from_fn(|b| (0..10).map(|i| displacement[i][a] * gradients[i][b]).sum())
    });
    let trace = (0..3).map(|a| derivative[a][a]).sum::<f64>();
    std::array::from_fn(|a| {
        std::array::from_fn(|b| {
            lambda * trace * if a == b { 1.0 } else { 0.0 }
                + mu * (derivative[a][b] + derivative[b][a])
        })
    })
}

pub(super) fn von_mises(
    gradients: [Point; 10],
    displacement: [Point; 10],
    lambda: f64,
    mu: f64,
) -> f64 {
    let derivative: [[f64; 3]; 3] = std::array::from_fn(|a| {
        std::array::from_fn(|b| (0..10).map(|i| displacement[i][a] * gradients[i][b]).sum())
    });
    let trace = (0..3).map(|a| derivative[a][a]).sum::<f64>();
    let diagonal = std::array::from_fn::<_, 3, _>(|a| lambda * trace + 2.0 * mu * derivative[a][a]);
    let shear = [[0, 1], [1, 2], [2, 0]].map(|[a, b]| mu * (derivative[a][b] + derivative[b][a]));
    let normal = [[0, 1], [1, 2], [2, 0]].map(|[a, b]| (diagonal[a] - diagonal[b]).powi(2));
    (0.5 * normal.iter().sum::<f64>() + 3.0 * dot(shear, shear)).sqrt()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quadratic_element_reproduces_uniform_strain_and_rigid_translation() -> Result<(), String> {
        let corners = [
            [0.0, 0.0, 0.0],
            [1.0, 0.0, 0.0],
            [0.0, 1.0, 0.0],
            [0.0, 0.0, 1.0],
        ];
        let (gradients, volume) = barycentric_gradients(corners)?;
        assert!((volume - 1.0 / 6.0).abs() < 1e-14);
        let shape = shape_gradients(gradients, [0.25; 4]);
        let extension = std::array::from_fn(|i| {
            let x = if i < 4 {
                corners[i][0]
            } else {
                let [a, b] = EDGES[i - 4];
                corners[a][0].midpoint(corners[b][0])
            };
            [x * 0.01 + 2.0, 1.0, -3.0]
        });
        assert!((von_mises(shape, extension, 600.0, 400.0) - 8.0).abs() < 1e-11);
        let matrix = stiffness(gradients, volume, 600.0, 400.0);
        let value: f64 = matrix[0].iter().map(|block| block[0][0]).sum();
        assert!(value.abs() < 1e-10);
        Ok(())
    }

    #[test]
    fn quadratic_element_reports_analytic_sigma_yy_for_uniform_strain() -> Result<(), String> {
        let corners = [
            [0.0, 0.0, 0.0],
            [1.0, 0.0, 0.0],
            [0.0, 1.0, 0.0],
            [0.0, 0.0, 1.0],
        ];
        let (barycentric, _) = barycentric_gradients(corners)?;
        let gradients = shape_gradients(barycentric, [0.25; 4]);
        let epsilon_yy = 0.01;
        let displacement = std::array::from_fn(|i| {
            let point = if i < 4 {
                corners[i]
            } else {
                let [a, b] = EDGES[i - 4];
                std::array::from_fn(|axis| corners[a][axis].midpoint(corners[b][axis]))
            };
            [0.0, epsilon_yy * point[1], 0.0]
        });
        let lambda = 600.0;
        let mu = 400.0;
        let sigma_yy = stress_tensor(gradients, displacement, lambda, mu)[1][1];
        let analytic = (lambda + 2.0 * mu) * epsilon_yy;
        assert!((sigma_yy - analytic).abs() < 1e-11);
        Ok(())
    }
}
