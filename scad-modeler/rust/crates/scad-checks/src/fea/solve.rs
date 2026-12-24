use super::{
    Selector,
    element::{self, QuadraticMesh},
    point,
};
use faer::{
    Conj, Mat, Par, Side,
    dyn_stack::{MemBuffer, MemStack},
    sparse::{
        SparseColMat, Triplet,
        linalg::cholesky::{
            LltRef, SymbolicCholesky, SymmetricOrdering, factorize_symbolic_cholesky,
        },
    },
};
use scad_mesh::Point;
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

type Block = [[f64; 3]; 3];
const DIRECT_SOLVER_MEMORY_BUDGET: usize = 512 * 1024 * 1024;
// Large stiffness terms can cancel in Kx. Check the actual force residual at a
// tolerance attainable in f64, then check stress and displacement across meshes.
const STATIC_SOLVE_RELATIVE_TOLERANCE: f64 = 1e-8;

pub(super) struct Level {
    pub dofs: usize,
    pub element_count: usize,
    pub mesh_volume: f64,
    pub stress: f64,
    pub stress_at: Point,
    pub excluded_peak: f64,
    pub singular_mm: f64,
    /// Highest stress extrapolated to a support from outside the excluded zone; `None` when it was not found.
    pub support_stress: Option<f64>,
    pub stress_probe: Option<f64>,
    pub displacement: f64,
    pub displacement_at: Point,
    pub applied_force_n: Point,
    #[allow(dead_code)]
    pub displacements: std::collections::BTreeMap<usize, Point>,
}

pub(super) enum StressProbe {
    XPlane(f64, element::StressComponent),
    Point(Point, element::StressComponent),
}

pub(super) struct SparseBlock {
    pub(super) rows: Vec<Vec<(usize, Block)>>,
}

pub(super) enum LinearSolver {
    Direct(SparseCholesky),
    Iterative(Preconditioner),
}

pub(super) struct SparseCholesky {
    symbolic: SymbolicCholesky<u32>,
    values: Vec<f64>,
}

/// Symmetric block Gauss-Seidel (SSOR with omega = 1) preconditioner.
/// The sparse matrix provides its lower/upper factors; only D and D^-1 are stored.
pub(super) struct Preconditioner {
    diagonal: Vec<Block>,
    inverse_diagonal: Vec<Block>,
    ic0: Option<IncompleteCholesky>,
}

struct IncompleteCholesky {
    lower: Vec<Vec<(usize, f64)>>,
    diagonal: Vec<f64>,
}

fn zero_block() -> Block {
    [[0.0; 3]; 3]
}
fn add_block(a: &mut Block, b: Block) {
    for i in 0..3 {
        for j in 0..3 {
            a[i][j] += b[i][j];
        }
    }
}
pub(super) fn selected_components(selector: &Value) -> Result<[bool; 3], String> {
    let mut result = [false; 3];
    let text = selector.get("dof").and_then(Value::as_str).unwrap_or("xyz");
    if text.is_empty() {
        return Err("selector dof must include x, y, or z".into());
    }
    for c in text.chars() {
        let i = match c {
            'x' => 0,
            'y' => 1,
            'z' => 2,
            _ => return Err(format!("unsupported displacement component '{c}'")),
        };
        result[i] = true;
    }
    Ok(result)
}
fn inverse(a: Block) -> Result<Block, String> {
    let [a, b, c] = a;
    let det = a[0] * (b[1] * c[2] - b[2] * c[1]) - a[1] * (b[0] * c[2] - b[2] * c[0])
        + a[2] * (b[0] * c[1] - b[1] * c[0]);
    if !det.is_finite() || det.abs() < 1e-30 {
        return Err("singular block diagonal in FEA preconditioner".into());
    }
    Ok([
        [
            (b[1] * c[2] - b[2] * c[1]) / det,
            (a[2] * c[1] - a[1] * c[2]) / det,
            (a[1] * b[2] - a[2] * b[1]) / det,
        ],
        [
            (b[2] * c[0] - b[0] * c[2]) / det,
            (a[0] * c[2] - a[2] * c[0]) / det,
            (a[2] * b[0] - a[0] * b[2]) / det,
        ],
        [
            (b[0] * c[1] - b[1] * c[0]) / det,
            (a[1] * c[0] - a[0] * c[1]) / det,
            (a[0] * b[1] - a[1] * b[0]) / det,
        ],
    ])
}
impl SparseBlock {
    pub(super) fn multiply(&self, x: &[Point]) -> Vec<Point> {
        self.rows
            .iter()
            .map(|row| {
                let mut out = [0.0; 3];
                for (j, m) in row {
                    for a in 0..3 {
                        for b in 0..3 {
                            out[a] += m[a][b] * x[*j][b];
                        }
                    }
                }
                out
            })
            .collect()
    }

    fn residual(&self, x: &[Point], rhs: &[Point]) -> Vec<Point> {
        let mut residual = self.multiply(x);
        for (value, load) in residual.iter_mut().zip(rhs) {
            for component in 0..3 {
                value[component] = load[component] - value[component];
            }
        }
        residual
    }
}

impl SparseCholesky {
    // Numeric values are bounded by the validated geometry and sampling limits in this routine.
    #[allow(clippy::cast_possible_truncation)]
    fn factor(matrix: &SparseBlock) -> Result<Option<Self>, String> {
        let dofs = matrix.rows.len().saturating_mul(3);
        if u32::try_from(dofs).is_err() {
            return Ok(None);
        }
        let matrix_bytes = matrix
            .rows
            .iter()
            .map(|row| row.capacity().saturating_mul(size_of::<(usize, Block)>()))
            .fold(0usize, usize::saturating_add);
        let triplet_upper_bound = matrix
            .rows
            .iter()
            .enumerate()
            .map(|(row, blocks)| blocks.partition_point(|(column, _)| *column <= row))
            .fold(0usize, usize::saturating_add)
            .saturating_mul(9);
        let csc_bytes = triplet_upper_bound
            .saturating_mul(size_of::<f64>() + size_of::<u32>())
            .saturating_add(dofs.saturating_add(1).saturating_mul(size_of::<u32>()));
        let resident_bytes = matrix_bytes.saturating_add(csc_bytes);
        let triplet_bytes = triplet_upper_bound.saturating_mul(size_of::<Triplet<u32, u32, f64>>());
        if resident_bytes.saturating_add(triplet_bytes) > DIRECT_SOLVER_MEMORY_BUDGET {
            return Ok(None);
        }
        let mut entries = Vec::new();
        if entries.try_reserve_exact(triplet_upper_bound).is_err() {
            return Ok(None);
        }
        for (row, blocks) in matrix.rows.iter().enumerate() {
            for (column, block) in blocks {
                if *column > row {
                    break;
                }
                for (i, components) in block.iter().enumerate() {
                    for (j, &value) in components.iter().enumerate() {
                        if value != 0.0 && (row != *column || j <= i) {
                            entries.push(Triplet::new(
                                (3 * row + i) as u32,
                                (3 * column + j) as u32,
                                value,
                            ));
                        }
                    }
                }
            }
        }
        let Ok(sparse) = SparseColMat::try_new_from_triplets(dofs, dofs, &entries) else {
            return Ok(None);
        };
        drop(entries);
        let Ok(symbolic) = factorize_symbolic_cholesky(
            sparse.symbolic(),
            Side::Lower,
            SymmetricOrdering::Amd,
            Default::default(),
        ) else {
            return Ok(None);
        };
        let scratch = symbolic.factorize_numeric_llt_scratch::<f64>(Par::Seq, Default::default());
        // A scalar index for each factor value overestimates index storage in
        // supernodal factors, which store one index per row of a block.
        let factor_bytes = symbolic
            .len_val()
            .saturating_mul(size_of::<f64>() + size_of::<u32>());
        if resident_bytes
            .saturating_add(factor_bytes)
            .saturating_add(scratch.unaligned_bytes_required())
            > DIRECT_SOLVER_MEMORY_BUDGET
        {
            return Ok(None);
        }
        let Ok(mut workspace) = MemBuffer::try_new(scratch) else {
            return Ok(None);
        };
        let mut values = Vec::new();
        if values.try_reserve_exact(symbolic.len_val()).is_err() {
            return Ok(None);
        }
        values.resize(symbolic.len_val(), 0.0);
        symbolic
            .factorize_numeric_llt(
                &mut values,
                sparse.as_ref(),
                Side::Lower,
                Default::default(),
                Par::Seq,
                MemStack::new(&mut workspace),
                Default::default(),
            )
            .map_err(|error| {
                format!(
                    "FEA stiffness Cholesky failed ({error:?}); check constraints and mesh quality"
                )
            })?;
        Ok(Some(Self { symbolic, values }))
    }

    fn solve(
        &self,
        matrix: &SparseBlock,
        rhs: &[Point],
        tolerance: f64,
    ) -> Result<Vec<Point>, String> {
        let factor = LltRef::new(&self.symbolic, &self.values);
        let scratch = self.symbolic.solve_in_place_scratch::<f64>(1, Par::Seq);
        let mut workspace = MemBuffer::try_new(scratch)
            .map_err(|_| "insufficient memory for the FEA solve workspace")?;
        let mut x = vec![[0.0; 3]; rhs.len()];
        let mut residual = rhs.to_vec();
        let rhs_norm = vec_dot(rhs, rhs).sqrt();
        if rhs_norm == 0.0 {
            return Ok(x);
        }
        for _ in 0..3 {
            let mut correction = Mat::from_fn(rhs.len() * 3, 1, |i, _| residual[i / 3][i % 3]);
            factor.solve_in_place_with_conj(
                Conj::No,
                correction.as_mut(),
                Par::Seq,
                MemStack::new(&mut workspace),
            );
            for (i, node) in x.iter_mut().enumerate() {
                for (component, value) in node.iter_mut().enumerate() {
                    *value += correction[(3 * i + component, 0)];
                }
            }
            residual = matrix.residual(&x, rhs);
            if vec_dot(&residual, &residual).sqrt() <= tolerance * rhs_norm {
                return Ok(x);
            }
        }
        let achieved = vec_dot(&residual, &residual).sqrt() / rhs_norm;
        Err(format!(
            "FEA Cholesky solve exceeded relative residual tolerance {tolerance:.1e} (achieved {achieved:.3e}); check constraints and mesh quality"
        ))
    }
}
pub(super) fn vec_dot(a: &[Point], b: &[Point]) -> f64 {
    a.iter().zip(b).map(|(x, y)| element::dot(*x, *y)).sum()
}
fn axpy(y: &mut [Point], a: f64, x: &[Point]) {
    for (v, w) in y.iter_mut().zip(x) {
        for i in 0..3 {
            v[i] += a * w[i];
        }
    }
}
fn block_multiply(m: &Block, v: Point) -> Point {
    std::array::from_fn(|i| (0..3).map(|j| m[i][j] * v[j]).sum())
}
#[allow(
    clippy::needless_range_loop,
    reason = "Indexing keeps the parallel numeric matrix and vector dimensions aligned."
)]
fn incomplete_cholesky(matrix: &SparseBlock) -> Option<IncompleteCholesky> {
    let dofs = matrix.rows.len().checked_mul(3)?;
    let mut values = vec![Vec::<(usize, f64)>::new(); dofs];
    for (node, row) in matrix.rows.iter().enumerate() {
        for (other, block) in row {
            for a in 0..3 {
                for b in 0..3 {
                    let i = node * 3 + a;
                    let j = *other * 3 + b;
                    if j <= i && block[a][b] != 0.0 {
                        values[i].push((j, block[a][b]));
                    }
                }
            }
        }
    }
    let max_diagonal = values
        .iter()
        .enumerate()
        .filter_map(|(i, row)| row.iter().find(|(j, _)| *j == i).map(|(_, value)| *value))
        .fold(0.0, f64::max);
    if !max_diagonal.is_finite() || max_diagonal <= 0.0 {
        return None;
    }
    // IC(0) can break down on an irregular ordering even for a positive-definite
    // matrix. Retry with scale-relative shifts; reject it if a useful factor fails.
    for shift_ratio in [0.0, 1e-12, 1e-10, 1e-8, 1e-6, 1e-4] {
        let shift = max_diagonal * shift_ratio;
        let mut lower = vec![Vec::<(usize, f64)>::new(); dofs];
        let mut diagonal: Vec<f64> = vec![0.0; dofs];
        let mut valid = true;
        for i in 0..dofs {
            for &(j, aij) in &values[i] {
                if j == i {
                    continue;
                }
                let mut sum = aij;
                for &(k, lik) in &lower[i] {
                    if k >= j {
                        break;
                    }
                    if let Ok(index) = lower[j].binary_search_by_key(&k, |entry| entry.0) {
                        sum -= lik * lower[j][index].1;
                    }
                }
                if diagonal[j] <= 0.0 || !diagonal[j].is_finite() {
                    valid = false;
                    break;
                }
                lower[i].push((j, sum / diagonal[j]));
            }
            if !valid {
                break;
            }
            let pivot = values[i]
                .iter()
                .find(|(j, _)| *j == i)
                .map_or(0.0, |(_, value)| *value)
                + shift
                - lower[i].iter().map(|(_, value)| value * value).sum::<f64>();
            if !pivot.is_finite() || pivot <= max_diagonal * 1e-14 {
                valid = false;
                break;
            }
            diagonal[i] = pivot.sqrt();
        }
        if !valid {
            continue;
        }
        return Some(IncompleteCholesky { lower, diagonal });
    }
    None
}
fn apply_preconditioner(
    matrix: &SparseBlock,
    preconditioner: &Preconditioner,
    r: &[Point],
) -> Vec<Point> {
    if let Some(ic0) = &preconditioner.ic0 {
        let dofs = r.len() * 3;
        let mut work = r.to_vec();
        for i in 0..dofs {
            let node = i / 3;
            let component = i % 3;
            let mut value = work[node][component];
            for &(j, coefficient) in &ic0.lower[i] {
                value -= coefficient * work[j / 3][j % 3];
            }
            work[node][component] = value / ic0.diagonal[i];
        }
        for i in (0..dofs).rev() {
            let node = i / 3;
            let component = i % 3;
            let value = work[node][component] / ic0.diagonal[i];
            work[node][component] = value;
            for &(j, coefficient) in &ic0.lower[i] {
                work[j / 3][j % 3] -= coefficient * value;
            }
        }
        return work;
    }
    let n = r.len();
    // Forward solve with D + L.
    let mut y = vec![[0.0; 3]; n];
    for i in 0..n {
        let mut value = r[i];
        for (j, block) in &matrix.rows[i] {
            if *j < i {
                let term = block_multiply(block, y[*j]);
                for c in 0..3 {
                    value[c] -= term[c];
                }
            }
        }
        y[i] = block_multiply(&preconditioner.inverse_diagonal[i], value);
    }
    // Multiply by D and back solve with D + L^T.
    let mut z = vec![[0.0; 3]; n];
    for i in (0..n).rev() {
        let mut value = block_multiply(&preconditioner.diagonal[i], y[i]);
        for (j, block) in &matrix.rows[i] {
            if *j > i {
                let term = block_multiply(block, z[*j]);
                for c in 0..3 {
                    value[c] -= term[c];
                }
            }
        }
        z[i] = block_multiply(&preconditioner.inverse_diagonal[i], value);
    }
    z
}
pub(super) fn solve_system(
    matrix: &SparseBlock,
    rhs: &[Point],
    solver: &LinearSolver,
    relative_tolerance: f64,
) -> Result<Vec<Point>, String> {
    if !relative_tolerance.is_finite() || relative_tolerance <= 0.0 || relative_tolerance >= 1.0 {
        return Err("FEA relative tolerance must be finite and in (0, 1)".into());
    }
    match solver {
        LinearSolver::Direct(factor) => factor.solve(matrix, rhs, relative_tolerance),
        LinearSolver::Iterative(preconditioner) => {
            cg(matrix, rhs, preconditioner, relative_tolerance)
        }
    }
}

fn cg(
    matrix: &SparseBlock,
    rhs: &[Point],
    preconditioner: &Preconditioner,
    relative_tolerance: f64,
) -> Result<Vec<Point>, String> {
    let mut x = vec![[0.0; 3]; rhs.len()];
    let mut r = rhs.to_vec();
    let mut z = apply_preconditioner(matrix, preconditioner, &r);
    let mut p = z.clone();
    let mut rz = vec_dot(&r, &z);
    let rhs_norm = vec_dot(rhs, rhs).sqrt();
    if rhs_norm == 0.0 {
        return Ok(x);
    }
    let target = rhs_norm * relative_tolerance;
    // Let larger, irregular meshes take more Krylov steps, while bounding worst-case
    // work. Periodic residual replacement controls loss of conjugacy from roundoff.
    let max_iterations = rhs.len().saturating_mul(8).clamp(3_000, 20_000);
    for iteration in 0..max_iterations {
        let ap = matrix.multiply(&p);
        let pap = vec_dot(&p, &ap);
        if !pap.is_finite() || pap <= 0.0 {
            return Err("FEA CG encountered a non-positive curvature (underconstrained or invalid stiffness matrix)".into());
        }
        let alpha = rz / pap;
        axpy(&mut x, alpha, &p);
        axpy(&mut r, -alpha, &ap);
        let recurrence_norm = vec_dot(&r, &r).sqrt();
        let mut restart = false;
        if recurrence_norm <= target || (iteration + 1) % 100 == 0 {
            let actual = matrix.residual(&x, rhs);
            let actual_norm = vec_dot(&actual, &actual).sqrt();
            if actual_norm <= target {
                return Ok(x);
            }
            let drift = actual
                .iter()
                .zip(&r)
                .map(|(a, b)| (0..3).map(|c| (a[c] - b[c]) * (a[c] - b[c])).sum::<f64>())
                .sum::<f64>()
                .sqrt();
            // Preserve CG conjugacy when the recurrence remains trustworthy. Replace
            // it only when roundoff has materially separated it from b - A*x.
            if recurrence_norm <= target || drift > 0.1 * actual_norm {
                r = actual;
                restart = true;
            }
        }
        z = apply_preconditioner(matrix, preconditioner, &r);
        let next = vec_dot(&r, &z);
        if !next.is_finite() || next <= 0.0 || rz == 0.0 {
            return Err("FEA CG residual became non-finite".into());
        }
        if restart {
            p.clone_from(&z);
        } else {
            let beta = next / rz;
            for i in 0..p.len() {
                for j in 0..3 {
                    p[i][j] = z[i][j] + beta * p[i][j];
                }
            }
        }
        rz = next;
    }
    let actual = matrix.residual(&x, rhs);
    let achieved = vec_dot(&actual, &actual).sqrt() / rhs_norm;
    Err(format!(
        "FEA CG did not converge within {max_iterations} iterations (relative tolerance {relative_tolerance:.1e}; achieved true relative residual {achieved:.3e}); add constraints or refine/repair the mesh"
    ))
}

/// Assemble stiffness after homogeneous constraints and prepare a reusable solver.
#[allow(
    clippy::needless_range_loop,
    reason = "Element block indices align the local stiffness matrix with cell node indices."
)]
pub(super) fn stiffness_matrix(
    mesh: &QuadraticMesh,
    young: f64,
    poisson: f64,
    constrained: &BTreeSet<(usize, usize)>,
) -> Result<(SparseBlock, LinearSolver), String> {
    if !young.is_finite() || young <= 0.0 || !poisson.is_finite() || !(0.0..0.5).contains(&poisson)
    {
        return Err("FEA requires E > 0 and nu in [0, 0.5)".into());
    }
    if constrained.is_empty() {
        return Err("FEA needs at least one fixed selector".into());
    }
    let n = mesh.points.len();
    let lambda = young * poisson / ((1.0 + poisson) * (1.0 - 2.0 * poisson));
    let mu = young / (2.0 * (1.0 + poisson));
    let mut assembly = vec![BTreeMap::<usize, Block>::new(); n];
    for cell in &mesh.cells {
        let corners = [
            mesh.points[cell[0]],
            mesh.points[cell[1]],
            mesh.points[cell[2]],
            mesh.points[cell[3]],
        ];
        let (gradients, volume) = element::barycentric_gradients(corners)?;
        let local = element::stiffness(gradients, volume, lambda, mu);
        for i in 0..10 {
            for j in 0..10 {
                let target = assembly[cell[i]].entry(cell[j]).or_insert_with(zero_block);
                add_block(target, local[i][j]);
            }
        }
    }
    for row in 0..n {
        for (col, block) in assembly[row].iter_mut() {
            for a in 0..3 {
                for b in 0..3 {
                    if constrained.contains(&(row, a)) || constrained.contains(&(*col, b)) {
                        block[a][b] = 0.0;
                    }
                }
            }
        }
    }
    for &(node, axis) in constrained {
        let diagonal = assembly[node].entry(node).or_insert_with(zero_block);
        diagonal[axis][axis] = 1.0;
    }
    let matrix = SparseBlock {
        rows: assembly
            .into_iter()
            .map(|row| row.into_iter().collect())
            .collect(),
    };
    if let Some(factor) = SparseCholesky::factor(&matrix)? {
        return Ok((matrix, LinearSolver::Direct(factor)));
    }
    let mut diagonal_blocks = Vec::with_capacity(n);
    let mut inverse_diagonal = Vec::with_capacity(n);
    for node in 0..n {
        let mut diagonal = matrix.rows[node]
            .iter()
            .find(|(col, _)| *col == node)
            .map(|(_, block)| *block)
            .ok_or("missing stiffness diagonal")?;
        for axis in 0..3 {
            if constrained.contains(&(node, axis)) {
                for j in 0..3 {
                    diagonal[axis][j] = 0.0;
                    diagonal[j][axis] = 0.0;
                }
                diagonal[axis][axis] = 1.0;
            }
        }
        inverse_diagonal.push(inverse(diagonal)?);
        diagonal_blocks.push(diagonal);
    }
    let ic0 = incomplete_cholesky(&matrix);
    Ok((
        matrix,
        LinearSolver::Iterative(Preconditioner {
            diagonal: diagonal_blocks,
            inverse_diagonal,
            ic0,
        }),
    ))
}
fn distance(a: Point, b: Point) -> f64 {
    element::dot(element::subtract(a, b), element::subtract(a, b)).sqrt()
}

pub(super) fn pressure_traction(normal: Point, pressure_mpa: f64, area: f64) -> Point {
    normal.map(|component| -component * pressure_mpa * area / 3.0)
}

fn stress_at_probe(nodes: &[(Point, f64)], probe: Point) -> Option<f64> {
    let nearest = nodes
        .iter()
        .map(|(point, _)| distance(*point, probe))
        .fold(f64::INFINITY, f64::min);
    // Each node appears once per cell sharing it; averaging those copies (nodal averaging) removes the
    // per-element jump that made a max-over-cells probe oscillate between mesh levels.
    let (sum, count) = nodes
        .iter()
        .filter(|(point, _)| (distance(*point, probe) - nearest).abs() <= 1e-9)
        .fold((0.0, 0usize), |(sum, count), (_, stress)| {
            (sum + stress, count + 1)
        });
    (count > 0).then(|| sum / count as f64)
}

/// Where stresses may be singular: the nodes of each support, and the loaded nodes.
#[derive(Default)]
pub(super) struct Near {
    pub supports: Vec<Vec<Point>>,
    pub loads: Vec<Point>,
}

impl Near {
    pub fn distance(&self, point: Point) -> f64 {
        self.supports
            .iter()
            .flatten()
            .chain(&self.loads)
            .map(|near| distance(point, *near))
            .fold(f64::INFINITY, f64::min)
    }

    /// Extrapolate the judged stresses (outside the excluded zone) to each support and return the highest. The peaks
    /// of two bands, each at most `singular_mm` deep, give a line to distance 0; a stress that does not rise toward
    /// the support is taken as it is. `None`: a support has no two bands.
    pub fn support_stress(&self, samples: &[(Point, f64)], singular_mm: f64) -> Option<f64> {
        let mut highest = 0.0_f64;
        for support in &self.supports {
            let rows: Vec<_> = samples
                .iter()
                .map(|&(point, stress)| {
                    let near = support.iter().map(|node| distance(point, *node));
                    (near.fold(f64::INFINITY, f64::min), stress)
                })
                .collect();
            let nearest = |from: f64| {
                rows.iter()
                    .map(|row| row.0)
                    .filter(|distance| *distance >= from)
                    .reduce(f64::min)
            };
            let first = nearest(0.0)?;
            let farthest = rows.iter().map(|row| row.0).fold(first, f64::max);
            let depth = singular_mm.min((farthest - first) / 2.0);
            if depth <= 1e-9 {
                return None;
            }
            let second = nearest(first + depth)?;
            let peak = |from: f64, to: f64| {
                rows.iter()
                    .filter(|row| (from..to).contains(&row.0))
                    .copied()
                    .max_by(|a, b| a.1.total_cmp(&b.1))
            };
            let (near, near_stress) = peak(first, first + depth)?;
            let (far, far_stress) = peak(second, second + depth)?;
            // Two peaks on either side of the band limit are no base for a slope: at least half a band.
            let slope = (near_stress - far_stress).max(0.0) / (far - near).max(depth / 2.0);
            highest = highest.max(near_stress + slope * near);
        }
        Some(highest)
    }
}

/// Solve one static, linear-elastic P2 tetrahedral level (units mm, N, MPa).
pub(super) fn level(
    mesh: &QuadraticMesh,
    young: f64,
    poisson: f64,
    fixed: &[Value],
    loads: &[Value],
    singular_mm: f64,
    probe_selector: Option<StressProbe>,
) -> Result<Level, String> {
    if !young.is_finite() || young <= 0.0 || !poisson.is_finite() || !(0.0..0.5).contains(&poisson)
    {
        return Err("FEA requires E > 0 and nu in [0, 0.5)".into());
    }
    if !singular_mm.is_finite() || singular_mm < 0.0 {
        return Err("singular_mm must be finite and nonnegative".into());
    }
    if fixed.is_empty() {
        return Err("FEA needs at least one fixed selector".into());
    }
    let n = mesh.points.len();
    let mesh_volume = mesh
        .cells
        .iter()
        .map(|cell| {
            let corners = [
                mesh.points[cell[0]],
                mesh.points[cell[1]],
                mesh.points[cell[2]],
                mesh.points[cell[3]],
            ];
            element::barycentric_gradients(corners).map(|(_, volume)| volume)
        })
        .collect::<Result<Vec<_>, _>>()?
        .into_iter()
        .sum::<f64>();
    if !mesh_volume.is_finite() || mesh_volume <= 0.0 || mesh.cells.is_empty() {
        return Err("FEA mesh must have positive finite volume and elements".into());
    }
    let mut constrained = BTreeSet::<(usize, usize)>::new();
    let mut near = Near::default();
    for selector in fixed {
        let region = Selector::parse(selector)?;
        let components = selected_components(selector)?;
        let mut count = 0;
        let mut support = Vec::new();
        for (node, &point) in mesh.points.iter().enumerate() {
            if region.contains(point) {
                support.push(point);
                for (axis, on) in components.iter().enumerate() {
                    if *on {
                        constrained.insert((node, axis));
                        count += 1;
                    }
                }
            }
        }
        if count == 0 {
            return Err("fixed selector selects no displacement DOF".into());
        }
        near.supports.push(support);
    }
    let mut rhs = vec![[0.0; 3]; n];
    let mut applied_force_n = [0.0; 3];
    let pressure_normals = if loads.iter().any(|load| load.get("pressure_mpa").is_some()) {
        Some(boundary_outward_normals(mesh)?)
    } else {
        None
    };
    for selector in loads {
        let region = Selector::parse(selector)?;
        let force_n = selector.get("force_N").and_then(point);
        let pressure_mpa = selector
            .get("pressure_mpa")
            .and_then(|v| scad_core::num::finite(v, "pressure_mpa").ok());
        if force_n.is_none() && !pressure_mpa.is_some_and(|p| p.is_finite() && p != 0.0) {
            return Err("load needs finite force_N [Fx, Fy, Fz] or nonzero pressure_mpa".into());
        }
        let mut selected = 0usize;
        let mut area = 0.0;
        for face in &mesh.boundary {
            let corners = [
                mesh.points[face[0]],
                mesh.points[face[1]],
                mesh.points[face[2]],
            ];
            let center =
                std::array::from_fn(|i| (corners[0][i] + corners[1][i] + corners[2][i]) / 3.0);
            if region.contains_boundary_face(center, corners) {
                let cross = element::cross(
                    element::subtract(corners[1], corners[0]),
                    element::subtract(corners[2], corners[0]),
                );
                let face_area = element::dot(cross, cross).sqrt() * 0.5;
                if !face_area.is_finite() || face_area <= 0.0 {
                    return Err("load selector intersects a degenerate boundary face".into());
                }
                area += face_area;
                selected += 1;
                near.loads.extend(corners);
            }
        }
        if selected == 0 || area <= 0.0 {
            return Err("load selector selects no boundary face".into());
        }
        // For constant traction on a straight-sided P2 triangle, each midside
        // shape function integrates to A/3 and each corner shape to zero.
        for (face_index, face) in mesh.boundary.iter().enumerate() {
            let corners = [
                mesh.points[face[0]],
                mesh.points[face[1]],
                mesh.points[face[2]],
            ];
            let center =
                std::array::from_fn(|i| (corners[0][i] + corners[1][i] + corners[2][i]) / 3.0);
            if region.contains_boundary_face(center, corners) {
                let cross = element::cross(
                    element::subtract(corners[1], corners[0]),
                    element::subtract(corners[2], corners[0]),
                );
                let face_area = element::dot(cross, cross).sqrt() * 0.5;
                let traction = if let Some(force) = force_n {
                    force.map(|component| component * face_area / (3.0 * area))
                } else {
                    let pressure = pressure_mpa.unwrap_or_default();
                    let normal = pressure_normals
                        .as_ref()
                        .and_then(|normals| normals.get(face_index))
                        .copied()
                        .ok_or("pressure boundary normal is unavailable")?;
                    pressure_traction(normal, pressure, face_area)
                };
                for axis in 0..3 {
                    applied_force_n[axis] += traction[axis] * 3.0;
                }
                for node in &face[3..6] {
                    for i in 0..3 {
                        rhs[*node][i] += traction[i];
                    }
                }
            }
        }
    }
    for &(node, axis) in &constrained {
        rhs[node][axis] = 0.0;
    }
    let (matrix, solver) = stiffness_matrix(mesh, young, poisson, &constrained)?;
    let lambda = young * poisson / ((1.0 + poisson) * (1.0 - 2.0 * poisson));
    let mu = young / (2.0 * (1.0 + poisson));
    let displacement = solve_system(&matrix, &rhs, &solver, STATIC_SOLVE_RELATIVE_TOLERANCE)?;
    let mut displacement_max = 0.0;
    let mut displacement_at = [0.0; 3];
    for (node, &point) in mesh.points.iter().take(mesh.corner_count).enumerate() {
        let value = element::dot(displacement[node], displacement[node]).sqrt();
        if value > displacement_max {
            displacement_max = value;
            displacement_at = point;
        }
    }
    let mut peak = 0.0;
    let mut excluded_peak = 0.0_f64;
    let mut stress_at = [0.0; 3];
    let mut stress_probe_value = None;
    let mut stress_probe_distance = f64::INFINITY;
    let mut stress_probe_nodes = Vec::new();
    let mut eligible = 0usize;
    let mut judged = BTreeMap::<usize, (Point, f64)>::new();
    for cell in &mesh.cells {
        let corners = [
            mesh.points[cell[0]],
            mesh.points[cell[1]],
            mesh.points[cell[2]],
            mesh.points[cell[3]],
        ];
        let (bary, _) = element::barycentric_gradients(corners)?;
        let local_displacement = std::array::from_fn(|i| displacement[cell[i]]);
        for corner in 0..4 {
            let mut bary_at = [0.0; 4];
            bary_at[corner] = 1.0;
            let gradients = element::shape_gradients(bary, bary_at);
            let stress = element::von_mises(gradients, local_displacement, lambda, mu);
            let point = corners[corner];
            if near.distance(point) >= singular_mm {
                let highest = judged.entry(cell[corner]).or_insert((point, stress));
                highest.1 = highest.1.max(stress);
                if let Some(StressProbe::Point(_, component)) = probe_selector {
                    let sampled = if matches!(component, element::StressComponent::VonMises) {
                        stress
                    } else {
                        component.value(element::stress_tensor(
                            gradients,
                            local_displacement,
                            lambda,
                            mu,
                        ))
                    };
                    stress_probe_nodes.push((point, sampled));
                } else if let Some(StressProbe::XPlane(probe_mm, component)) = probe_selector {
                    let probe_distance = (point[0] - probe_mm).abs();
                    let sampled = if matches!(component, element::StressComponent::VonMises) {
                        stress
                    } else {
                        component.value(element::stress_tensor(
                            gradients,
                            local_displacement,
                            lambda,
                            mu,
                        ))
                    };
                    if probe_distance < stress_probe_distance {
                        stress_probe_distance = probe_distance;
                        stress_probe_value = Some(sampled);
                    } else if probe_distance <= stress_probe_distance + 1e-9
                        && sampled > stress_probe_value.unwrap_or(f64::NEG_INFINITY)
                    {
                        stress_probe_value = Some(sampled);
                    }
                }
                eligible += 1;
                if stress > peak {
                    peak = stress;
                    stress_at = point;
                }
            } else {
                excluded_peak = excluded_peak.max(stress);
            }
        }
    }
    if eligible == 0 {
        return Err(format!(
            "singular_mm {singular_mm} excludes the whole part: lower it"
        ));
    }
    if let Some(StressProbe::Point(probe, _component)) = probe_selector {
        stress_probe_value = stress_at_probe(&stress_probe_nodes, probe);
    }
    if !peak.is_finite() || !displacement_max.is_finite() {
        return Err("FEA solution contains non-finite stress or displacement".into());
    }
    let judged: Vec<_> = judged.into_values().collect();
    Ok(Level {
        dofs: n * 3,
        element_count: mesh.cells.len(),
        mesh_volume,
        stress: peak,
        stress_at,
        excluded_peak,
        singular_mm,
        support_stress: near.support_stress(&judged, singular_mm),
        stress_probe: stress_probe_value,
        displacement: displacement_max,
        displacement_at,
        applied_force_n,
        displacements: displacement.into_iter().enumerate().collect(),
    })
}

fn boundary_outward_normal(
    mesh: &QuadraticMesh,
    corners: [usize; 3],
    cell: &[usize; 10],
) -> Result<Point, String> {
    let opposite = cell[..4]
        .iter()
        .copied()
        .find(|node| !corners.contains(node))
        .ok_or("pressure boundary face has no opposite tetrahedron node")?;
    let a = mesh.points[corners[0]];
    let b = mesh.points[corners[1]];
    let c = mesh.points[corners[2]];
    let center = std::array::from_fn(|i| (a[i] + b[i] + c[i]) / 3.0);
    let mut normal = element::cross(element::subtract(b, a), element::subtract(c, a));
    let norm = element::dot(normal, normal).sqrt();
    if norm <= 0.0 || !norm.is_finite() {
        return Err("pressure boundary face is degenerate".into());
    }
    normal = normal.map(|component| component / norm);
    if element::dot(normal, element::subtract(mesh.points[opposite], center)) > 0.0 {
        normal = normal.map(|component| -component);
    }
    Ok(normal)
}

pub(super) fn boundary_outward_normals(mesh: &QuadraticMesh) -> Result<Vec<Point>, String> {
    let mut boundary_indices = BTreeMap::new();
    for (index, face) in mesh.boundary.iter().enumerate() {
        let mut key = [face[0], face[1], face[2]];
        key.sort_unstable();
        boundary_indices.insert(key, index);
    }
    let mut normals = vec![[0.0; 3]; mesh.boundary.len()];
    let mut found = vec![false; mesh.boundary.len()];
    for cell in &mesh.cells {
        for local_face in element::FACES {
            let corners = local_face.map(|i| cell[i]);
            let mut key = corners;
            key.sort_unstable();
            if let Some(&index) = boundary_indices.get(&key) {
                normals[index] = boundary_outward_normal(mesh, corners, cell)?;
                found[index] = true;
            }
        }
    }
    if found.iter().any(|seen| !seen) {
        return Err("pressure boundary face has no adjacent tetrahedron".into());
    }
    Ok(normals)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fea::{element::QuadraticMesh, mesh::Tetrahedra};

    #[test]
    fn point_probe_averages_the_nearest_node_over_the_cells_sharing_it() {
        let nodes = [
            ([0.0, 0.0, 0.0], 10.0),
            ([2.0, 0.0, 0.0], 30.0),
            ([0.0, 2.0, 0.0], 20.0),
        ];
        let probe = [1.0, 0.0, 0.0];
        assert_eq!(stress_at_probe(&nodes, probe), Some(20.0));
        assert_eq!(stress_at_probe(&nodes, [20.0, 0.0, 0.0]), Some(30.0));
        let shared = [
            ([2.0, 0.0, 0.0], 30.0),
            ([2.0, 0.0, 0.0], 50.0),
            ([9.0, 0.0, 0.0], 99.0),
        ];
        assert_eq!(stress_at_probe(&shared, [2.1, 0.0, 0.0]), Some(40.0));
        assert_eq!(stress_at_probe(&[], probe), None);
    }

    #[test]
    fn stress_is_extrapolated_to_the_support_from_outside_the_zone() {
        // Cantilever, 39.12 MPa at the root, falling linearly to 0 at x = 100; 16 mm excluded at both ends.
        // Judged peak at x = 16: 0.84 x 39.12 = 32.86; at x = 32: 26.60. Line to 0: 32.86 + 16 x 6.26 / 16 = 39.12.
        let bending = |x: f64| ([x, 0.0, 0.0], 39.12 * (1.0 - x / 100.0));
        let samples: Vec<_> = (4..=21).map(|i| bending(f64::from(i) * 4.0)).collect();
        let near = Near {
            supports: vec![vec![[0.0; 3]]],
            loads: vec![[100.0, 0.0, 0.0]],
        };
        let at_root = near.support_stress(&samples, 16.0).expect("root stress");
        assert!((at_root - 39.12).abs() < 1e-9, "{at_root}");
        // A second support at the unloaded end does not rise (peak of its band x 68..84: 12.52) and hides nothing.
        let two = Near {
            supports: vec![vec![[100.0, 0.0, 0.0]], vec![[0.0; 3]]],
            loads: vec![],
        };
        let highest = two.support_stress(&samples, 16.0).expect("both supports");
        assert!((highest - 39.12).abs() < 1e-9, "{highest}");
        let flat: Vec<_> = samples.iter().map(|&(point, _)| (point, 5.0)).collect();
        assert_eq!(near.support_stress(&flat, 16.0), Some(5.0));
        // One distance only gives no slope, so the support stress is unknown.
        assert_eq!(near.support_stress(&samples[..1], 16.0), None);
        assert_eq!(near.support_stress(&[], 16.0), None);
    }

    #[test]
    fn pressure_load_normal_points_into_the_solid_domain() -> Result<(), String> {
        let points = vec![[0., 0., 0.], [1., 0., 0.], [0., 1., 0.], [0., 0., 1.]];
        let cells = vec![[0, 1, 2, 3]];
        let quadratic = QuadraticMesh::from_linear(Tetrahedra { points, cells }, 1000)
            .map_err(|dofs| format!("unexpected dof count {dofs}"))?;
        let face_index = quadratic
            .boundary
            .iter()
            .position(|face| {
                face[..3].contains(&0) && face[..3].contains(&1) && face[..3].contains(&2)
            })
            .ok_or("expected z=0 boundary")?;
        let outward = boundary_outward_normals(&quadratic)?[face_index];
        assert!(
            outward[2] < -0.999,
            "pressure inward traction should point +z on bottom, outward={outward:?}"
        );
        Ok(())
    }

    #[test]
    fn signed_pressure_selects_inward_compression_or_outward_tension() {
        let outward = [0.0, 1.0, 0.0];
        assert_eq!(pressure_traction(outward, 10.0, 3.0), [0.0, -10.0, 0.0]);
        assert_eq!(pressure_traction(outward, -10.0, 3.0), [0.0, 10.0, 0.0]);
    }

    #[test]
    fn cube_tension_patch_matches_uniform_bar_solution() -> Result<(), String> {
        let points = vec![
            [0., 0., 0.],
            [1., 0., 0.],
            [1., 1., 0.],
            [0., 1., 0.],
            [0., 0., 1.],
            [1., 0., 1.],
            [1., 1., 1.],
            [0., 1., 1.],
        ];
        let cells = vec![
            [0, 1, 2, 6],
            [0, 2, 3, 6],
            [0, 3, 7, 6],
            [0, 7, 4, 6],
            [0, 4, 5, 6],
            [0, 5, 1, 6],
        ];
        let quadratic = QuadraticMesh::from_linear(Tetrahedra { points, cells }, 1000)
            .map_err(|n| format!("unexpected dof count {n}"))?;
        // The exact affine uniaxial solution is u=(eps*x,-nu*eps*y,-nu*eps*z).
        // Minimal point constraints remove the remaining rigid modes without
        // suppressing its Poisson contraction on the supported end.
        let fixed = [
            serde_json::json!({"plane":"x","at":0.0,"dof":"x"}),
            serde_json::json!({"box":[[0.0,0.0,0.0],[0.0,0.0,0.0]],"dof":"yz"}),
            serde_json::json!({"box":[[0.0,1.0,0.0],[0.0,1.0,0.0]],"dof":"z"}),
            serde_json::json!({"box":[[0.0,0.0,1.0],[0.0,0.0,1.0]],"dof":"y"}),
        ];
        let loads = [serde_json::json!({"plane":"x","at":1.0,"force_N":[1.0,0.0,0.0]})];
        let solved = level(&quadratic, 1000.0, 0.3, &fixed, &loads, 0.0, None)?;
        let exact_displacement = 0.001 * (1.0_f64 + 2.0 * 0.3_f64.powi(2)).sqrt();
        assert!(
            (solved.displacement - exact_displacement).abs() < 2e-8,
            "u={}",
            solved.displacement
        );
        assert!(
            (solved.stress - 1.0).abs() < 2e-6,
            "sigma={}",
            solved.stress
        );
        Ok(())
    }

    /// 40 x 4 x 4 mm steel cantilever, 10 x 2 x 2 cubes of six tetrahedra each.
    fn cantilever() -> Result<QuadraticMesh, String> {
        let (nx, ny, nz) = (10, 2, 2);
        let id = |i: usize, j: usize, k: usize| (k * (ny + 1) + j) * (nx + 1) + i;
        let mut points = Vec::new();
        for k in 0..=nz {
            for j in 0..=ny {
                for i in 0..=nx {
                    points.push([4.0 * i as f64, 2.0 * j as f64, 2.0 * k as f64]);
                }
            }
        }
        let mut cells = Vec::new();
        for k in 0..nz {
            for j in 0..ny {
                for i in 0..nx {
                    let v = [
                        id(i, j, k),
                        id(i + 1, j, k),
                        id(i + 1, j + 1, k),
                        id(i, j + 1, k),
                        id(i, j, k + 1),
                        id(i + 1, j, k + 1),
                        id(i + 1, j + 1, k + 1),
                        id(i, j + 1, k + 1),
                    ];
                    for [a, b] in [[1, 2], [2, 3], [3, 7], [7, 4], [4, 5], [5, 1]] {
                        cells.push([v[0], v[a], v[b], v[6]]);
                    }
                }
            }
        }
        QuadraticMesh::from_linear(Tetrahedra { points, cells }, 100_000)
            .map_err(|n| format!("unexpected dof count {n}"))
    }

    /// H5 metamorphic relations of linear statics: doubling the load doubles the deflection and
    /// the stress (relative 1e-6, solver tolerance 1e-8); reversing it keeps the magnitudes and
    /// flips the field, so F and -F applied together leave no displacement (1e-6 of |u(F)|).
    #[test]
    fn linear_load_scaling_and_reversal() -> Result<(), String> {
        let mesh = cantilever()?;
        let fixed = [serde_json::json!({"plane":"x","at":0.0,"dof":"xyz"})];
        let load = |f: f64| serde_json::json!({"plane":"x","at":40.0,"force_N":[0.0,0.0,f]});
        let solve = |loads: &[Value]| level(&mesh, 210_000.0, 0.3, &fixed, loads, 0.0, None);
        let base = solve(&[load(-100.0)])?;
        assert!(base.displacement > 1e-3, "u={}", base.displacement);
        let rel = |a: f64, b: f64| (a - b).abs() / b.abs();
        let double = solve(&[load(-200.0)])?;
        assert!(
            rel(double.displacement, 2.0 * base.displacement) < 1e-6,
            "u2={}",
            double.displacement
        );
        assert!(
            rel(double.stress, 2.0 * base.stress) < 1e-6,
            "s2={}",
            double.stress
        );
        let reversed = solve(&[load(100.0)])?;
        assert!(
            rel(reversed.displacement, base.displacement) < 1e-6,
            "u-={}",
            reversed.displacement
        );
        assert!(
            rel(reversed.stress, base.stress) < 1e-6,
            "s-={}",
            reversed.stress
        );
        assert_eq!(reversed.displacement_at, base.displacement_at);
        let both = solve(&[load(-100.0), load(100.0)])?;
        assert!(
            both.displacement <= 1e-6 * base.displacement,
            "u+-={}",
            both.displacement
        );
        Ok(())
    }
}
