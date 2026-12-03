use super::{
    Selector,
    element::{self, QuadraticMesh},
    mesh::{self, Refinement},
    solve,
};
use scad_mesh::Point;
use serde_json::Value;
use std::collections::BTreeSet;

const INVERSE_SOLVE_TOLERANCE: f64 = 1e-7;
const EIGENPAIR_RESIDUAL_TOLERANCE: f64 = 1e-5;

#[derive(Clone, Debug)]
pub(crate) struct ModalLevel {
    pub dofs: usize,
    /// `None` means the mesh exceeded the caller's DOF cap.
    pub frequencies_hz: Option<Vec<f64>>,
}

fn factorial(n: usize) -> f64 {
    (1..=n).map(|x| x as f64).product::<f64>()
}
fn monomial_integral(volume: f64, power: [usize; 4]) -> f64 {
    let order: usize = power.iter().sum();
    6.0 * volume * power.iter().map(|p| factorial(*p)).product::<f64>() / factorial(order + 3)
}
fn shape_terms(i: usize) -> Vec<(f64, [usize; 4])> {
    if i < 4 {
        let mut square = [0; 4];
        square[i] = 2;
        let mut linear = [0; 4];
        linear[i] = 1;
        vec![(2.0, square), (-1.0, linear)]
    } else {
        let [a, b] = element::EDGES[i - 4];
        let mut power = [0; 4];
        power[a] = 1;
        power[b] = 1;
        vec![(4.0, power)]
    }
}
fn local_mass(volume: f64, density: f64) -> [[f64; 10]; 10] {
    let terms: [Vec<(f64, [usize; 4])>; 10] = std::array::from_fn(shape_terms);
    std::array::from_fn(|i| {
        std::array::from_fn(|j| {
            terms[i]
                .iter()
                .flat_map(|(a, p)| {
                    terms[j].iter().map(move |(b, q)| {
                        let power = std::array::from_fn(|k| p[k] + q[k]);
                        a * b * monomial_integral(volume, power) * density
                    })
                })
                .sum()
        })
    })
}
struct MassMatrix<'a> {
    mesh: &'a QuadraticMesh,
    fixed: &'a BTreeSet<(usize, usize)>,
    reference: [[f64; 10]; 10],
    volumes: Vec<f64>,
}

impl<'a> MassMatrix<'a> {
    fn new(
        mesh: &'a QuadraticMesh,
        density: f64,
        fixed: &'a BTreeSet<(usize, usize)>,
    ) -> Result<Self, String> {
        let volumes = mesh
            .cells
            .iter()
            .map(|cell| {
                let corners = std::array::from_fn(|i| mesh.points[cell[i]]);
                element::barycentric_gradients(corners).map(|(_, volume)| volume)
            })
            .collect::<Result<_, _>>()?;
        Ok(Self {
            mesh,
            fixed,
            reference: local_mass(1.0, density),
            volumes,
        })
    }

    fn multiply(&self, vector: &[Point]) -> Vec<Point> {
        let mut result = vec![[0.0; 3]; self.mesh.points.len()];
        for (cell, &volume) in self.mesh.cells.iter().zip(&self.volumes) {
            for (i, &node_i) in cell.iter().enumerate() {
                for (j, &node_j) in cell.iter().enumerate() {
                    let weight = volume * self.reference[i][j];
                    for component in 0..3 {
                        result[node_i][component] += weight * vector[node_j][component];
                    }
                }
            }
        }
        for &(node, component) in self.fixed {
            result[node][component] = 0.0;
        }
        result
    }
}
fn dot(a: &[Point], b: &[Point]) -> f64 {
    solve::vec_dot(a, b)
}
fn scale_subtract(vector: &mut [Point], factor: f64, basis: &[Point]) {
    for (v, b) in vector.iter_mut().zip(basis) {
        for c in 0..3 {
            v[c] -= factor * b[c];
        }
    }
}
fn m_orthonormalize(vectors: &mut Vec<Vec<Point>>, mass: &MassMatrix<'_>) -> Result<(), String> {
    let mut basis = Vec::<Vec<Point>>::new();
    let mut mass_basis = Vec::<Vec<Point>>::new();
    for mut candidate in vectors.drain(..) {
        for (q, mq) in basis.iter().zip(&mass_basis) {
            let coeff = dot(mq, &candidate);
            scale_subtract(&mut candidate, coeff, q);
        }
        let mut mass_candidate = mass.multiply(&candidate);
        let norm = dot(&candidate, &mass_candidate);
        if !norm.is_finite() || norm <= 1e-24 {
            continue;
        }
        let inv = 1.0 / norm.sqrt();
        for v in &mut candidate {
            for x in v {
                *x *= inv;
            }
        }
        for v in &mut mass_candidate {
            for x in v {
                *x *= inv;
            }
        }
        basis.push(candidate);
        mass_basis.push(mass_candidate);
    }
    if basis.is_empty() {
        return Err("modal iteration has no independent vectors after fixed DOFs".into());
    }
    *vectors = basis;
    Ok(())
}
fn rotate(vectors: &[Vec<Point>], rotation: &[Vec<f64>]) -> Vec<Vec<Point>> {
    let nodes = vectors[0].len();
    (0..rotation.len())
        .map(|column| {
            let mut v = vec![[0.0; 3]; nodes];
            for (row, basis) in vectors.iter().enumerate() {
                for n in 0..nodes {
                    for c in 0..3 {
                        v[n][c] += basis[n][c] * rotation[row][column];
                    }
                }
            }
            v
        })
        .collect()
}
#[allow(
    clippy::needless_range_loop,
    reason = "Indexing keeps the parallel numeric matrix and vector dimensions aligned."
)]
fn jacobi(mut a: Vec<Vec<f64>>) -> Result<(Vec<f64>, Vec<Vec<f64>>), String> {
    let n = a.len();
    let mut vectors = vec![vec![0.0; n]; n];
    for i in 0..n {
        vectors[i][i] = 1.0;
    }
    for _ in 0..(n * n * 100).max(100) {
        let mut p = 0;
        let mut q = 0;
        let mut max = 0.0;
        for i in 0..n {
            for j in i + 1..n {
                if a[i][j].abs() > max {
                    max = a[i][j].abs();
                    p = i;
                    q = j;
                }
            }
        }
        let scale = (0..n).map(|i| a[i][i].abs()).fold(1.0, f64::max);
        if max < 1e-13 * scale {
            let values = (0..n).map(|i| a[i][i]).collect::<Vec<_>>();
            return Ok((values, vectors));
        }
        let tau = (a[q][q] - a[p][p]) / (2.0 * a[p][q]);
        let t = if tau >= 0.0 {
            1.0 / (tau + (1.0 + tau * tau).sqrt())
        } else {
            -1.0 / (-tau + (1.0 + tau * tau).sqrt())
        };
        let c = 1.0 / (1.0 + t * t).sqrt();
        let s = t * c;
        let app = a[p][p];
        let aqq = a[q][q];
        let apq = a[p][q];
        a[p][p] = app - t * apq;
        a[q][q] = aqq + t * apq;
        a[p][q] = 0.0;
        a[q][p] = 0.0;
        for k in 0..n {
            if k != p && k != q {
                let akp = a[k][p];
                let akq = a[k][q];
                a[k][p] = c * akp - s * akq;
                a[p][k] = a[k][p];
                a[k][q] = s * akp + c * akq;
                a[q][k] = a[k][q];
            }
            let vkp = vectors[k][p];
            let vkq = vectors[k][q];
            vectors[k][p] = c * vkp - s * vkq;
            vectors[k][q] = s * vkp + c * vkq;
        }
    }
    Err("modal Rayleigh-Ritz eigensolve did not converge".into())
}
fn solve_matrix(
    mesh: &QuadraticMesh,
    young: f64,
    poisson: f64,
    density: f64,
    fixed: &BTreeSet<(usize, usize)>,
    modes: usize,
) -> Result<Vec<f64>, String> {
    if !density.is_finite() || density <= 0.0 || modes == 0 {
        return Err("modal density and mode count must be positive".into());
    }
    let (stiffness, solver) = solve::stiffness_matrix(mesh, young, poisson, fixed)?;
    // Convert kg/m³ to tonne/mm³ to use the same units as N and mm.
    let mass = MassMatrix::new(mesh, density * 1e-12, fixed)?;
    let free = mesh.points.len() * 3 - fixed.len();
    let k = (modes + 2).min(free).min(10);
    if k < modes {
        return Err("modal model has fewer free DOFs than requested modes".into());
    }
    // Seed offset is deliberately close to sqrt(2), but is a fixed deterministic seed.
    #[allow(
        clippy::approx_constant,
        reason = "This is a fixed deterministic seed offset, not a computed square root."
    )]
    const MODAL_SEED_OFFSET: f64 = 1.41421356237;

    // Deterministic independent starting fields; M-orthogonalized before use.
    let mut vectors = (0..k)
        .map(|mode| {
            (0..mesh.points.len())
                .map(|node| {
                    std::array::from_fn(|c| {
                        if fixed.contains(&(node, c)) {
                            0.0
                        } else {
                            let phase = (node as f64 + 1.0)
                                * (mode as f64 + MODAL_SEED_OFFSET)
                                * (c as f64 + 1.73205080757);
                            phase.sin() + 0.37 * (phase * 0.61803398875).cos()
                        }
                    })
                })
                .collect::<Vec<_>>()
        })
        .collect::<Vec<_>>();
    m_orthonormalize(&mut vectors, &mass)?;
    let mut previous = Vec::<f64>::new();
    for _iteration in 0..250 {
        let mut inverse_vectors = Vec::with_capacity(vectors.len());
        for vector in &vectors {
            let rhs = mass.multiply(vector);
            inverse_vectors.push(solve::solve_system(
                &stiffness,
                &rhs,
                &solver,
                INVERSE_SOLVE_TOLERANCE,
            )?);
        }
        m_orthonormalize(&mut inverse_vectors, &mass)?;
        let mut projected = vec![vec![0.0; inverse_vectors.len()]; inverse_vectors.len()];
        let kv: Vec<Vec<Point>> = inverse_vectors
            .iter()
            .map(|v| stiffness.multiply(v))
            .collect();
        for i in 0..inverse_vectors.len() {
            for j in 0..=i {
                let x = dot(&inverse_vectors[i], &kv[j]);
                projected[i][j] = x;
                projected[j][i] = x;
            }
        }
        let (values, rotation) = jacobi(projected)?;
        let mut order = (0..values.len()).collect::<Vec<_>>();
        order.sort_by(|a, b| values[*a].total_cmp(&values[*b]));
        let values = order.iter().map(|i| values[*i]).collect::<Vec<_>>();
        let rotation = (0..rotation.len())
            .map(|row| {
                order
                    .iter()
                    .map(|column| rotation[row][*column])
                    .collect::<Vec<_>>()
            })
            .collect::<Vec<_>>();
        vectors = rotate(&inverse_vectors, &rotation);
        let frequencies = values
            .iter()
            .take(modes)
            .map(|x| x.max(0.0).sqrt() / (2.0 * std::f64::consts::PI))
            .collect::<Vec<_>>();
        if frequencies.len() < modes || frequencies.iter().any(|f| !f.is_finite() || *f <= 0.0) {
            return Err("modal eigen solve returned invalid or non-positive frequencies".into());
        }
        let settled = previous.len() == modes
            && frequencies
                .iter()
                .zip(&previous)
                .all(|(a, b)| (a - b).abs() / a.abs().max(1e-30) < 1e-7);
        if settled
            && values
                .iter()
                .zip(&vectors)
                .take(modes)
                .all(|(&value, vector)| {
                    let mut residual = stiffness.multiply(vector);
                    let mass_vector = mass.multiply(vector);
                    let scale = dot(&residual, &residual).sqrt()
                        + value.abs() * dot(&mass_vector, &mass_vector).sqrt();
                    scale_subtract(&mut residual, value, &mass_vector);
                    dot(&residual, &residual).sqrt() <= EIGENPAIR_RESIDUAL_TOLERANCE * scale
                })
        {
            return Ok(frequencies);
        }
        previous = frequencies;
    }
    Err("modal inverse iteration did not converge within 250 iterations".into())
}

/// Mesh and solve one modal level. A capped mesh returns `frequencies_hz: None`.
#[allow(
    clippy::too_many_arguments,
    reason = "These independent contract and solver inputs mirror the call-site data model."
)]
pub(crate) fn solve_level(
    stl: &std::path::Path,
    step: f64,
    max_dofs: usize,
    young: f64,
    poisson: f64,
    density_kg_m3: f64,
    fixed: &[Value],
    modes: usize,
    level_index: usize,
    refine: Option<&Value>,
) -> Result<ModalLevel, String> {
    if !step.is_finite() || step <= 0.0 || max_dofs == 0 {
        return Err("modal mesh step and max_dofs must be positive".into());
    }
    let refinement = refine
        .map(|value| {
            let center = value
                .get("center")
                .and_then(Value::as_array)
                .filter(|v| v.len() == 3)
                .and_then(|v| Some([v[0].as_f64()?, v[1].as_f64()?, v[2].as_f64()?]))
                .filter(|v| v.iter().all(|x| x.is_finite()))
                .ok_or("refine.center needs finite [x, y, z]")?;
            let radius = value
                .get("radius")
                .and_then(Value::as_f64)
                .filter(|x| x.is_finite() && *x > 0.0)
                .ok_or("refine.radius must be positive")?;
            let levels = value
                .get("h_mm")
                .and_then(Value::as_array)
                .ok_or("refine.h_mm needs one size per level")?;
            let refine_step = levels
                .get(level_index)
                .and_then(Value::as_f64)
                .filter(|x| x.is_finite() && *x > 0.0)
                .ok_or("refine.h_mm values must be positive")?;
            Ok::<_, String>(Refinement {
                center,
                radius,
                step: refine_step,
            })
        })
        .transpose()?;
    let linear = mesh::generate(stl, step, refinement.as_ref())?;
    let quadratic = match QuadraticMesh::from_linear(linear, max_dofs) {
        Ok(m) => m,
        Err(dofs) => {
            return Ok(ModalLevel {
                dofs,
                frequencies_hz: None,
            });
        }
    };
    let mut constrained = BTreeSet::new();
    for selector in fixed {
        let region = Selector::parse(selector)?;
        let components = solve::selected_components(selector)?;
        let mut selected = 0;
        for (node, &point) in quadratic.points.iter().enumerate() {
            if region.contains(point) {
                for (axis, on) in components.iter().enumerate() {
                    if *on {
                        constrained.insert((node, axis));
                        selected += 1;
                    }
                }
            }
        }
        if selected == 0 {
            return Err(format!("fixed selector {selector} selects no node"));
        }
    }
    let dofs = quadratic.points.len() * 3;
    let frequencies_hz = solve_matrix(
        &quadratic,
        young,
        poisson,
        density_kg_m3,
        &constrained,
        modes,
    )?;
    Ok(ModalLevel {
        dofs,
        frequencies_hz: Some(frequencies_hz),
    })
}
