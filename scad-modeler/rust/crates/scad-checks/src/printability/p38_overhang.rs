use super::{Face, cross, dot, norm, scale};
use scad_mesh::{Mesh, Point};
use std::collections::{BTreeMap, VecDeque};

const FLAT_DEG: f64 = 5.0;
const FACET_TOL_DEG: f64 = 1.0;
const CARRIED_COVER: f64 = 0.8;

pub(super) struct Overhang {
    pub compared_faces: usize,
    pub total_down_area: f64,
    pub worst_angle: Option<f64>,
    pub regions: Vec<(f64, Point)>,
    pub bridges: Vec<(f64, f64, Point)>,
    pub small: usize,
    pub arcs: usize,
    pub kept_faces: Vec<usize>,
}

/// Connected components using shared undirected triangle edges.
pub(super) fn regions(mesh: &Mesh, mask: &[bool]) -> Vec<Vec<usize>> {
    let n = mesh.faces.len();
    let mut edges: BTreeMap<(u32, u32), Vec<usize>> = BTreeMap::new();
    for (fi, face) in mesh.faces.iter().enumerate() {
        for (a, b) in [(face[0], face[1]), (face[1], face[2]), (face[2], face[0])] {
            edges.entry((a.min(b), a.max(b))).or_default().push(fi);
        }
    }
    let mut adj = vec![Vec::new(); n];
    for ids in edges.values() {
        for i in 0..ids.len() {
            for j in i + 1..ids.len() {
                adj[ids[i]].push(ids[j]);
                adj[ids[j]].push(ids[i]);
            }
        }
    }
    let mut seen = vec![false; n];
    let mut out = Vec::new();
    for seed in 0..n {
        if seed >= mask.len() || !mask[seed] || seen[seed] {
            continue;
        }
        seen[seed] = true;
        let mut q = VecDeque::from([seed]);
        let mut component = Vec::new();
        while let Some(i) = q.pop_front() {
            component.push(i);
            for &j in &adj[i] {
                if j < mask.len() && mask[j] && !seen[j] {
                    seen[j] = true;
                    q.push_back(j);
                }
            }
        }
        component.sort_unstable();
        out.push(component);
    }
    out
}

pub(super) fn region_area_center(faces: &[Face], indices: &[usize]) -> (f64, Point) {
    let area: f64 = indices.iter().map(|&i| faces[i].area).sum();
    let mut center = [0.0; 3];
    if area != 0.0 {
        for &i in indices {
            for k in 0..3 {
                center[k] += faces[i].center[k] * faces[i].area / area;
            }
        }
    }
    (area, center)
}

fn bridge_span(mesh: &Mesh, faces: &[Face], component: &[usize], up: Point) -> Option<f64> {
    let mut in_region = vec![false; mesh.faces.len()];
    for &i in component {
        if i < in_region.len() {
            in_region[i] = true;
        }
    }
    let mut edges: BTreeMap<(u32, u32), Vec<usize>> = BTreeMap::new();
    for (fi, face) in mesh.faces.iter().enumerate() {
        for (a, b) in [(face[0], face[1]), (face[1], face[2]), (face[2], face[0])] {
            edges.entry((a.min(b), a.max(b))).or_default().push(fi);
        }
    }
    let mean_h = component
        .iter()
        .map(|&i| dot(faces[i].center, up))
        .sum::<f64>()
        / component.len() as f64;
    if !mean_h.is_finite() {
        return None;
    }
    let mut mids = Vec::new();
    let mut carried_edges = Vec::new();
    for ((a, b), ids) in &edges {
        if ids.len() != 2 {
            continue;
        }
        let (i, j) = (ids[0], ids[1]);
        if in_region[i] == in_region[j] {
            continue;
        }
        let other = if in_region[i] { j } else { i };
        if dot(faces[other].center, up) < mean_h - 1e-4 {
            let Some(&pa) = mesh.vertices.get(*a as usize) else {
                continue;
            };
            let Some(&pb) = mesh.vertices.get(*b as usize) else {
                continue;
            };
            mids.push(scale([pa[0] + pb[0], pa[1] + pb[1], pa[2] + pb[2]], 0.5));
            carried_edges.push([pa, pb]);
        }
    }
    if mids.is_empty() {
        return None;
    }
    let helper = if up[0].abs() < 0.9 {
        [1.0, 0.0, 0.0]
    } else {
        [0.0, 1.0, 0.0]
    };
    let raw = cross(up, helper);
    let u = scale(raw, 1.0 / norm(raw));
    let v = cross(up, u);
    let mut reg = Vec::new();
    for &i in component {
        for &vi in &mesh.faces[i] {
            if let Some(&p) = mesh.vertices.get(vi as usize) {
                reg.push(p);
            }
        }
    }
    let mut spans = Vec::new();
    for ax in [u, v] {
        let ob = cross(up, ax);
        let (lo, hi) = extent(reg.iter().map(|&p| dot(p, ax)));
        let (olo, ohi) = extent(reg.iter().map(|&p| dot(p, ob)));
        if !lo.is_finite() || hi <= lo {
            continue;
        }
        let along: Vec<_> = mids.iter().map(|&p| dot(p, ax)).collect();
        let across: Vec<_> = carried_edges
            .iter()
            .map(|e| [dot(e[0], ob), dot(e[1], ob)])
            .collect();
        let ok_end = |lower: bool| {
            let vals: Vec<_> = (0..along.len())
                .filter(|&i| {
                    if lower {
                        along[i] <= lo + 0.1 * (hi - lo)
                    } else {
                        along[i] >= hi - 0.1 * (hi - lo)
                    }
                })
                .flat_map(|i| across[i])
                .collect();
            !vals.is_empty()
                && vals.iter().copied().fold(f64::NEG_INFINITY, f64::max)
                    - vals.iter().copied().fold(f64::INFINITY, f64::min)
                    >= CARRIED_COVER * (ohi - olo)
        };
        if ok_end(true) && ok_end(false) {
            spans.push(hi - lo);
        }
    }
    spans.into_iter().min_by(f64::total_cmp)
}

fn extent(values: impl Iterator<Item = f64>) -> (f64, f64) {
    values.fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), x| {
        (lo.min(x), hi.max(x))
    })
}

// Smallest-eigenvector Jacobi diagonalization of the symmetric 3x3 normal Gram matrix.
fn smallest_eigenvector(mut a: [[f64; 3]; 3]) -> Point {
    let mut v = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
    for _ in 0..24 {
        let (p, q) = [(0, 1), (0, 2), (1, 2)]
            .into_iter()
            .max_by(|&(p, q), &(r, s)| a[p][q].abs().total_cmp(&a[r][s].abs()))
            .unwrap_or((0, 1));
        if a[p][q].abs() < 1e-14 {
            break;
        }
        let tau = (a[q][q] - a[p][p]) / (2.0 * a[p][q]);
        let t = tau.signum() / (tau.abs() + (1.0 + tau * tau).sqrt());
        let c = 1.0 / (1.0 + t * t).sqrt();
        let s = t * c;
        let app = a[p][p];
        let aqq = a[q][q];
        let apq = a[p][q];
        a[p][p] = app - t * apq;
        a[q][q] = aqq + t * apq;
        a[p][q] = 0.0;
        a[q][p] = 0.0;
        for k in 0..3 {
            if k != p && k != q {
                let akp = a[k][p];
                let akq = a[k][q];
                a[k][p] = c * akp - s * akq;
                a[p][k] = a[k][p];
                a[k][q] = s * akp + c * akq;
                a[q][k] = a[k][q];
            }
        }
        for row in &mut v {
            let x = row[p];
            let y = row[q];
            row[p] = c * x - s * y;
            row[q] = s * x + c * y;
        }
    }
    let Some(k) = (0..3).min_by(|&i, &j| a[i][i].total_cmp(&a[j][j])) else {
        return [1.0, 0.0, 0.0];
    };
    let axis = [v[0][k], v[1][k], v[2][k]];
    scale(axis, 1.0 / norm(axis))
}

fn horizontal_arc(normals: &[Point]) -> bool {
    if normals.is_empty() {
        return false;
    }
    let mut gram = [[0.0; 3]; 3];
    for n in normals {
        for i in 0..3 {
            for j in 0..3 {
                gram[i][j] += n[i] * n[j];
            }
        }
    }
    let axis = smallest_eigenvector(gram);
    let horizontal = normals
        .iter()
        .map(|n| dot(*n, axis).abs())
        .fold(0.0, f64::max)
        < 3.0f64.to_radians().sin();
    let spread = if normals.len() > 1 {
        let first = normals[0];
        let reference = normals
            .iter()
            .min_by(|a, b| dot(**a, first).total_cmp(&dot(**b, first)))
            .unwrap_or(&normals[0]);
        normals
            .iter()
            .map(|n| dot(*n, *reference).clamp(-1.0, 1.0).acos())
            .fold(0.0, f64::max)
            .to_degrees()
    } else {
        0.0
    };
    horizontal && spread > 10.0
}

pub(super) fn analyze(
    mesh: &Mesh,
    faces: &[Face],
    up: Point,
    angle: f64,
    baseplate_eps: f64,
    min_region_mm2: f64,
) -> Overhang {
    let up = scale(up, 1.0 / norm(up));
    let min_h = faces
        .iter()
        .map(|f| dot(f.center, up))
        .fold(f64::INFINITY, f64::min);
    let heights: Vec<_> = faces.iter().map(|f| dot(f.center, up)).collect();
    let down: Vec<_> = faces
        .iter()
        .enumerate()
        .map(|(i, f)| (i, dot(f.normal, scale(up, -1.0))))
        .filter(|(i, c)| *c > 0.0 && heights[*i] > min_h + baseplate_eps)
        .collect();
    let total_down_area = down.iter().map(|(i, _)| faces[*i].area).sum();
    let theta: Vec<_> = down
        .iter()
        .map(|(_, c)| vector_angle_from_cosine(*c))
        .collect();
    let worst_angle = theta.iter().copied().min_by(f64::total_cmp);
    let compared_faces = if 90.0 - angle - FACET_TOL_DEG > 0.0 {
        mesh.faces.len()
    } else {
        0
    };
    let mut flagged = vec![false; faces.len()];
    for ((i, _), t) in down.iter().zip(&theta) {
        if *t < 90.0 - angle - FACET_TOL_DEG {
            flagged[*i] = true;
        }
    }
    let mut out = Overhang {
        compared_faces,
        total_down_area,
        worst_angle,
        regions: Vec::new(),
        bridges: Vec::new(),
        small: 0,
        arcs: 0,
        kept_faces: Vec::new(),
    };
    if angle < 90.0 {
        let mut flat = vec![false; faces.len()];
        for ((i, _), t) in down.iter().zip(&theta) {
            flat[*i] = flagged[*i] && *t < FLAT_DEG;
        }
        for c in regions(mesh, &flat) {
            if let Some(span) = bridge_span(mesh, faces, &c, up) {
                let (area, center) = region_area_center(faces, &c);
                for &i in &c {
                    flagged[i] = false;
                }
                if area >= min_region_mm2 && span.is_finite() {
                    out.bridges.push((area, span, center));
                }
            }
        }
    }
    for c in regions(mesh, &flagged) {
        let (area, center) = region_area_center(faces, &c);
        if area < min_region_mm2 {
            out.small += 1;
        } else {
            out.regions.push((area, center));
            out.kept_faces.extend(c.iter().copied());
            out.arcs +=
                horizontal_arc(&c.iter().map(|&i| faces[i].normal).collect::<Vec<_>>()) as usize;
        }
    }
    out.kept_faces.sort_unstable();
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn analyze_counts_every_mesh_face_compared_with_the_overhang_limit() {
        let mesh = Mesh {
            vertices: Vec::new(),
            faces: vec![[0, 0, 0]; 4],
        };
        let faces = [
            Face {
                vertices: [[0.0; 3]; 3],
                center: [0.0, 0.0, 0.0],
                normal: [0.0, 0.0, -1.0],
                area: 1.0,
            },
            Face {
                vertices: [[0.0; 3]; 3],
                center: [0.0, 0.0, 1.0],
                normal: [0.0, 0.0, -1.0],
                area: 1.0,
            },
            Face {
                vertices: [[0.0; 3]; 3],
                center: [0.0, 0.0, 2.0],
                normal: [0.0, 0.0, -1.0],
                area: 1.0,
            },
            Face {
                vertices: [[0.0; 3]; 3],
                center: [0.0, 0.0, 3.0],
                normal: [0.0, 0.0, 1.0],
                area: 1.0,
            },
        ];
        let overhang = analyze(&mesh, &faces, [0.0, 0.0, 1.0], 45.0, 0.05, 0.0);
        assert_eq!(overhang.compared_faces, 4);
        let disabled = analyze(&mesh, &faces, [0.0, 0.0, 1.0], 89.0, 0.05, 0.0);
        assert_eq!(disabled.compared_faces, 0);
    }
}

fn vector_angle_from_cosine(cosine: f64) -> f64 {
    cosine.clamp(-1.0, 1.0).acos().to_degrees()
}

#[cfg(test)]
mod formula_registry_tests {
    use super::vector_angle_from_cosine;
    #[test]
    fn formula_geo_006_reference_overhang_angle() {
        assert_eq!(vector_angle_from_cosine(0.0), 90.);
    }
    #[test]
    fn formula_geo_006_negative_overhang_crosses_threshold() {
        // cos 0.8 -> 36.87 deg, well clear of the 60 deg boundary (acos(0.5) rounds differently per libm).
        let angle = vector_angle_from_cosine(0.8);
        assert!((angle - 36.869_897_645_844_02).abs() < 1e-9 && angle < 90. - 30.);
    }
}
