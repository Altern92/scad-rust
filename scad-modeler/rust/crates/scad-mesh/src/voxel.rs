//! Whole-part voxel sampling for enclosed empty space and narrow gaps.

use crate::{Containment, Mesh, Point, PointClassification};
use std::collections::VecDeque;

const MAX_VOXELS: usize = 8_000_000;

#[allow(clippy::cast_possible_truncation)]
fn grid_count(ext: Point, pitch: f64) -> Option<usize> {
    let dims: Option<Vec<usize>> = ext
        .iter()
        .map(|e| {
            let n = (e / pitch).ceil() + 2.0;
            (n.is_finite() && n <= usize::MAX as f64).then_some(n as usize)
        })
        .collect();
    let dims = dims?;
    Some(dims[0].saturating_mul(dims[1]).saturating_mul(dims[2]))
}

fn fitting_pitch(ext: Point, initial: f64) -> f64 {
    let mut high = initial.max(f64::MIN_POSITIVE);
    while grid_count(ext, high).is_none_or(|count| count > MAX_VOXELS) {
        high *= 2.0;
    }
    let mut low = 0.0_f64;
    for _ in 0..48 {
        let mid = low.midpoint(high);
        if grid_count(ext, mid).is_some_and(|count| count <= MAX_VOXELS) {
            high = mid
        } else {
            low = mid
        }
    }
    high
}

#[derive(Clone, Debug, PartialEq)]
pub struct VoxelComponent {
    pub volume: f64,
    pub bounds: [[f64; 3]; 2],
    pub width: Option<[f64; 2]>,
    pub voxels: usize,
    /// Sampling pitch used as the location/linear measurement uncertainty.
    pub pitch_uncertainty: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct VoxelAudit {
    pub pitch: f64,
    pub cavities: Vec<VoxelComponent>,
    pub gaps: Vec<VoxelComponent>,
}

fn edt_1d(input: &[f64]) -> Vec<f64> {
    let n = input.len();
    let candidates: Vec<usize> = (0..n).filter(|&i| input[i].is_finite()).collect();
    let Some(&first) = candidates.first() else {
        return vec![f64::INFINITY; n];
    };
    let mut sites = vec![0usize; candidates.len()];
    let mut borders = vec![0.0; candidates.len() + 1];
    let mut k = 0usize;
    sites[0] = first;
    borders[0] = f64::NEG_INFINITY;
    borders[1] = f64::INFINITY;
    for &q in candidates.iter().skip(1) {
        let mut s;
        loop {
            let p = sites[k];
            s = ((input[q] + (q * q) as f64) - (input[p] + (p * p) as f64))
                / (2.0 * (q as f64 - p as f64));
            if s > borders[k] || k == 0 {
                break;
            }
            k -= 1;
        }
        if s <= borders[k] && k == 0 {
            sites[0] = q;
            borders[1] = f64::INFINITY;
        } else {
            k += 1;
            sites[k] = q;
            borders[k] = s;
            borders[k + 1] = f64::INFINITY;
        }
    }
    let last = k;
    let mut result = vec![f64::INFINITY; n];
    k = 0;
    for (q, value) in result.iter_mut().enumerate() {
        while k < last && borders[k + 1] < q as f64 {
            k += 1;
        }
        let delta = q as f64 - sites[k] as f64;
        *value = delta * delta + input[sites[k]];
    }
    result
}

fn edt_3d(grid: &mut [f64], dims: [usize; 3]) {
    let [nx, ny, nz] = dims;
    let mut line = Vec::new();
    for z in 0..nz {
        for y in 0..ny {
            line.clear();
            for x in 0..nx {
                line.push(grid[(z * ny + y) * nx + x]);
            }
            let out = edt_1d(&line);
            for (x, v) in out.into_iter().enumerate() {
                grid[(z * ny + y) * nx + x] = v;
            }
        }
    }
    for z in 0..nz {
        for x in 0..nx {
            line.clear();
            for y in 0..ny {
                line.push(grid[(z * ny + y) * nx + x]);
            }
            let out = edt_1d(&line);
            for (y, v) in out.into_iter().enumerate() {
                grid[(z * ny + y) * nx + x] = v;
            }
        }
    }
    for y in 0..ny {
        for x in 0..nx {
            line.clear();
            for z in 0..nz {
                line.push(grid[(z * ny + y) * nx + x]);
            }
            let out = edt_1d(&line);
            for (z, v) in out.into_iter().enumerate() {
                grid[(z * ny + y) * nx + x] = v;
            }
        }
    }
}

const NEIGHBORS: [[isize; 3]; 6] = [
    [-1, 0, 0],
    [1, 0, 0],
    [0, -1, 0],
    [0, 1, 0],
    [0, 0, -1],
    [0, 0, 1],
];

fn neighbors(i: usize, dims: [usize; 3]) -> impl Iterator<Item = usize> {
    let [nx, ny, _] = dims;
    let x = i % nx;
    let y = (i / nx) % ny;
    let z = i / (nx * ny);
    NEIGHBORS.into_iter().filter_map(move |[dx, dy, dz]| {
        let (xx, yy, zz) = (x as isize + dx, y as isize + dy, z as isize + dz);
        (xx >= 0
            && yy >= 0
            && zz >= 0
            && xx < dims[0] as isize
            && yy < dims[1] as isize
            && zz < dims[2] as isize)
            .then(|| (zz as usize * ny + yy as usize) * nx + xx as usize)
    })
}

fn component(
    indices: &[usize],
    dims: [usize; 3],
    low: Point,
    pitch: f64,
    width: Option<[f64; 2]>,
) -> VoxelComponent {
    let [nx, ny, _] = dims;
    let mut bounds = [[f64::INFINITY; 3], [f64::NEG_INFINITY; 3]];
    for &i in indices {
        let xyz = [i % nx, (i / nx) % ny, i / (nx * ny)];
        for a in 0..3 {
            let p = low[a] + (xyz[a] as f64 + 0.5) * pitch;
            bounds[0][a] = bounds[0][a].min(p - pitch / 2.0);
            bounds[1][a] = bounds[1][a].max(p + pitch / 2.0);
        }
    }
    VoxelComponent {
        volume: indices.len() as f64 * pitch.powi(3),
        bounds,
        width,
        voxels: indices.len(),
        pitch_uncertainty: pitch,
    }
}

/// Sample a closed mesh on a cubic grid and find enclosed voids and narrow gaps.
pub fn voxel_audit(mesh: &Mesh, pitch: f64) -> Result<VoxelAudit, String> {
    voxel_audit_with_min_gap(mesh, pitch, 0.4)
}

/// As [`voxel_audit`] with an explicit narrow-gap threshold.
#[allow(clippy::cast_possible_truncation)]
pub fn voxel_audit_with_min_gap(
    mesh: &Mesh,
    pitch: f64,
    min_gap: f64,
) -> Result<VoxelAudit, String> {
    if !min_gap.is_finite() || min_gap <= 0.0 {
        return Err("min-gap must be a finite positive number".into());
    }
    if !pitch.is_finite() || pitch <= 0.0 {
        return Err("pitch must be a finite positive number".into());
    }
    if !mesh.topology().is_watertight {
        return Err("mesh is not closed".into());
    }
    let [[xmin, ymin, zmin], [xmax, ymax, zmax]] = mesh
        .metrics()
        .bounds
        .ok_or_else(|| "mesh has no bounds".to_owned())?;
    let ext = [xmax - xmin, ymax - ymin, zmax - zmin];
    let mut dims = [0usize; 3];
    for a in 0..3 {
        let n = (ext[a] / pitch).ceil() + 2.0;
        if !n.is_finite() || n > MAX_VOXELS as f64 {
            return Err(format!(
                "grid exceeds 8 million voxels at pitch {pitch}; use pitch at least {:.6} mm",
                fitting_pitch(ext, pitch)
            ));
        }
        dims[a] = n as usize;
    }
    let count = dims[0].saturating_mul(dims[1]).saturating_mul(dims[2]);
    if count > MAX_VOXELS {
        let fitting = fitting_pitch(ext, pitch);
        return Err(format!(
            "grid has {count} voxels; use pitch at least {fitting:.6} mm"
        ));
    }
    let low = [xmin - pitch, ymin - pitch, zmin - pitch];
    let containment = Containment::new(mesh).ok_or_else(|| "mesh is not closed".to_owned())?;
    let mut solid = vec![false; count];
    let mut distances = vec![f64::INFINITY; count];
    let [nx, ny, nz] = dims;
    for z in 0..nz {
        for y in 0..ny {
            for x in 0..nx {
                let i = (z * ny + y) * nx + x;
                let p = [
                    low[0] + (x as f64 + 0.5) * pitch,
                    low[1] + (y as f64 + 0.5) * pitch,
                    low[2] + (z as f64 + 0.5) * pitch,
                ];
                solid[i] = containment.classify(p) != PointClassification::Outside;
                if solid[i] {
                    distances[i] = 0.0;
                }
            }
        }
    }
    edt_3d(&mut distances, dims);
    let mut reachable = vec![false; count];
    let mut queue = VecDeque::new();
    for z in 0..nz {
        for y in 0..ny {
            for x in 0..nx {
                if x == 0 || y == 0 || z == 0 || x + 1 == nx || y + 1 == ny || z + 1 == nz {
                    let i = (z * ny + y) * nx + x;
                    if !solid[i] && !reachable[i] {
                        reachable[i] = true;
                        queue.push_back(i);
                    }
                }
            }
        }
    }
    while let Some(i) = queue.pop_front() {
        for n in neighbors(i, dims) {
            if !solid[n] && !reachable[n] {
                reachable[n] = true;
                queue.push_back(n);
            }
        }
    }
    let mut visited = vec![false; count];
    let mut cavities = Vec::new();
    for i in 0..count {
        if !solid[i] && !reachable[i] && !visited[i] {
            let mut part = Vec::new();
            visited[i] = true;
            queue.push_back(i);
            while let Some(j) = queue.pop_front() {
                part.push(j);
                for n in neighbors(j, dims) {
                    if !solid[n] && !reachable[n] && !visited[n] {
                        visited[n] = true;
                        queue.push_back(n);
                    }
                }
            }
            cavities.push(component(&part, dims, low, pitch, None));
        }
    }
    let mut narrow = vec![false; count];
    let mut widths = vec![0.0; count];
    for i in 0..count {
        if !solid[i] && reachable[i] {
            let width = (2.0 * distances[i].sqrt() - 1.0) * pitch;
            let x = i % nx;
            let y = (i / nx) % ny;
            let z = i / (nx * ny);
            let opposite = (x > 0 && x + 1 < nx && solid[i - 1] && solid[i + 1])
                || (y > 0 && y + 1 < ny && solid[i - nx] && solid[i + nx])
                || (z > 0 && z + 1 < nz && solid[i - nx * ny] && solid[i + nx * ny]);
            if width < min_gap && opposite {
                narrow[i] = true;
                widths[i] = width;
            }
        }
    }
    let mut gap_seen = vec![false; count];
    let mut gaps = Vec::new();
    for i in 0..count {
        if narrow[i] && !gap_seen[i] {
            let mut part = Vec::new();
            gap_seen[i] = true;
            queue.push_back(i);
            while let Some(j) = queue.pop_front() {
                part.push(j);
                for n in neighbors(j, dims) {
                    if narrow[n] && !gap_seen[n] {
                        gap_seen[n] = true;
                        queue.push_back(n);
                    }
                }
            }
            let mean = part.iter().map(|&j| widths[j]).sum::<f64>() / part.len() as f64;
            gaps.push(component(
                &part,
                dims,
                low,
                pitch,
                Some([mean - pitch, mean + pitch]),
            ));
        }
    }
    Ok(VoxelAudit {
        pitch,
        cavities,
        gaps,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn voxel_surface(dims: [usize; 3], step: f64, filled: impl Fn([usize; 3]) -> bool) -> Mesh {
        let inside = |v: [isize; 3]| {
            v.iter()
                .enumerate()
                .all(|(a, &x)| x >= 0 && (x as usize) < dims[a])
                && filled(v.map(|x| x.max(0) as usize))
        };
        let mut mesh = Mesh::default();
        let mut lookup = std::collections::HashMap::new();
        let mut vertex = |p: [isize; 3], mesh: &mut Mesh| {
            *lookup.entry(p).or_insert_with(|| {
                mesh.vertices.push(p.map(|x| x as f64 * step));
                u32::try_from(mesh.vertices.len() - 1).unwrap_or(0)
            })
        };
        for x in 0..dims[0] {
            for y in 0..dims[1] {
                for z in 0..dims[2] {
                    let v = [x, y, z];
                    if !filled(v) {
                        continue;
                    }
                    for axis in 0..3 {
                        for side in [0, 1] {
                            let mut n = v.map(|x| x as isize);
                            n[axis] += if side == 1 { 1 } else { -1 };
                            if inside(n) {
                                continue;
                            }
                            let (u, w) = ((axis + 1) % 3, (axis + 2) % 3);
                            let corner = |du: isize, dw: isize| {
                                let mut p = v.map(|x| x as isize);
                                p[axis] += side;
                                p[u] += du;
                                p[w] += dw;
                                p
                            };
                            let q = [corner(0, 0), corner(1, 0), corner(1, 1), corner(0, 1)]
                                .map(|p| vertex(p, &mut mesh));
                            let (a, b) = if side == 1 { (1, 3) } else { (3, 1) };
                            mesh.faces.push([q[0], q[a], q[2]]);
                            mesh.faces.push([q[0], q[2], q[b]]);
                        }
                    }
                }
            }
        }
        mesh
    }

    #[test]
    fn cube_cavity_is_found_with_volume_and_single_component() {
        let mesh = voxel_surface([20; 3], 0.5, |[x, y, z]| {
            !(6..14).contains(&x) || !(6..14).contains(&y) || !(6..14).contains(&z)
        });
        let result = voxel_audit(&mesh, 0.5).unwrap();
        assert_eq!(result.cavities.len(), 1);
        assert!((result.cavities[0].volume - 64.0).abs() <= 3.0 * 0.5 * 20.0 * 20.0);
        // check_connectivity counts the negative-volume disconnected shell the same way.
        let connectivity_cavities = mesh
            .split()
            .iter()
            .filter(|part| part.metrics().volume < 0.0)
            .count();
        assert_eq!(result.cavities.len(), connectivity_cavities);
    }

    #[test]
    fn solid_cube_has_no_cavities_or_gaps() {
        let mesh = voxel_surface([10; 3], 1.0, |_| true);
        let result = voxel_audit(&mesh, 0.25).unwrap();
        assert!(result.cavities.is_empty());
        assert!(result.gaps.is_empty());
    }

    fn bridged_blocks(gap_cells: usize) -> Mesh {
        let gap_start = 50usize;
        let right = gap_start + gap_cells;
        voxel_surface([right + 50, 5, 5], 0.2, |[x, y, _]| {
            (x < gap_start || x >= right) || (y >= 4)
        })
    }

    #[test]
    fn narrow_bridge_gap_is_reported_and_two_mm_gap_is_not() {
        let narrow = voxel_audit_with_min_gap(&bridged_blocks(1), 0.2, 0.4).unwrap();
        assert_eq!(narrow.gaps.len(), 1, "{narrow:?}");
        assert!(
            narrow.gaps[0].width.unwrap()[0] <= 0.2 && narrow.gaps[0].width.unwrap()[1] >= 0.2,
            "{:?}",
            narrow.gaps[0].width
        );
        let wide = voxel_audit_with_min_gap(&bridged_blocks(10), 0.2, 0.4).unwrap();
        assert!(wide.gaps.is_empty(), "{wide:?}");
    }

    #[test]
    fn spherical_cavity_volume_is_within_ten_percent() {
        let mesh = voxel_surface([20; 3], 0.5, |[x, y, z]| {
            let p = [
                x as f64 * 0.5 + 0.25,
                y as f64 * 0.5 + 0.25,
                z as f64 * 0.5 + 0.25,
            ];
            let r2 = p.iter().map(|v| (v - 5.0).powi(2)).sum::<f64>();
            r2 >= 9.0
        });
        let result = voxel_audit(&mesh, 0.5).unwrap();
        assert_eq!(result.cavities.len(), 1);
        let expected = 4.0 / 3.0 * std::f64::consts::PI * 27.0;
        assert!(
            (result.cavities[0].volume - expected).abs() / expected < 0.1,
            "{} vs {expected}",
            result.cavities[0].volume
        );
    }

    #[test]
    fn open_mesh_and_oversized_grid_are_refused() {
        let open = Mesh {
            vertices: vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
            faces: vec![[0, 1, 2]],
        };
        assert!(voxel_audit(&open, 0.1).unwrap_err().contains("not closed"));
        let cube = voxel_surface([100; 3], 1.0, |_| true);
        let error = voxel_audit(&cube, 0.001).unwrap_err();
        assert!(
            error.contains("pitch") && error.contains("use pitch at least"),
            "{error}"
        );
    }
}
