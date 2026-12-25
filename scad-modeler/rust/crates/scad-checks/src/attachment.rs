use scad_core::model::{ResolveError, resolve_name};
use scad_core::{ExitMap, Outcome, Verdict};
use scad_mesh::query::{QueryMesh, QueryPose};
use scad_mesh::{Containment, Mesh, Point};
use serde_json::Value;
use std::{
    collections::BTreeMap,
    f64::consts::TAU,
    fs,
    path::{Path, PathBuf},
};

pub const EXIT_MAP: ExitMap = ExitMap {
    pass: 0,
    fail: 3,
    degraded: None,
    usage: 4,
    extra: &[],
};

struct Attachment {
    name: String,
    part: String,
    point: Point,
    feature: String,
    min_material: Option<f64>,
    tolerance: f64,
}

fn number(value: &Value) -> Option<f64> {
    scad_core::num::finite(value, "").ok()
}

fn parse_point(value: &Value) -> Option<Point> {
    let [x, y, z] = <&[Value; 3]>::try_from(value.as_array()?.as_slice()).ok()?;
    Some([number(x)?, number(y)?, number(z)?])
}

fn python_string(value: &str) -> String {
    let delimiter = if value.contains('\'') && !value.contains('"') {
        '"'
    } else {
        '\''
    };
    let mut result = String::from(delimiter);
    for ch in value.chars() {
        if ch == delimiter || ch == '\\' {
            result.push('\\');
        }
        if ch.is_control() {
            result.extend(ch.escape_debug());
        } else {
            result.push(ch);
        }
    }
    result.push(delimiter);
    result
}

fn read_attachments(path: &Path) -> Result<Vec<Attachment>, String> {
    let error = |cause: &dyn std::fmt::Display| {
        format!(
            "ERROR: cannot read attachments file {}: {cause}",
            path.display()
        )
    };
    let bytes = fs::read(path).map_err(|cause| error(&cause))?;
    let doc: Value = serde_json::from_slice(&bytes).map_err(|cause| error(&cause))?;
    let entries = doc
        .as_array()
        .filter(|entries| !entries.is_empty())
        .ok_or_else(|| {
            format!(
                "ERROR: {} must be a non-empty JSON list of attachment entries",
                path.display()
            )
        })?;
    entries
        .iter()
        .enumerate()
        .map(|(idx, entry)| {
            let Some(fields) = entry.as_object() else {
                return Err(format!(
                    "ERROR: entry {idx} in {} is not an object",
                    path.display()
                ));
            };
            for key in ["name", "part", "at"] {
                if !fields.contains_key(key) {
                    return Err(format!(
                        "ERROR: entry {idx} in {} is missing required key '{key}'",
                        path.display()
                    ));
                }
            }
            let name = fields["name"].as_str().unwrap_or_default().to_owned();
            let part = fields["part"]
                .as_str()
                .ok_or_else(|| format!("ERROR: entry {idx} ({name}): 'part' must be a string"))?
                .to_owned();
            let point = parse_point(&fields["at"])
                .ok_or_else(|| format!("ERROR: entry {idx} ({name}): 'at' must be [x, y, z]"))?;
            let feature = fields
                .get("feature")
                .and_then(Value::as_str)
                .unwrap_or("attachment")
                .to_owned();
            let size = |key: &str| {
                scad_core::num::optional(fields.get(key), key)
                    .and_then(|x| x.map(|x| scad_core::num::nonneg(x, key)).transpose())
                    .map_err(|e| format!("ERROR: entry {idx} ({name}): {e}"))
            };
            let min_material = size("min_material_mm")?.filter(|value| *value != 0.0);
            let tolerance = size("tol_mm")?
                .filter(|value| *value != 0.0)
                .unwrap_or_else(|| min_material.unwrap_or(0.0).max(5.0));
            Ok(Attachment {
                name,
                part,
                point,
                feature,
                min_material,
                tolerance,
            })
        })
        .collect()
}

fn solid_ring(mesh: &Containment, [x, y, z]: Point, radius: f64) -> usize {
    (0..6)
        .flat_map(|sample| {
            let (dy, dx) = (TAU * f64::from(sample) / 6.0).sin_cos();
            let (dx, dy) = (dx * radius, dy * radius);
            [
                [x + dx, y + dy, z],
                [x + dx, y, z + dy],
                [x, y + dx, z + dy],
            ]
        })
        .filter(|&point| mesh.contains(point))
        .count()
}

fn dot(a: Point, b: Point) -> f64 {
    a.iter().zip(b).map(|(a, b)| a * b).sum()
}

fn cross(u: Point, v: Point) -> Point {
    [
        u[1] * v[2] - u[2] * v[1],
        u[2] * v[0] - u[0] * v[2],
        u[0] * v[1] - u[1] * v[0],
    ]
}

fn point_plane_distance(normal: Point, point: Point, plane_point: Point) -> f64 {
    dot(
        [
            point[0] - plane_point[0],
            point[1] - plane_point[1],
            point[2] - plane_point[2],
        ],
        normal,
    )
    .abs()
}

fn unit_normal(mesh: &Mesh, face: [u32; 3]) -> Option<(Point, Point)> {
    let [a, b, c] = face.map(|index| mesh.vertices[index as usize]);
    let n = cross(
        [b[0] - a[0], b[1] - a[1], b[2] - a[2]],
        [c[0] - a[0], c[1] - a[1], c[2] - a[2]],
    );
    let length = dot(n, n).sqrt();
    (length.is_finite() && length > 1.0e-12).then(|| (n.map(|value| value / length), a))
}

// Grid axes for `is_locally_plain`: the face directions near the point when
// they are at most three mutually orthogonal ones (a slab or block corner in
// any orientation), else the world axes. Each axis is signed and ordered by
// its dominant world component, so axis-aligned parts keep the world grid.
fn local_frame(mesh: &Mesh, point: Point, reach: f64) -> [Point; 3] {
    const WORLD: [Point; 3] = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
    let major = |n: Point| {
        (0..3)
            .max_by(|&i, &j| n[i].abs().total_cmp(&n[j].abs()))
            .unwrap_or(0)
    };
    let canonical = |n: Point| {
        if n[major(n)] < 0.0 {
            n.map(|value| -value)
        } else {
            n
        }
    };
    let mut axes: Vec<Point> = Vec::new();
    for face in &mesh.faces {
        let Some((n, a)) = unit_normal(mesh, *face) else {
            continue;
        };
        let corners = face.map(|index| mesh.vertices[index as usize]);
        let near_box = (0..3).all(|axis| {
            corners.iter().any(|c| c[axis] >= point[axis] - reach)
                && corners.iter().any(|c| c[axis] <= point[axis] + reach)
        });
        if !near_box || point_plane_distance(n, point, a) > reach {
            continue;
        }
        if axes.iter().any(|old| dot(*old, n).abs() > 1.0 - 1.0e-6) {
            continue;
        }
        if axes.len() == 3 || axes.iter().any(|old| dot(*old, n).abs() > 1.0e-3) {
            return WORLD;
        }
        axes.push(canonical(n));
    }
    if axes.is_empty() {
        return WORLD;
    }
    if axes.len() == 1 {
        let n = axes[0];
        let e = WORLD
            .into_iter()
            .min_by(|e, f| dot(*e, n).abs().total_cmp(&dot(*f, n).abs()))
            .unwrap_or(WORLD[0]);
        let u = std::array::from_fn(|axis| e[axis] - dot(e, n) * n[axis]);
        let length = dot(u, u).sqrt();
        axes.push(canonical(u.map(|value| value / length)));
    }
    if axes.len() == 2 {
        axes.push(canonical(cross(axes[0], axes[1])));
    }
    axes.sort_by_key(|n| major(*n));
    [axes[0], axes[1], axes[2]]
}

// The frame of the face nearest the point (its normal and two in-plane axes). Faces of other
// features inside the `local_frame` reach but outside the sampled cube send that frame to the
// world grid, where a tilted plain slab no longer looks plain.
fn nearest_face_frame(mesh: &Mesh, point: Point) -> Option<[Point; 3]> {
    let surface = QueryMesh::new(mesh)
        .ok()?
        .closest_point(&QueryPose::IDENTITY, point, false, None)
        .ok()??
        .point;
    let n: Point = std::array::from_fn(|axis| point[axis] - surface[axis]);
    let length = dot(n, n).sqrt();
    (length > 1.0e-9).then(|| {
        let n = n.map(|value| value / length);
        let e = if n[0].abs() < 0.9 {
            [1.0, 0.0, 0.0]
        } else {
            [0.0, 1.0, 0.0]
        };
        let u = cross(n, e);
        let u = u.map(|value| value / dot(u, u).sqrt());
        [n, u, cross(n, u)]
    })
}

fn is_locally_plain(mesh: &Containment, frame: [Point; 3], point: Point, tolerance: f64) -> bool {
    const GRID: usize = 11;
    let coordinates = |index: usize| [index / (GRID * GRID), index / GRID % GRID, index % GRID];
    let mut bounds = [(GRID, 0); 3];
    let mut solid = [false; GRID * GRID * GRID];
    for (index, present) in solid.iter_mut().enumerate() {
        let location = coordinates(index);
        let sample = std::array::from_fn(|axis| {
            point[axis]
                + 0.0137
                + (0..3)
                    .map(|k| frame[k][axis] * (location[k] as f64 / 5.0 - 1.0) * tolerance)
                    .sum::<f64>()
        });
        *present = mesh.contains(sample);
        if *present {
            for (bound, coordinate) in bounds.iter_mut().zip(location) {
                *bound = (bound.0.min(coordinate), bound.1.max(coordinate));
            }
        }
    }
    bounds[0].0 < GRID
        && solid.iter().enumerate().all(|(index, present)| {
            *present
                || coordinates(index)
                    .into_iter()
                    .zip(bounds)
                    .any(|(i, (lo, hi))| i < lo || i > hi)
        })
}

// A plain cuboid remains a plain cuboid after rotation, even though its axis
// aligned bounding box is larger than its volume. Identify the six planar
// faces by their three unoriented normal directions.
fn is_plain_box(mesh: &Mesh) -> bool {
    let mut directions: Vec<Point> = Vec::new();
    for face in &mesh.faces {
        let Some((n, _)) = unit_normal(mesh, *face) else {
            continue;
        };
        if !directions
            .iter()
            .any(|old| old.iter().zip(n).map(|(a, b)| a * b).sum::<f64>().abs() > 1.0 - 1.0e-6)
        {
            directions.push(n);
            if directions.len() > 3 {
                return false;
            }
        }
    }
    directions.len() == 3 && mesh.topology().is_watertight
}

fn usage(message: String, lines: Vec<String>) -> Outcome {
    Outcome::new(Verdict::Usage(message.clone()), lines).with_stderr(vec![message])
}

pub fn run(attachments: &Path, stls: &[PathBuf]) -> Outcome {
    run_with_assets(attachments, stls, None)
}

pub(crate) fn run_with_assets(
    attachments: &Path,
    stls: &[PathBuf],
    assets: Option<&crate::mesh_assets::MeshAssets>,
) -> Outcome {
    let entries = match read_attachments(attachments) {
        Ok(entries) => entries,
        Err(error) => return usage(error, vec![]),
    };
    let mut meshes = BTreeMap::new();
    let mut order = Vec::new();
    for path in stls {
        if !path.is_file() {
            return usage(format!("ERROR: STL not found: {}", path.display()), vec![]);
        }
        let decoded;
        let mesh = if let Some(mesh) = assets.and_then(|assets| assets.get(path)) {
            mesh
        } else {
            decoded = match scad_mesh::load(path) {
                Ok(mesh) => mesh,
                Err(error) => {
                    return usage(
                        format!("ERROR: cannot load mesh {}: {error}", path.display()),
                        vec![],
                    );
                }
            };
            &decoded
        };
        let Some(index) = Containment::new(mesh) else {
            return usage(
                format!("ERROR: STL is empty or invalid: {}", path.display()),
                vec![],
            );
        };
        let name = path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        if !meshes.contains_key(&name) {
            order.push(name.clone());
        }
        let metrics = mesh.metrics();
        let bare = metrics.bounds.and_then(|[low, high]| {
            let bbox: f64 = low.into_iter().zip(high).map(|(a, b)| b - a).product();
            (mesh.topology().is_volume && (metrics.volume >= 0.995 * bbox || is_plain_box(mesh)))
                .then_some((metrics.volume, bbox))
        });
        meshes.insert(name, (index, bare, mesh.clone()));
    }

    let mut lines = Vec::new();
    let mut failures = Vec::new();
    let mut judged_attachments = 0usize;
    for entry in &entries {
        judged_attachments = judged_attachments.saturating_add(1);
        // Exact stem wins, else one case-insensitive match; several stay "multiple STLs".
        let stem = |name: &String| {
            Path::new(name)
                .file_stem()
                .and_then(|stem| stem.to_str())
                .unwrap_or_default()
                .to_owned()
        };
        let stems: Vec<String> = order.iter().map(stem).collect();
        let matches: Vec<_> = match resolve_name(stems.iter().map(String::as_str), &entry.part) {
            Ok(found) => order.iter().filter(|name| stem(name) == found).collect(),
            Err(ResolveError::Missing(_)) => Vec::new(),
            Err(ResolveError::Ambiguous(_, found)) => order
                .iter()
                .filter(|name| found.contains(&stem(name)))
                .collect(),
        };
        let (name, (index, bare, mesh)) = match matches.as_slice() {
            [name] => (*name, &meshes[*name]),
            [] => {
                return usage(
                    format!(
                        "ERROR: no input STL matches part {} (declared by attachment {})",
                        python_string(&entry.part),
                        python_string(&entry.name)
                    ),
                    lines,
                );
            }
            several => {
                let names: Vec<_> = several.iter().map(|name| python_string(name)).collect();
                return usage(
                    format!(
                        "ERROR: part {} (attachment {}) matches multiple STLs: [{}]",
                        python_string(&entry.part),
                        python_string(&entry.name),
                        names.join(", ")
                    ),
                    lines,
                );
            }
        };
        let inside = index.contains(entry.point);
        let mut detail = if inside {
            "material present"
        } else {
            "EMPTY SPACE"
        }
        .to_owned();
        let ring = entry.min_material.filter(|_| inside).map(|width| {
            let radius = width / 2.0;
            let result = solid_ring(index, entry.point, radius);
            detail.push_str(&format!(", ring {result}/18 solid at r={radius:.2}mm"));
            result
        });
        let bare = bare.filter(|_| inside);
        if let Some((volume, bbox)) = bare {
            detail.push_str(&format!("; but {name} is a bare block ({volume:.0} of {bbox:.0} mm3 bounding box): no boss, hole or flange anywhere -- Hint: model the attachment feature the fastener goes through"));
        }
        let plain_in = |frame| is_locally_plain(index, frame, entry.point, entry.tolerance);
        let no_feature = inside
            && bare.is_none()
            && (plain_in(local_frame(
                mesh,
                entry.point,
                entry.tolerance * 3.0_f64.sqrt(),
            )) || nearest_face_frame(mesh, entry.point).is_some_and(plain_in));
        if no_feature {
            let tolerance = crate::scad_render::significant(entry.tolerance, 6);
            detail.push_str(&format!("; but only plain block material within {tolerance} mm of the point: no boss, hole or flange there (the part's feature is elsewhere) -- Hint: move the declared point onto the feature, model the feature at the point, or raise tol_mm if the feature is larger than that"));
        }
        let too_thin = ring.is_some_and(|solid| solid < 9);
        let point = format!("{:?}", entry.point);
        let status = if !inside {
            failures.push(format!("  - {} ({name}): no material at {point} (required: solid material there) -- the attachment feature is missing, was removed, or has drifted. A fastener cannot go through air. Hint: model the missing feature in the part, or correct the declared point in attachments.json", entry.name));
            "FAIL"
        } else if too_thin {
            let solid = ring.unwrap_or_default();
            failures.push(format!("  - {} ({name}): material at {point} is too thin (ring only {solid}/18 solid samples, required >= 9) -- likely a sliver, not a usable boss. Hint: thicken the boss around the point, or lower min_material in attachments.json", entry.name));
            "FAIL"
        } else if bare.is_some() || no_feature {
            failures.push(format!(
                "  - {} ({name}): material at {point} but no attachment feature there (required: a boss, hole or flange at the point; see above) -- Hint: move the declared point onto the feature, or model the feature at the point",
                entry.name
            ));
            "FAIL"
        } else {
            "PASS"
        };
        let hint = if !inside {
            " -- Hint: model the missing feature in the part, or correct the declared point in attachments.json (wrong coordinate system?)"
        } else if too_thin {
            " -- Hint: thicken the boss around the point, or lower min_material in attachments.json if the smaller ring is really enough"
        } else {
            ""
        };
        lines.push(format!(
            "{status}: {} [{}] on {name} at {point} -- {detail}{hint}",
            entry.name, entry.feature
        ));
    }
    lines.push(String::new());
    if failures.is_empty() {
        lines.push(format!(
            "OK: all {} declared attachment point(s) have material.",
            entries.len()
        ));
        Outcome::new(
            if entries.is_empty() {
                Verdict::Done
            } else {
                judged_pass(judged_attachments)
            },
            lines,
        )
    } else {
        lines.push(format!(
            "{} of {} declared attachment point(s) have a problem:",
            failures.len(),
            entries.len()
        ));
        lines.extend(failures);
        lines.push("Fix by modelling the feature, or correct the declared point if it was written in the wrong coordinate system -- do not delete the declaration to make this pass.".into());
        Outcome::new(Verdict::Fail, lines)
    }
}

#[cfg(test)]
mod tests {
    use super::{EXIT_MAP, is_plain_box, run};
    use scad_mesh::Mesh;
    use std::path::Path;

    #[test]
    fn two_points_on_a_cylinder_pin_two_attachment_judgements() {
        use scad_core::{Checked, Verdict};
        use std::{f64::consts::TAU, fs};
        let dir =
            std::env::temp_dir().join(format!("attachment-count-{}", scad_core::unique_suffix()));
        fs::create_dir_all(&dir).unwrap();
        let mut vertices = Vec::new();
        let n = 32_u32;
        for z in [0.0, 10.0] {
            for i in 0..n {
                let a = TAU * f64::from(i) / f64::from(n);
                vertices.push([5.0 * a.cos(), 5.0 * a.sin(), z]);
            }
        }
        let mut faces = Vec::new();
        for i in 0..n {
            let j = (i + 1) % n;
            faces.extend([[i, j, n + j], [i, n + j, n + i]]);
        }
        faces.extend((1..n - 1).flat_map(|i| [[0, i + 1, i], [n, n + i, n + i + 1]]));
        let stl = dir.join("body.stl");
        scad_mesh::write_stl(
            &mut fs::File::create(&stl).unwrap(),
            &Mesh { vertices, faces },
        )
        .unwrap();
        let json = dir.join("attachments.json");
        fs::write(&json, r#"[{"name":"left","part":"body","at":[0,0,3],"feature":"boss","min_material_mm":1},{"name":"right","part":"body","at":[0,0,7],"feature":"boss","min_material_mm":1}]"#).unwrap();
        let out = run(&json, &[stl]);
        assert_eq!(out.verdict, Verdict::Passed(Checked::new(2).unwrap())); // 2 declared attachment points
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn missing_declaration_is_usage_error() {
        let output = run(Path::new("unavailable/attachments.json"), &[]);
        assert_eq!(EXIT_MAP.code_for(&output.verdict), 4);
        assert!(output.stderr_lines[0].contains("cannot read attachments file"));
    }

    #[test]
    fn rotated_plain_slab_is_still_classified_as_a_plain_box() {
        let corners = [
            [-2.0, -1.0, -0.5],
            [2.0, -1.0, -0.5],
            [2.0, 1.0, -0.5],
            [-2.0, 1.0, -0.5],
            [-2.0, -1.0, 0.5],
            [2.0, -1.0, 0.5],
            [2.0, 1.0, 0.5],
            [-2.0, 1.0, 0.5],
        ];
        let vertices = corners
            .into_iter()
            .map(|[x, y, z]| {
                let z_angle = 30.0_f64.to_radians();
                let x_angle = 17.0_f64.to_radians();
                let rotated_y = y * x_angle.cos() - z * x_angle.sin();
                let rotated_z = y * x_angle.sin() + z * x_angle.cos();
                [
                    x * z_angle.cos() - rotated_y * z_angle.sin(),
                    x * z_angle.sin() + rotated_y * z_angle.cos(),
                    rotated_z,
                ]
            })
            .collect();
        let faces = vec![
            [0, 2, 1],
            [0, 3, 2],
            [4, 5, 6],
            [4, 6, 7],
            [0, 1, 5],
            [0, 5, 4],
            [1, 2, 6],
            [1, 6, 5],
            [2, 3, 7],
            [2, 7, 6],
            [3, 0, 4],
            [3, 4, 7],
        ];
        assert!(is_plain_box(&Mesh { vertices, faces }));
    }

    /// A closed box: `origin` plus non-negative multiples of the three edge vectors.
    fn boxed(origin: [f64; 3], edges: [[f64; 3]; 3], mesh: &mut Mesh) {
        let base = u32::try_from(mesh.vertices.len()).unwrap_or(u32::MAX);
        for corner in 0..8 {
            let pick = [corner & 1, corner >> 1 & 1, corner >> 2 & 1];
            mesh.vertices.push(std::array::from_fn(|axis| {
                origin[axis]
                    + (0..3)
                        .map(|k| f64::from(pick[k]) * edges[k][axis])
                        .sum::<f64>()
            }));
        }
        for [a, b, c] in [
            [0, 2, 1],
            [1, 2, 3],
            [4, 5, 6],
            [5, 7, 6],
            [0, 1, 4],
            [1, 5, 4],
            [2, 6, 3],
            [3, 6, 7],
            [0, 4, 2],
            [2, 4, 6],
            [1, 3, 5],
            [3, 7, 5],
        ] {
            mesh.faces.push([base + a, base + b, base + c]);
        }
    }

    // 2026-12-05 benchmark: a 20 x 20 x 3 fin tilted 30 deg, an m3 boss declared on its plain
    // face. A world-aligned face 8 mm away (outside the 5 mm sample cube, inside the sqrt(3)
    // reach) made the frame fall back to the world grid, and the plain slab passed as a feature.
    #[test]
    fn tilted_plain_fin_is_plain_even_with_an_axis_aligned_face_nearby() {
        let (s, c) = 30.0_f64.to_radians().sin_cos();
        let mut mesh = Mesh {
            vertices: Vec::new(),
            faces: Vec::new(),
        };
        boxed(
            [40.0, 0.0, 0.0],
            [
                [20.0 * c, 0.0, 20.0 * s],
                [0.0, 20.0, 0.0],
                [-3.0 * s, 0.0, 3.0 * c],
            ],
            &mut mesh,
        );
        boxed(
            [44.0, 16.0, -4.0],
            [[8.0, 0.0, 0.0], [0.0, 3.0, 0.0], [0.0, 0.0, 4.0]],
            &mut mesh,
        );
        let dir = std::env::temp_dir().join(format!("scad-attachment-fin-{}", std::process::id()));
        assert!(std::fs::create_dir_all(&dir).is_ok());
        let stl = dir.join("base.stl");
        assert!(
            std::fs::File::create(&stl)
                .is_ok_and(|mut f| scad_mesh::write_stl(&mut f, &mesh).is_ok())
        );
        let json = dir.join("attachments.json");
        // fin-local (10, 10, 1.5): mid-face, mid-thickness
        let at = [40.0 + 10.0 * c - 1.5 * s, 10.0, 10.0 * s + 1.5 * c];
        assert!(std::fs::write(&json, format!(r#"[{{"name":"a1","part":"base","at":[{},{},{}],"feature":"m3 boss","min_material_mm":2}}]"#, at[0], at[1], at[2])).is_ok());
        let output = run(&json, &[stl]);
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(
            output.verdict,
            scad_core::Verdict::Fail,
            "{:?}",
            output.lines
        );
        assert!(
            output
                .lines
                .iter()
                .any(|l| l.contains("only plain block material")),
            "{:?}",
            output.lines
        );
    }

    #[test]
    fn exact_stem_wins_over_a_case_only_duplicate() {
        // Two directories: a case-insensitive file system cannot hold Arm.stl and arm.stl.
        let dir = std::env::temp_dir().join(format!(
            "scad-attachment-dup-{}",
            scad_core::unique_suffix()
        ));
        let stls: Vec<_> = ["a/Arm.stl", "b/arm.stl"]
            .iter()
            .map(|name| {
                let mut mesh = Mesh::default();
                boxed(
                    [0.0; 3],
                    [[10.0, 0.0, 0.0], [0.0, 10.0, 0.0], [0.0, 0.0, 10.0]],
                    &mut mesh,
                );
                let path = dir.join(name);
                assert!(std::fs::create_dir_all(path.parent().unwrap()).is_ok());
                assert!(
                    std::fs::File::create(&path)
                        .is_ok_and(|mut f| scad_mesh::write_stl(&mut f, &mesh).is_ok())
                );
                path
            })
            .collect();
        let json = dir.join("attachments.json");
        assert!(std::fs::write(&json, r#"[{"name":"a1","part":"arm","at":[5,5,5],"feature":"m3 boss","min_material_mm":2}]"#).is_ok());
        let output = run(&json, &stls);
        let _ = std::fs::remove_dir_all(&dir);
        assert_ne!(EXIT_MAP.code_for(&output.verdict), 4, "{output:?}");
        assert!(
            output.lines.iter().any(|l| l.contains("arm.stl")),
            "{output:?}"
        );
    }
}

#[cfg(test)]
mod formula_registry_tests {
    use super::point_plane_distance;
    #[test]
    fn formula_geo_010_reference_plane_distance() {
        let (n, p) = ([2. / 3., -1. / 3., 2. / 3.], [3., 1., 4.]);
        // (3, 0, 0) lies on 2x-y+2z-6=0.
        let distance = point_plane_distance(n, p, [3., 0., 0.]);
        assert!((distance - 7. / 3.).abs() < 1e-12);
    }
    #[test]
    fn formula_geo_010_negative_unnormalized_normal() {
        let unnormalized = 2. * 0. - 1. * 1. + 2. * 4.;
        assert_eq!(unnormalized, 7.);
        assert_ne!(
            point_plane_distance([2. / 3., -1. / 3., 2. / 3.], [3., 1., 4.], [3., 0., 0.]),
            7.
        );
    }
}

fn judged_pass(count: usize) -> Verdict {
    scad_core::Checked::new(count).map_or(Verdict::Done, Verdict::Passed)
}
