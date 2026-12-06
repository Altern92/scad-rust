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

fn projected_triangle_contains(triangle: [Point; 3], y: f64, z: f64) -> Result<bool, ()> {
    use robust::Coord;
    let [a, b, c] = triangle;
    let point = Coord { x: y, y: z };
    let project = |p: Point| Coord { x: p[1], y: p[2] };
    let (a2, b2, c2) = (project(a), project(b), project(c));
    let signs = [
        robust::orient2d(a2, b2, point),
        robust::orient2d(b2, c2, point),
        robust::orient2d(c2, a2, point),
    ];
    if signs.contains(&0.0) {
        return Err(());
    }
    Ok(signs.iter().all(|s| *s > 0.0) || signs.iter().all(|s| *s < 0.0))
}

/// Classify the volume by casting one x-directed scanline through each y-z grid column.
#[allow(clippy::cast_possible_truncation, clippy::chunks_exact_to_as_chunks)]
fn scanline_grid(
    mesh: &Mesh,
    containment: &Containment,
    dims: [usize; 3],
    low: Point,
    pitch: f64,
) -> Vec<bool> {
    let [nx, ny, nz] = dims;
    let mut columns = vec![Vec::<usize>::new(); ny * nz];
    for (face_index, face) in mesh.faces.iter().enumerate() {
        let triangle = face.map(|index| mesh.vertices[index as usize]);
        let min_y = triangle.iter().map(|p| p[1]).fold(f64::INFINITY, f64::min);
        let max_y = triangle
            .iter()
            .map(|p| p[1])
            .fold(f64::NEG_INFINITY, f64::max);
        let min_z = triangle.iter().map(|p| p[2]).fold(f64::INFINITY, f64::min);
        let max_z = triangle
            .iter()
            .map(|p| p[2])
            .fold(f64::NEG_INFINITY, f64::max);
        let index_range = |min: f64, max: f64, axis: usize, len: usize| {
            let first = ((min - low[axis]) / pitch - 0.5).ceil().max(0.0) as usize;
            let last = ((max - low[axis]) / pitch - 0.5)
                .floor()
                .min((len - 1) as f64) as usize;
            (first <= last).then_some(first..=last)
        };
        if let (Some(ys), Some(zs)) = (
            index_range(min_y, max_y, 1, ny),
            index_range(min_z, max_z, 2, nz),
        ) {
            for z in zs.clone() {
                for y in ys.clone() {
                    columns[z * ny + y].push(face_index);
                }
            }
        }
    }

    let mut solid = vec![false; nx * ny * nz];
    for z in 0..nz {
        let pz = low[2] + (z as f64 + 0.5) * pitch;
        for y in 0..ny {
            let py = low[1] + (y as f64 + 0.5) * pitch;
            let candidates = &columns[z * ny + y];
            let mut hits = Vec::new();
            let mut fallback = false;
            for &face_index in candidates {
                let triangle = mesh.faces[face_index].map(|index| mesh.vertices[index as usize]);
                let [a, b, c] = triangle;
                let projected_area = robust::orient2d(
                    robust::Coord { x: a[1], y: a[2] },
                    robust::Coord { x: b[1], y: b[2] },
                    robust::Coord { x: c[1], y: c[2] },
                );
                if projected_area == 0.0 {
                    continue;
                }
                match projected_triangle_contains(triangle, py, pz) {
                    Err(()) => {
                        fallback = true;
                        break;
                    }
                    Ok(false) => continue,
                    Ok(true) => {}
                }
                let u = [b[1] - a[1], b[2] - a[2]];
                let v = [c[1] - a[1], c[2] - a[2]];
                let det = u[0] * v[1] - u[1] * v[0];
                if det == 0.0 {
                    continue;
                }
                let normal = [
                    det,
                    (b[2] - a[2]) * (c[0] - a[0]) - (b[0] - a[0]) * (c[2] - a[2]),
                    (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0]),
                ];
                let x = a[0] - (normal[1] * (py - a[1]) + normal[2] * (pz - a[2])) / normal[0];
                if x.is_finite() {
                    hits.push(x);
                }
            }
            hits.sort_by(f64::total_cmp);
            if hits.len() % 2 != 0 {
                fallback = true;
            }
            if fallback {
                for x in 0..nx {
                    let index = (z * ny + y) * nx + x;
                    let point = [low[0] + (x as f64 + 0.5) * pitch, py, pz];
                    solid[index] = containment.classify(point) != PointClassification::Outside;
                }
                continue;
            }
            for pair in hits.chunks_exact(2) {
                for x in 0..nx {
                    let px = low[0] + (x as f64 + 0.5) * pitch;
                    if px >= pair[0] && px <= pair[1] {
                        solid[(z * ny + y) * nx + x] = true;
                    }
                }
            }
        }
    }
    solid
}

#[cfg(test)]
fn classify_grid(containment: &Containment, dims: [usize; 3], low: Point, pitch: f64) -> Vec<bool> {
    let [nx, ny, nz] = dims;
    let mut solid = vec![false; nx * ny * nz];
    for z in 0..nz {
        for y in 0..ny {
            for x in 0..nx {
                let point = [
                    low[0] + (x as f64 + 0.5) * pitch,
                    low[1] + (y as f64 + 0.5) * pitch,
                    low[2] + (z as f64 + 0.5) * pitch,
                ];
                solid[(z * ny + y) * nx + x] =
                    containment.classify(point) != PointClassification::Outside;
            }
        }
    }
    solid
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
    let solid = scanline_grid(mesh, &containment, dims, low, pitch);
    let [nx, ny, nz] = dims;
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
    // Gap width = length of the empty run between two solid voxels along an axis (any run touching
    // the grid edge is open space, not a gap). Sampling at voxel centres makes it exact to ±pitch.
    // shortcut: axis runs read a slanted gap as up to √3 wider, upgrade to EDT-based widths if
    // slanted slots matter.
    let mut run_width = vec![f64::INFINITY; count];
    let strides = [1, nx, nx * ny];
    for axis in 0..3 {
        let len = dims[axis];
        let stride = strides[axis];
        for start in 0..count {
            let coordinate = (start / stride) % len;
            if coordinate != 0 {
                continue;
            }
            let mut k = 0;
            while k < len {
                if solid[start + k * stride] {
                    k += 1;
                    continue;
                }
                let first = k;
                while k < len && !solid[start + k * stride] {
                    k += 1;
                }
                if first > 0 && k < len {
                    let width = (k - first) as f64 * pitch;
                    for j in first..k {
                        let cell = &mut run_width[start + j * stride];
                        *cell = cell.min(width);
                    }
                }
            }
        }
    }
    let mut narrow = vec![false; count];
    let mut widths = vec![0.0; count];
    for i in 0..count {
        if !solid[i] && reachable[i] && run_width[i] < min_gap {
            narrow[i] = true;
            widths[i] = run_width[i];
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
            let gap = component(
                &part,
                dims,
                low,
                pitch,
                Some([(mean - pitch).max(0.0), mean + pitch]),
            );
            let mut extents =
                std::array::from_fn::<_, 3, _>(|axis| gap.bounds[1][axis] - gap.bounds[0][axis]);
            extents.sort_by(f64::total_cmp);
            if extents[1] + pitch * 1e-9 >= 2.0 * min_gap {
                gaps.push(gap);
            }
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
        // Grid-aligned 4 mm cube at 0.5 mm pitch: at most one voxel layer of error around it.
        assert!(
            (result.cavities[0].volume - 64.0).abs() <= 5.0_f64.powi(3) - 64.0,
            "{result:?}"
        );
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
    fn gap_several_voxels_wide_is_reported_with_its_width() {
        // 0.2 mm gap sampled at 0.05 mm: four empty voxels across, not one.
        let fine = voxel_audit_with_min_gap(&bridged_blocks(1), 0.05, 0.4).unwrap();
        assert_eq!(fine.gaps.len(), 1, "{fine:?}");
        let [lo, hi] = fine.gaps[0].width.unwrap();
        assert!(
            (lo - 0.15).abs() < 1e-9 && (hi - 0.25).abs() < 1e-9,
            "{lo} {hi}"
        );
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
    fn scanline_matches_classifier_on_spherical_cavity_mesh() {
        let mesh = voxel_surface([20; 3], 0.5, |[x, y, z]| {
            let p = [x as f64 + 0.25, y as f64 + 0.25, z as f64 + 0.25];
            p.iter().map(|v| (v - 5.0).powi(2)).sum::<f64>() >= 9.0
        });
        let containment = Containment::new(&mesh).unwrap();
        let dims = [22; 3];
        let low = [-0.5; 3];
        assert_eq!(
            scanline_grid(&mesh, &containment, dims, low, 0.5),
            classify_grid(&containment, dims, low, 0.5)
        );
    }

    #[test]
    fn scanline_falls_back_for_columns_through_cube_vertices() {
        let mesh = voxel_surface([4; 3], 1.0, |_| true);
        let containment = Containment::new(&mesh).unwrap();
        let dims = [6; 3];
        let low = [-0.5; 3];
        assert_eq!(
            scanline_grid(&mesh, &containment, dims, low, 1.0),
            classify_grid(&containment, dims, low, 1.0)
        );
    }

    #[test]
    fn v_groove_apex_is_not_reported_as_a_narrow_gap() {
        let mesh = voxel_surface([20, 20, 8], 1.0, |[x, y, _]| {
            let groove_floor = 10 + x.abs_diff(10);
            y < groove_floor
        });
        let result = voxel_audit_with_min_gap(&mesh, 1.0, 1.5).unwrap();
        assert!(result.gaps.is_empty(), "{result:?}");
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
