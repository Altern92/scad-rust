use scad_core::{ExitMap, Outcome, Verdict};
use scad_mesh::{
    Mesh, Point,
    query::{QueryMesh, QueryPose},
    sampling::sample_surface_seed_zero,
};
use serde_json::Value;
use std::{
    collections::{HashMap, HashSet, VecDeque},
    fs,
    path::{Path, PathBuf},
};

pub const EXIT_MAP: ExitMap = ExitMap {
    pass: 0,
    fail: 3,
    degraded: None,
    usage: 4,
    extra: &[("none", 2)],
};
const SEL_DEG: f64 = 15.0;
const TIE_MM: f64 = 0.01;
const TIE_AREA: f64 = 0.99;
const PAR_DEG: f64 = 0.5;

#[derive(Clone, Copy, Debug)]
struct V([f64; 3]);
impl V {
    fn add(self, b: V) -> V {
        V([self.0[0] + b.0[0], self.0[1] + b.0[1], self.0[2] + b.0[2]])
    }
    fn sub(self, b: V) -> V {
        V([self.0[0] - b.0[0], self.0[1] - b.0[1], self.0[2] - b.0[2]])
    }
    fn mul(self, s: f64) -> V {
        V([self.0[0] * s, self.0[1] * s, self.0[2] * s])
    }
    fn dot(self, b: V) -> f64 {
        self.0[0] * b.0[0] + self.0[1] * b.0[1] + self.0[2] * b.0[2]
    }
    fn cross(self, b: V) -> V {
        V([
            self.0[1] * b.0[2] - self.0[2] * b.0[1],
            self.0[2] * b.0[0] - self.0[0] * b.0[2],
            self.0[0] * b.0[1] - self.0[1] * b.0[0],
        ])
    }
    fn norm(self) -> f64 {
        self.dot(self).sqrt()
    }
    fn unit(self, what: &str) -> Result<V, String> {
        let n = self.norm();
        if !n.is_finite() || n < 1e-9 {
            Err(format!("{what} is a zero vector"))
        } else {
            Ok(self.mul(1.0 / n))
        }
    }
    fn from(p: Point) -> V {
        V(p)
    }
}
fn angle(a: V, b: V) -> f64 {
    a.dot(b).abs().clamp(0.0, 1.0).acos().to_degrees()
}
fn fmt(v: f64) -> String {
    if v == 0.0 { "0".into() } else { format!("{v}") }
}
fn usage(message: String) -> Outcome {
    Outcome::new(Verdict::Usage(message.clone()), Vec::new()).with_stderr(vec![message])
}

fn vec3(v: &Value, what: &str) -> Result<V, String> {
    let a = v
        .as_array()
        .ok_or_else(|| format!("{what} must be [x, y, z]"))?;
    if a.len() != 3 {
        return Err(format!("{what} must be [x, y, z]"));
    }
    let mut p = [0.0; 3];
    for (i, x) in a.iter().enumerate() {
        p[i] = x
            .as_f64()
            .ok_or_else(|| format!("{what} must be [x, y, z]"))?;
        if !p[i].is_finite() {
            return Err(format!("{what} must be [x, y, z]"));
        }
    }
    Ok(V(p))
}
fn number(rel: &Value, key: &str, default: f64) -> Result<f64, String> {
    match rel.get(key) {
        None => Ok(default),
        Some(v) => v
            .as_f64()
            .filter(|n| n.is_finite())
            .ok_or_else(|| format!("{key} must be a finite number")),
    }
}
fn parse_parts(rel: &Value) -> Result<[String; 2], String> {
    let typ = rel.get("type").and_then(Value::as_str).unwrap_or("None");
    let p = rel
        .get("parts")
        .and_then(Value::as_array)
        .filter(|p| p.len() == 2)
        .ok_or_else(|| format!("{typ}: parts must name two positioned parts"))?;
    let a = p[0]
        .as_str()
        .filter(|s| !s.is_empty())
        .ok_or_else(|| format!("{typ}: parts must name two positioned parts"))?;
    let b = p[1]
        .as_str()
        .filter(|s| !s.is_empty())
        .ok_or_else(|| format!("{typ}: parts must name two positioned parts"))?;
    Ok([a.to_owned(), b.to_owned()])
}
fn mesh(
    name: &str,
    pos: &Path,
    paths: Option<&[PathBuf]>,
    cache: &mut HashMap<String, Mesh>,
) -> Result<Mesh, String> {
    if let Some(m) = cache.get(name) {
        return Ok(m.clone());
    }
    let filename = format!("{name}.stl");
    let path = match paths {
        Some(paths) => paths
            .iter()
            .find(|path| {
                path.file_name()
                    .is_some_and(|file| file == filename.as_str())
            })
            .cloned()
            .ok_or_else(|| format!("no positioned part '{name}' produced by this run"))?,
        None => pos.join(filename),
    };
    if !path.is_file() {
        return Err(format!(
            "no positioned part '{name}' ({}; run validate_scad.sh --all)",
            path.display()
        ));
    }
    let m = scad_mesh::load(&path).map_err(|e| format!("cannot load {}: {e}", path.display()))?;
    cache.insert(name.to_owned(), m.clone());
    Ok(m)
}
#[derive(Clone)]
struct Face {
    n: V,
    c: V,
    area: f64,
}
#[allow(clippy::iter_over_hash_type)]
fn face_features(m: &Mesh) -> Vec<Face> {
    let mut normals = Vec::with_capacity(m.faces.len());
    let mut centers = Vec::with_capacity(m.faces.len());
    let mut areas = Vec::with_capacity(m.faces.len());
    for f in &m.faces {
        let a = V::from(m.vertices[f[0] as usize]);
        let b = V::from(m.vertices[f[1] as usize]);
        let c = V::from(m.vertices[f[2] as usize]);
        let cr = b.sub(a).cross(c.sub(a));
        let area = cr.norm() / 2.0;
        normals.push(cr.unit("face normal").unwrap_or(V([0.0; 3])));
        centers.push(a.add(b).add(c).mul(1.0 / 3.0));
        areas.push(area);
    }
    let mut edge: HashMap<(u32, u32), Vec<usize>> = HashMap::new();
    for (i, f) in m.faces.iter().enumerate() {
        for k in 0..3 {
            let a = f[k];
            let b = f[(k + 1) % 3];
            edge.entry((a.min(b), a.max(b))).or_default().push(i)
        }
    }
    let mut adj = vec![Vec::new(); m.faces.len()];
    for ids in edge.values() {
        for &a in ids {
            for &b in ids {
                if a != b {
                    adj[a].push(b)
                }
            }
        }
    }
    let mut seen = vec![false; m.faces.len()];
    let mut out = Vec::new();
    for i in 0..m.faces.len() {
        if seen[i] || areas[i] == 0.0 {
            continue;
        }
        seen[i] = true;
        let mut q = VecDeque::from([i]);
        let mut group = Vec::new();
        while let Some(a) = q.pop_front() {
            group.push(a);
            for &b in &adj[a] {
                if !seen[b]
                    && angle(normals[a], normals[b]) <= PAR_DEG
                    && normals[a].dot(centers[b].sub(centers[a])).abs() <= 1e-5
                {
                    seen[b] = true;
                    q.push_back(b)
                }
            }
        }
        let area = group.iter().map(|&j| areas[j]).sum::<f64>();
        let n = normals[i];
        let c = group
            .iter()
            .fold(V([0.0; 3]), |s, &j| s.add(centers[j].mul(areas[j])))
            .mul(1.0 / area);
        out.push(Face { n, c, area });
    }
    out
}
fn pick_face(m: &Mesh, name: &str, normal: Option<V>) -> Result<Face, String> {
    let fs = face_features(m);
    if fs.is_empty() {
        return Err(format!("{name}: no flat face"));
    }
    let (best, rivals, what) = if let Some(raw) = normal {
        let n = raw.unit(&format!("{name}: normal"))?;
        let cand: Vec<usize> = fs
            .iter()
            .enumerate()
            .filter(|(_, f)| f.n.dot(n).clamp(-1.0, 1.0).acos().to_degrees() <= SEL_DEG)
            .map(|(i, _)| i)
            .collect();
        if cand.is_empty() {
            return Err(format!(
                "{name}: no flat face within 15 deg of normal {:?}",
                raw.0
            ));
        }
        let i = *cand
            .iter()
            .max_by(|&&a, &&b| fs[a].c.dot(n).total_cmp(&fs[b].c.dot(n)))
            .unwrap_or(&cand[0]);
        let rivals: Vec<usize> = cand
            .into_iter()
            .filter(|&j| j != i && fs[j].c.dot(n) >= fs[i].c.dot(n) - TIE_MM)
            .collect();
        (i, rivals, format!("outermost face along {:?}", raw.0))
    } else {
        let i = (0..fs.len())
            .max_by(|&a, &b| fs[a].area.total_cmp(&fs[b].area))
            .unwrap_or(0);
        let rivals = (0..fs.len())
            .filter(|&j| j != i && fs[j].area >= TIE_AREA * fs[i].area)
            .collect();
        (i, rivals, "largest flat face".to_owned())
    };
    if rivals.iter().any(|&j| angle(fs[j].n, fs[best].n) > PAR_DEG) {
        return Err(format!(
            "{name}: {what} is ambiguous (two non-parallel faces tie) -- pick it with a normal"
        ));
    }
    Ok(fs[best].clone())
}
fn linsolve3(mut a: [[f64; 4]; 3]) -> Option<[f64; 3]> {
    for i in 0..3 {
        let mut p = i;
        for j in i + 1..3 {
            if a[j][i].abs() > a[p][i].abs() {
                p = j
            }
        }
        if a[p][i].abs() < 1e-12 {
            return None;
        }
        a.swap(i, p);
        let d = a[i][i];
        for entry in &mut a[i][i..] {
            *entry /= d;
        }
        for j in 0..3 {
            if j != i {
                let d = a[j][i];
                for k in i..4 {
                    a[j][k] -= d * a[i][k]
                }
            }
        }
    }
    Some([a[0][3], a[1][3], a[2][3]])
}
fn smallest_eigenvector(mut a: [[f64; 3]; 3]) -> V {
    let mut v = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
    for _ in 0..32 {
        let mut p = 0;
        let mut q = 1;
        for (i, j) in [(0, 1), (0, 2), (1, 2)] {
            if a[i][j].abs() > a[p][q].abs() {
                p = i;
                q = j
            }
        }
        if a[p][q].abs() < 1e-12 {
            break;
        }
        let phi = 0.5 * (2.0 * a[p][q]).atan2(a[q][q] - a[p][p]);
        let (c, s) = (phi.cos(), phi.sin());
        let app = c * c * a[p][p] - 2.0 * s * c * a[p][q] + s * s * a[q][q];
        let aqq = s * s * a[p][p] + 2.0 * s * c * a[p][q] + c * c * a[q][q];
        for k in 0..3 {
            if k != p && k != q {
                let x = a[k][p];
                let y = a[k][q];
                a[k][p] = c * x - s * y;
                a[p][k] = a[k][p];
                a[k][q] = s * x + c * y;
                a[q][k] = a[k][q]
            }
        }
        a[p][p] = app;
        a[q][q] = aqq;
        a[p][q] = 0.0;
        a[q][p] = 0.0;
        for row in &mut v {
            let x = row[p];
            let y = row[q];
            row[p] = c * x - s * y;
            row[q] = s * x + c * y
        }
    }
    let i = (0..3)
        .min_by(|&x, &y| a[x][x].total_cmp(&a[y][y]))
        .unwrap_or(2);
    V([v[0][i], v[1][i], v[2][i]])
        .unit("axis")
        .unwrap_or(V([0.0, 0.0, 1.0]))
}
#[derive(Clone)]
struct Cylinder {
    axis: V,
    point: V,
    points: Vec<V>,
}
#[allow(clippy::cast_possible_truncation, clippy::iter_over_hash_type)]
fn cylinder_features(
    m: &Mesh,
    name: &str,
    axis_input: &Value,
    near_input: Option<&Value>,
) -> Result<Cylinder, String> {
    let axis = vec3(axis_input, "axis")?;
    let near = near_input.map(|value| vec3(value, "near")).transpose()?;
    let vector_repr = |input: &Value| {
        let values = input.as_array().into_iter().flatten().map(Value::to_string);
        format!("[{}]", values.collect::<Vec<_>>().join(", "))
    };
    let d = axis.unit("axis")?;
    let mut normals = Vec::new();
    let mut sel = Vec::new();
    for f in &m.faces {
        let a = V::from(m.vertices[f[0] as usize]);
        let b = V::from(m.vertices[f[1] as usize]);
        let c = V::from(m.vertices[f[2] as usize]);
        let cr = b.sub(a).cross(c.sub(a));
        let n = cr.unit("face normal").unwrap_or(V([0.0; 3]));
        normals.push(n);
        if n.dot(d).abs() < SEL_DEG.to_radians().sin() {
            sel.push(true)
        } else {
            sel.push(false)
        }
    }
    let mut edges: HashMap<(u32, u32), Vec<usize>> = HashMap::new();
    for (i, f) in m.faces.iter().enumerate() {
        for k in 0..3 {
            let a = f[k];
            let b = f[(k + 1) % 3];
            edges.entry((a.min(b), a.max(b))).or_default().push(i)
        }
    }
    let mut adj = vec![Vec::new(); m.faces.len()];
    for ids in edges.values() {
        for &a in ids {
            for &b in ids {
                if a != b {
                    adj[a].push(b)
                }
            }
        }
    }
    let mut seen = vec![false; m.faces.len()];
    let mut found = Vec::new();
    for i in 0..m.faces.len() {
        if !sel[i] || seen[i] {
            continue;
        }
        let mut q = VecDeque::from([i]);
        seen[i] = true;
        let mut comp = Vec::new();
        while let Some(a) = q.pop_front() {
            comp.push(a);
            for &b in &adj[a] {
                if sel[b] && !seen[b] {
                    seen[b] = true;
                    q.push_back(b)
                }
            }
        }
        let pts: Vec<V> = comp
            .iter()
            .flat_map(|&j| m.faces[j].iter().map(|&k| V::from(m.vertices[k as usize])))
            .collect();
        let mut cov = [[0.0; 3]; 3];
        for &j in &comp {
            let a = normals[j];
            for r in 0..3 {
                for c in 0..3 {
                    cov[r][c] += a.0[r] * a.0[c]
                }
            }
        }
        let mut a = smallest_eigenvector(cov);
        if a.dot(d) < 0.0 {
            a = a.mul(-1.0)
        }
        let helper = if a.0[0].abs() < 0.9 {
            V([1.0, 0.0, 0.0])
        } else {
            V([0.0, 1.0, 0.0])
        };
        let u = a.cross(helper).unit("cylinder basis")?;
        let v = a.cross(u);
        let xy: Vec<[f64; 2]> = pts.iter().map(|p| [p.dot(u), p.dot(v)]).collect();
        let mut uniq = HashSet::new();
        for p in &xy {
            uniq.insert([
                (p[0] * 1000.0).round() as i64,
                (p[1] * 1000.0).round() as i64,
            ]);
        }
        if uniq.len() < 12 {
            continue;
        }
        let mut mat = [[0.0; 4]; 3];
        for p in &xy {
            let row = [2.0 * p[0], 2.0 * p[1], 1.0];
            let rhs = p[0] * p[0] + p[1] * p[1];
            for r in 0..3 {
                for c in 0..3 {
                    mat[r][c] += row[r] * row[c]
                }
                mat[r][3] += row[r] * rhs
            }
        }
        let Some(sol) = linsolve3(mat) else { continue };
        let radius = (sol[2] + sol[0] * sol[0] + sol[1] * sol[1]).sqrt();
        if !radius.is_finite() || radius <= 0.0 {
            continue;
        }
        let rms = (xy
            .iter()
            .map(|p| ((p[0] - sol[0]).hypot(p[1] - sol[1]) - radius).powi(2))
            .sum::<f64>()
            / xy.len() as f64)
            .sqrt();
        if rms > 0.01 * radius {
            continue;
        }
        let mean = pts.iter().map(|p| p.dot(a)).sum::<f64>() / pts.len() as f64;
        let point = u.mul(sol[0]).add(v.mul(sol[1])).add(a.mul(mean));
        found.push(Cylinder {
            axis: a,
            point,
            points: pts,
        });
    }
    if found.is_empty() {
        return Err(format!(
            "{name}: no cylindrical face around axis {}",
            vector_repr(axis_input)
        ));
    }
    if found.len() > 1 {
        let Some(p) = near else {
            return Err(format!(
                "{name}: {} cylindrical faces around axis {} -- add \"near\": [x, y, z]",
                found.len(),
                vector_repr(axis_input)
            ));
        };
        let mut ds: Vec<(f64, usize)> = found
            .iter()
            .enumerate()
            .map(|(i, f)| {
                (
                    f.points
                        .iter()
                        .map(|x| x.sub(p).norm())
                        .fold(f64::INFINITY, f64::min),
                    i,
                )
            })
            .collect();
        ds.sort_by(|a, b| a.0.total_cmp(&b.0));
        if ds[1].0 - ds[0].0 < TIE_MM {
            return Err(format!(
                "{name}: two cylindrical faces equally near {}",
                near_input.map(vector_repr).unwrap_or_default()
            ));
        }
        return Ok(found.swap_remove(ds[0].1));
    }
    Ok(found.remove(0))
}
fn off_line(p: V, c: V, a: V) -> f64 {
    p.sub(c).cross(a).norm()
}
fn directed_deviation(source: &Mesh, target: &Mesh) -> Result<f64, String> {
    let target = QueryMesh::new(target).map_err(|error| error.to_string())?;
    let points = sample_surface_seed_zero(source, 1000);
    if points.is_empty() {
        return Err("cannot sample empty surface".into());
    }
    let mut worst = 0.0_f64;
    for point in points {
        let closest = target
            .closest_point(&QueryPose::IDENTITY, point, false, None)
            .map_err(|error| error.to_string())?
            .ok_or("no closest surface point")?;
        worst = worst.max(V::from(point).sub(V::from(closest.point)).norm());
    }
    Ok(worst)
}

fn check(
    rel: &Value,
    cache: &mut HashMap<String, Mesh>,
    pos: &Path,
    paths: Option<&[PathBuf]>,
) -> Result<(String, String, Vec<String>), String> {
    let typ = rel.get("type").and_then(Value::as_str).ok_or_else(|| {
        "unknown relation type None (coaxial, coplanar, parallel, perpendicular, symmetric)"
            .to_owned()
    })?;
    let parts = parse_parts(rel)?;
    let ma = mesh(&parts[0], pos, paths, cache)?;
    let mb = mesh(&parts[1], pos, paths, cache)?;
    let tag = format!("{typ} {} ~ {}", parts[0], parts[1]);
    let adeg = number(rel, "angle_deg", 0.5)?;
    if ["coplanar", "parallel", "perpendicular"].contains(&typ) {
        let ns = rel.get("normals");
        if typ == "coplanar"
            && ns
                .and_then(Value::as_array)
                .is_none_or(|a| a.len() != 2 || a[0].is_null() || a[1].is_null())
        {
            return Err(format!(
                "{tag}: coplanar needs \"normals\": [nA, nB] (which face of each part)"
            ));
        }
        let ns = match ns {
            None if typ != "coplanar" => vec![Value::Null, Value::Null],
            Some(v) => v
                .as_array()
                .filter(|a| a.len() == 2)
                .cloned()
                .ok_or_else(|| format!("{tag}: normals must be [nA, nB] (null = largest face)"))?,
            None => {
                return Err(format!(
                    "{tag}: normals must be [nA, nB] (null = largest face)"
                ));
            }
        };
        let na = if ns[0].is_null() {
            None
        } else {
            Some(vec3(&ns[0], "normal")?)
        };
        let nb = if ns[1].is_null() {
            None
        } else {
            Some(vec3(&ns[1], "normal")?)
        };
        let fa = pick_face(&ma, &parts[0], na)?;
        let fb = pick_face(&mb, &parts[1], nb)?;
        let ang = angle(fa.n, fb.n);
        if typ == "coplanar" {
            let tol = number(rel, "tol_mm", 0.05)?;
            let off =
                fb.c.sub(fa.c)
                    .dot(fa.n)
                    .abs()
                    .max(fa.c.sub(fb.c).dot(fb.n).abs());
            let head = format!(
                "angle {ang:.2} deg, offset {off:.3} mm (tol {} deg, {} mm)",
                fmt(adeg),
                fmt(tol)
            );
            let mut out = Vec::new();
            if ang > adeg {
                out.push(format!("faces {ang:.2} deg apart > {} -- Hint: one part is tilted; fix its rotate() in assembly.scad",fmt(adeg)))
            }
            if off > tol {
                out.push(format!("offset {off:.3} > {} mm -- the faces are not flush -- Hint: move {} {:.3} mm along the normal or change the seat depth (pocket, lid thickness) so they meet",fmt(tol),parts[1],off))
            }
            return Ok((tag, head, out));
        }
        let dev = if typ == "parallel" { ang } else { 90.0 - ang };
        let head = format!("angle {ang:.2} deg (tol {} deg)", fmt(adeg));
        let out = if dev > adeg {
            vec![format!(
                "{dev:.2} deg off {typ} -- Hint: square the part's rotate() in assembly.scad, or pick the intended faces with \"normals\" if the largest face is the wrong one"
            )]
        } else {
            Vec::new()
        };
        return Ok((tag, head, out));
    }
    if typ == "coaxial" {
        let ax = rel.get("axis").ok_or_else(|| {
            format!("{tag}: coaxial needs \"axis\": [x, y, z] (nominal direction of the bore/peg)")
        })?;
        let near = rel.get("near");
        let ca = cylinder_features(&ma, &parts[0], ax, near)?;
        let cb = cylinder_features(&mb, &parts[1], ax, near)?;
        let tol = number(rel, "offset_mm", 0.05)?;
        let ang = angle(ca.axis, cb.axis);
        let off = off_line(cb.point, ca.point, ca.axis).max(off_line(ca.point, cb.point, cb.axis));
        let head = format!(
            "angle {ang:.2} deg, offset {off:.3} mm (tol {} deg, {} mm)",
            fmt(adeg),
            fmt(tol)
        );
        let mut out = Vec::new();
        if ang > adeg {
            out.push(format!(
                "axes {ang:.2} deg apart > {} -- Hint: the bore or peg is tilted; fix its rotate()",
                fmt(adeg)
            ))
        }
        if off > tol {
            out.push(format!("axes {off:.3} mm apart > {} -- Hint: move {} onto the axis of {} (same translate() source for both, e.g. one shared position in params.scad)",fmt(tol),parts[1],parts[0]))
        }
        return Ok((tag, head, out));
    }
    if typ == "symmetric" {
        let missing = format!(
            "{tag}: symmetric needs \"plane\": {{\"point\": [x,y,z], \"normal\": [x,y,z]}}"
        );
        let pl = rel
            .get("plane")
            .and_then(Value::as_object)
            .ok_or_else(|| missing.clone())?;
        let p = vec3(
            pl.get("point").ok_or_else(|| missing.clone())?,
            "plane point",
        )?;
        let n = vec3(
            pl.get("normal").ok_or_else(|| missing.clone())?,
            "plane normal",
        )?
        .unit("plane normal")?;
        let mut mir = ma.clone();
        for v in &mut mir.vertices {
            let x = V::from(*v);
            *v = x.sub(n.mul(2.0 * x.sub(p).dot(n))).0;
        }
        let dev = directed_deviation(&mir, &mb)?.max(directed_deviation(&mb, &mir)?);
        let tol = number(rel, "tol_mm", 0.05)?;
        let head = format!("deviation {dev:.3} mm (tol {} mm)", fmt(tol));
        let out = if dev > tol {
            vec![format!(
                "{} is not {} mirrored (worst point {dev:.3} mm off) -- Hint: make {} with mirror() of {} about the declared plane, not a copy or a translate()",
                parts[1], parts[0], parts[1], parts[0]
            )]
        } else {
            Vec::new()
        };
        return Ok((tag, head, out));
    }
    Err(format!(
        "unknown relation type {typ:?} (coaxial, coplanar, parallel, perpendicular, symmetric)"
    ))
}

pub fn run(project_dir: &Path, relations_path: &Path) -> Outcome {
    run_positioned(project_dir, relations_path, None)
}

pub(crate) fn run_positioned(
    project_dir: &Path,
    relations_path: &Path,
    paths: Option<&[PathBuf]>,
) -> Outcome {
    let path = if relations_path.is_absolute() {
        relations_path.to_owned()
    } else {
        project_dir.join(relations_path)
    };
    if !path.is_file() {
        return Outcome::new(
            Verdict::NotApplicable("none".into()),
            vec!["SKIP relations: no relations.json (no relation between parts declared)".into()],
        );
    }
    let text = match fs::read_to_string(&path) {
        Ok(t) => t,
        Err(e) => return usage(format!("ERROR: {}: {e}", path.display())),
    };
    let root: Value = match serde_json::from_str(&text) {
        Ok(v) => v,
        Err(e) => return usage(format!("ERROR: {}: {e}", path.display())),
    };
    let empty = Vec::new();
    let relations = root
        .get("relations")
        .filter(|value| !value.is_null())
        .unwrap_or(&Value::Null);
    let rels = if relations.is_null() && root.is_object() {
        &empty
    } else if let Some(rels) = relations.as_array() {
        rels
    } else {
        return usage(format!(
            "ERROR: {}: relations must be an array",
            path.display()
        ));
    };
    if rels.is_empty() {
        return Outcome::new(
            Verdict::NotApplicable("none".into()),
            vec!["SKIP relations: relations.json declares no relations".into()],
        );
    }
    if paths.is_some_and(<[PathBuf]>::is_empty) {
        return Outcome::new(
            Verdict::Degraded("positioned meshes".into()),
            vec!["INCONCLUSIVE relations: this run produced no positioned STLs".into()],
        );
    }
    let pos = project_dir.join("build").join("positioned");
    let mut cache = HashMap::new();
    let mut lines = Vec::new();
    let mut failures = 0;
    for rel in rels {
        match check(rel, &mut cache, &pos, paths) {
            Ok((tag, head, out)) => {
                lines.push(format!(
                    "{} {tag}: {head}",
                    if out.is_empty() { "OK  " } else { "FAIL" }
                ));
                for s in &out {
                    lines.push(format!("       {s}"))
                }
                failures += usize::from(!out.is_empty())
            }
            Err(e) => {
                let error = format!("ERROR: {}: {e}", path.display());
                return Outcome::new(Verdict::Usage(error.clone()), lines).with_stderr(vec![error]);
            }
        }
    }
    lines.push(format!(
        "RELATIONS: {} relation(s), {failures} failure(s)",
        rels.len()
    ));
    Outcome::new(
        if failures == 0 {
            Verdict::Pass
        } else {
            Verdict::Fail
        },
        lines,
    )
}
