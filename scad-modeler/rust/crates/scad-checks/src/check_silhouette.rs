//! Compare axis-projected STL masks with reference silhouette images.

use image::GenericImageView;
use regex::Regex;
use scad_core::{Checked, Outcome, Verdict};
use scad_mesh::Mesh;
use std::path::{Component, Path, PathBuf};
use std::sync::LazyLock;
use std::{
    collections::BTreeMap,
    f64::consts::{PI, TAU},
    fs,
};

pub const EXIT_MAP: scad_core::ExitMap = scad_core::ExitMap {
    pass: 0,
    fail: 3,
    degraded: None,
    usage: 4,
    extra: &[("none", 0)],
};
const GRID: usize = 128;
pub(crate) static DECLARATION: LazyLock<Regex> = LazyLock::new(|| {
    crate::static_regex(
        r"(?m)^[ \t]*//[ \t]*SILHOUETTE[ \t]*:[ \t]*(front|side|top)[ \t]+(\S+)[ \t]*>=[ \t]*([0-9.]+)",
    )
});

#[derive(Clone, Debug)]
struct Declaration {
    view: String,
    reference: String,
    threshold_text: String,
    threshold: f64,
}

#[derive(Clone, Copy, Debug)]
struct Triangle {
    a: [f64; 2],
    b: [f64; 2],
    c: [f64; 2],
    bounds: [f64; 4],
}

fn usage(msg: String) -> Outcome {
    Outcome::new(Verdict::Usage(msg.clone()), Vec::new()).with_stderr(vec![format!("ERROR: {msg}")])
}

fn absolute(path: &Path) -> PathBuf {
    let path = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir()
            .unwrap_or_else(|_| PathBuf::from("."))
            .join(path)
    };
    let mut out = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            other => out.push(other.as_os_str()),
        }
    }
    out
}

fn declarations(scad: &Path) -> Result<Vec<Declaration>, String> {
    let bytes = fs::read(scad).map_err(|e| e.to_string())?;
    let text = String::from_utf8_lossy(&bytes)
        .replace("\r\n", "\n")
        .replace('\r', "\n");
    DECLARATION
        .captures_iter(&text)
        .map(|c| {
            let view = c.get(1).map_or("", |m| m.as_str()).to_owned();
            let reference = c.get(2).map_or("", |m| m.as_str()).to_owned();
            let threshold_text = c.get(3).map_or("", |m| m.as_str()).to_owned();
            let threshold = threshold_text
                .parse::<f64>()
                .map_err(|_| "invalid numeric silhouette threshold".to_owned())?;
            Ok(Declaration {
                view,
                reference,
                threshold_text,
                threshold,
            })
        })
        .collect()
}

#[allow(clippy::cast_possible_truncation)]
fn grid_from_mask(mask: &[bool], width: usize, height: usize) -> Option<[bool; GRID * GRID]> {
    let mut min_x = width;
    let mut min_y = height;
    let mut max_x = 0usize;
    let mut max_y = 0usize;
    let mut any = false;
    for y in 0..height {
        for x in 0..width {
            if mask[y * width + x] {
                any = true;
                min_x = min_x.min(x);
                min_y = min_y.min(y);
                max_x = max_x.max(x);
                max_y = max_y.max(y);
            }
        }
    }
    if !any {
        return None;
    }
    let crop_w = max_x - min_x + 1;
    let crop_h = max_y - min_y + 1;
    let mut output = [false; GRID * GRID];
    for row in 0..GRID {
        let y = min_y + ((row as f64 + 0.5) * crop_h as f64 / GRID as f64) as usize;
        for col in 0..GRID {
            let x = min_x + ((col as f64 + 0.5) * crop_w as f64 / GRID as f64) as usize;
            output[row * GRID + col] = mask[y * width + x];
        }
    }
    Some(output)
}

fn reference_grid(path: &Path) -> Result<Option<[bool; GRID * GRID]>, String> {
    let image = image::ImageReader::open(path)
        .map_err(|e| e.to_string())?
        .with_guessed_format()
        .map_err(|e| e.to_string())?
        .decode()
        .map_err(|e| e.to_string())?;
    let (width, height) = image.dimensions();
    let (width, height) = (width as usize, height as usize);
    if width == 0 || height == 0 {
        return Ok(None);
    }
    let has_alpha = image.color().has_alpha();
    let rgba = image.to_rgba8();
    let mut alpha_min = u8::MAX;
    let mut alpha_max = u8::MIN;
    if has_alpha {
        for px in rgba.pixels() {
            alpha_min = alpha_min.min(px[3]);
            alpha_max = alpha_max.max(px[3]);
        }
    }
    let use_alpha = has_alpha && alpha_min < 128 && alpha_max >= 128;
    let mut mask = vec![false; width * height];
    for (i, px) in rgba.pixels().enumerate() {
        if use_alpha {
            mask[i] = px[3] >= 128;
        } else {
            // Pillow's convert('L') uses the ITU-R 601 luma coefficients.
            let gray = (299u32 * u32::from(px[0])
                + 587u32 * u32::from(px[1])
                + 114u32 * u32::from(px[2])
                + 500)
                / 1000;
            mask[i] = gray < 128;
        }
    }
    Ok(grid_from_mask(&mask, width, height))
}

fn project(mesh: &Mesh, view: &str) -> Option<Vec<Triangle>> {
    let (u, v) = match view {
        "front" => (0, 2),
        "side" => (1, 2),
        "top" => (0, 1),
        _ => return None,
    };
    let mut triangles = Vec::new();
    for face in &mesh.faces {
        let verts = face.map(|index| mesh.vertices[index as usize]);
        let [a, b, c] = verts.map(|p| [p[u], p[v]]);
        let area2 = (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0]);
        if area2.abs() <= 2e-12 {
            continue;
        }
        triangles.push(Triangle {
            a,
            b,
            c,
            bounds: [
                a[0].min(b[0]).min(c[0]),
                a[1].min(b[1]).min(c[1]),
                a[0].max(b[0]).max(c[0]),
                a[1].max(b[1]).max(c[1]),
            ],
        });
    }
    (!triangles.is_empty()).then_some(triangles)
}

fn cross(a: [f64; 2], b: [f64; 2], p: [f64; 2]) -> f64 {
    (b[0] - a[0]) * (p[1] - a[1]) - (b[1] - a[1]) * (p[0] - a[0])
}

type Direction = [f64; 2];

fn touching_edges(triangle: Triangle, point: Direction) -> Option<Vec<Direction>> {
    let edges = [
        (triangle.a, triangle.b),
        (triangle.b, triangle.c),
        (triangle.c, triangle.a),
    ];
    let winding = cross(triangle.a, triangle.b, triangle.c).signum();
    let mut touching = Vec::new();
    for (start, end) in edges {
        let signed = winding * cross(start, end, point);
        let extent = (end[0] - start[0]).abs() * (point[1] - start[1]).abs()
            + (end[1] - start[1]).abs() * (point[0] - start[0]).abs();
        let epsilon = 4.0 * f64::EPSILON * extent;
        if signed < -epsilon {
            return None;
        }
        if signed.abs() <= epsilon {
            touching.push([winding * (end[0] - start[0]), winding * (end[1] - start[1])]);
        }
    }
    Some(touching)
}

// Outline boundaries are excluded, but shared triangle edges inside the
// silhouette must be filled. Each touching triangle covers a sector around
// the point, and the union is interior iff the sectors cover the full circle.
fn interior_seam(sectors: &[Vec<Direction>]) -> bool {
    if sectors.len() < 2 {
        return false;
    }
    let mut angles = Vec::new();
    for &[x, y] in sectors.iter().flatten() {
        let angle = y.atan2(x).rem_euclid(TAU);
        angles.extend([angle, (angle + PI).rem_euclid(TAU)]);
    }
    angles.sort_by(f64::total_cmp);
    angles.dedup_by(|a, b| (*a - *b).abs() < 1e-12);
    angles.push(angles[0] + TAU);
    angles.windows(2).all(|pair| {
        let (y, x) = ((pair[0] + pair[1]) / 2.0).sin_cos();
        sectors
            .iter()
            .any(|edges| edges.iter().all(|[dx, dy]| dx * y - dy * x >= 0.0))
    })
}

fn mesh_grid(mesh: &Mesh, view: &str) -> Option<[bool; GRID * GRID]> {
    let triangles = project(mesh, view)?;
    let min_x = triangles
        .iter()
        .map(|t| t.bounds[0])
        .fold(f64::INFINITY, f64::min);
    let min_y = triangles
        .iter()
        .map(|t| t.bounds[1])
        .fold(f64::INFINITY, f64::min);
    let max_x = triangles
        .iter()
        .map(|t| t.bounds[2])
        .fold(f64::NEG_INFINITY, f64::max);
    let max_y = triangles
        .iter()
        .map(|t| t.bounds[3])
        .fold(f64::NEG_INFINITY, f64::max);
    if !(min_x < max_x && min_y < max_y) {
        return None;
    }
    let xs: [f64; GRID] =
        std::array::from_fn(|i| min_x + (i as f64 + 0.5) * (max_x - min_x) / GRID as f64);
    let ys: [f64; GRID] =
        std::array::from_fn(|i| max_y - (i as f64 + 0.5) * (max_y - min_y) / GRID as f64);
    let mut mask = [false; GRID * GRID];
    let mut seams = BTreeMap::<usize, Vec<Vec<Direction>>>::new();
    for tri in triangles {
        let col_lo = xs.partition_point(|x| *x < tri.bounds[0]).saturating_sub(1);
        let col_hi = xs.partition_point(|x| *x <= tri.bounds[2]).min(GRID);
        let row_lo = ys.partition_point(|y| *y > tri.bounds[3]).saturating_sub(1);
        let row_hi = ys.partition_point(|y| *y >= tri.bounds[1]).min(GRID);
        for (row, &y) in ys.iter().enumerate().take(row_hi).skip(row_lo) {
            for (col, &x) in xs.iter().enumerate().take(col_hi).skip(col_lo) {
                let i = row * GRID + col;
                if !mask[i]
                    && let Some(edges) = touching_edges(tri, [x, y])
                {
                    if edges.is_empty() {
                        mask[i] = true;
                    } else {
                        seams.entry(i).or_default().push(edges);
                    }
                }
            }
        }
    }
    for (index, sectors) in seams {
        mask[index] |= interior_seam(&sectors);
    }
    Some(mask)
}

fn iou(a: &[bool; GRID * GRID], b: &[bool; GRID * GRID]) -> f64 {
    let mut both = 0usize;
    let mut either = 0usize;
    for i in 0..GRID * GRID {
        both += usize::from(a[i] && b[i]);
        either += usize::from(a[i] || b[i]);
    }
    both as f64 / either.max(1) as f64
}

/// The reference image a declaration names, resolved beside the SCAD file.
fn reference_path(scad: &Path, reference: &str) -> PathBuf {
    absolute(&scad.parent().unwrap_or(Path::new(".")).join(reference))
}

/// Every reference image `run` reads for `scad` (an input of the verdict cache key).
pub(crate) fn reference_paths(scad: &Path) -> Vec<PathBuf> {
    declarations(scad)
        .unwrap_or_default()
        .iter()
        .map(|decl| reference_path(scad, &decl.reference))
        .collect()
}

pub fn run(scad: &Path, stl: &Path) -> Outcome {
    for path in [scad, stl] {
        if !path.is_file() {
            let message = format!("ERROR: file not found: {}", path.display());
            return Outcome::new(Verdict::Usage(message.clone()), Vec::new())
                .with_stderr(vec![message]);
        }
    }
    let declarations = match declarations(scad) {
        Ok(d) => d,
        Err(e) => return usage(format!("cannot read SCAD file {}: {e}", scad.display())),
    };
    if declarations.is_empty() {
        return Outcome::new(
            Verdict::NotApplicable("none".into()),
            vec![format!(
                "SKIP: silhouette, {} declares no // SILHOUETTE:",
                scad.display()
            )],
        );
    }
    let mesh = match scad_mesh::load(stl) {
        Ok(mesh) => mesh,
        Err(e) => return usage(format!("cannot load mesh {}: {e}", stl.display())),
    };
    let mut failures = Vec::new();
    let mut successes = Vec::new();
    let mut judged = 0usize;
    for decl in declarations {
        let reference_path = reference_path(scad, &decl.reference);
        if !reference_path.is_file() {
            return usage(format!("reference not found: {}", reference_path.display()));
        }
        let reference = match reference_grid(&reference_path) {
            Ok(Some(mask)) => mask,
            Ok(None) => {
                failures.push(format!(
                    "{} {}: reference has no dark/opaque shape -- Hint: use a reference image with a dark shape on a light background (or a transparent PNG)",
                    decl.view, decl.reference
                ));
                continue;
            }
            Err(e) => {
                return usage(format!(
                    "cannot read reference {}: {e}",
                    reference_path.display()
                ));
            }
        };
        let Some(projected) = mesh_grid(&mesh, &decl.view) else {
            return usage(format!(
                "cannot project STL {} in {} view",
                stl.display(),
                decl.view
            ));
        };
        let score = iou(&reference, &projected);
        judged += 1;
        let result = format!(
            "{} vs {}: IoU {score:.3} (need >= {})",
            decl.view, decl.reference, decl.threshold_text
        );
        if score >= decl.threshold {
            successes.push(result);
        } else {
            failures.push(format!("{result} -- Hint: change the part's outline in that view to match the reference, or correct the view/threshold in the SILHOUETTE declaration"));
        }
    }
    if failures.is_empty() {
        Outcome::new(
            Checked::new(judged).map_or(Verdict::Done, Verdict::Passed),
            vec![format!(
                "PASS: silhouette, {}: {}",
                scad.display(),
                successes.join("; ")
            )],
        )
    } else {
        Outcome::new(
            Verdict::Fail,
            failures
                .into_iter()
                .map(|f| format!("FAIL: silhouette, {}: {f}", scad.display()))
                .collect(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shared_edges_fill_only_when_they_are_interior() {
        assert!(interior_seam(&[vec![[1.0, 0.0]], vec![[-1.0, 0.0]]]));
        assert!(!interior_seam(&[vec![[1.0, 0.0]], vec![[1.0, 0.0]]]));
    }

    #[test]
    fn missing_source_is_usage_error() {
        let outcome = run(Path::new("unavailable/model.scad"), Path::new("model.stl"));
        assert_eq!(EXIT_MAP.code_for(&outcome.verdict), 4);
    }

    #[test]
    fn real_check_counts_each_silhouette_comparison() {
        let dir = std::env::temp_dir().join(format!("silhouette-count-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (scad, mesh) = (dir.join("box.scad"), dir.join("box.stl"));
        let at = |i: usize| [i & 1, (i >> 1) & 1, i >> 2].map(|bit| bit as f64 * 10.0);
        let mut stl = String::from("solid box\n");
        for quad in [
            [0, 2, 3, 1],
            [4, 5, 7, 6],
            [0, 1, 5, 4],
            [2, 6, 7, 3],
            [0, 4, 6, 2],
            [1, 3, 7, 5],
        ] {
            for corners in [[quad[0], quad[1], quad[2]], [quad[0], quad[2], quad[3]]] {
                stl.push_str("facet normal 0 0 0\nouter loop\n");
                for [x, y, z] in corners.map(at) {
                    stl.push_str(&format!("vertex {x} {y} {z}\n"));
                }
                stl.push_str("endloop\nendfacet\n");
            }
        }
        stl.push_str("endsolid box\n");
        std::fs::write(&mesh, stl).unwrap();
        let pgm = "P2\n2 2\n255\n0 0\n0 0\n";
        std::fs::write(dir.join("front.pgm"), pgm).unwrap();
        std::fs::write(dir.join("top.pgm"), pgm).unwrap();
        std::fs::write(
            &scad,
            "// SILHOUETTE: front front.pgm >= 0.9\n// SILHOUETTE: top top.pgm >= 0.9\n",
        )
        .unwrap();
        let out = run(&scad, &mesh);
        assert_eq!(
            out.verdict,
            scad_core::Verdict::Passed(scad_core::Checked::new(2).unwrap())
        );
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn crop_resample_is_center_sampled_and_empty_masks_are_none() {
        let mask = [true, true, true, true];
        let grid = grid_from_mask(&mask, 2, 2);
        assert!(grid.is_some_and(|g| g.iter().all(|v| *v)));
        assert!(grid_from_mask(&[false, false, false, false], 2, 2).is_none());
    }

    #[test]
    fn reads_ascii_pgm_reference_images() {
        let path = std::env::temp_dir().join(format!("scad-check-{}.pgm", std::process::id()));
        std::fs::write(&path, b"P2\n2 2\n255\n0 255\n255 0\n").unwrap();
        let grid = reference_grid(&path).unwrap().unwrap();
        let _ = std::fs::remove_file(path);
        assert!(grid.iter().any(|pixel| *pixel));
    }

    #[test]
    fn projected_triangle_union_uses_view_axes_and_strict_interior() {
        let tri = Triangle {
            a: [0.0, 0.0],
            b: [1.0, 0.0],
            c: [0.0, 1.0],
            bounds: [0.0, 0.0, 1.0, 1.0],
        };
        assert_eq!(touching_edges(tri, [0.2, 0.2]), Some(Vec::new()));
        assert!(touching_edges(tri, [0.0, 0.0]).is_some_and(|edges| !edges.is_empty()));
        assert_eq!(touching_edges(tri, [2.0, 2.0]), None);
    }
}
