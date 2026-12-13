//! Independent STL facts for bench/external (standalone, Rust standard library only).
//!
//! Usage: `rustc -O mesh_facts.rs -o mesh_facts && ./mesh_facts FILE.stl [--weld EPS]`
//! Vertices are welded by exact coordinates, or snapped to a grid with `--weld EPS`.
#![allow(dead_code, clippy::cast_possible_truncation, clippy::float_cmp)]
#![allow(clippy::manual_range_contains)]
use std::{collections::HashMap, convert::TryInto, env, fs, process};

type Point = [f64; 3];
type Triangle = [Point; 3];

fn u32le(bytes: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(bytes[at..at + 4].try_into().expect("four bytes"))
}
fn f32le(bytes: &[u8], at: usize) -> f64 {
    f32::from_bits(u32le(bytes, at)) as f64
}
fn triangles(data: &[u8]) -> Result<Vec<Triangle>, String> {
    if data.len() >= 84 {
        let count = u32le(data, 80) as usize;
        if 84usize.checked_add(50usize.saturating_mul(count)) == Some(data.len()) {
            return Ok((0..count)
                .map(|i| {
                    let base = 84 + 50 * i + 12;
                    std::array::from_fn(|v| {
                        std::array::from_fn(|axis| f32le(data, base + (v * 3 + axis) * 4))
                    })
                })
                .collect());
        }
    }
    let text = String::from_utf8_lossy(data);
    let mut points = Vec::new();
    let mut out = Vec::new();
    for line in text.lines() {
        let mut words = line.split_whitespace();
        if words.next() == Some("vertex") {
            let mut p = [0.0; 3];
            for c in &mut p {
                *c = words
                    .next()
                    .ok_or("malformed STL vertex")?
                    .parse()
                    .map_err(|_| "malformed STL coordinate")?;
            }
            points.push(p);
            if points.len() == 3 {
                out.push([points[0], points[1], points[2]]);
                points.clear();
            }
        }
    }
    Ok(out)
}
fn key(point: Point, weld: f64) -> [i64; 3] {
    std::array::from_fn(|i| {
        if weld > 0.0 {
            (point[i] / weld).round_ties_even() as i64
        } else {
            // Canonicalize signed zero, which compares equal in Python tuple keys.
            if point[i] == 0.0 {
                0
            } else {
                point[i].to_bits() as i64
            }
        }
    })
}
fn py_g(value: f64) -> String {
    if value == 0.0 {
        return "0".into();
    }
    let scientific = format!("{value:.5e}");
    let (mantissa, exponent) = scientific.split_once('e').expect("scientific format");
    let exponent: i32 = exponent.parse().expect("scientific exponent");
    if exponent < -4 || exponent >= 6 {
        let mantissa = mantissa.trim_end_matches('0').trim_end_matches('.');
        format!(
            "{mantissa}e{}{exponent:02}",
            if exponent >= 0 { "+" } else { "" }
        )
    } else {
        let decimals = usize::try_from((5 - exponent).max(0)).unwrap_or(0);
        format!("{value:.decimals$}")
            .trim_end_matches('0')
            .trim_end_matches('.')
            .to_string()
    }
}
fn facts(data: &[u8], weld: f64) -> Result<String, String> {
    let tris = triangles(data)?;
    let mut ids = HashMap::new();
    let mut face_ids = Vec::with_capacity(tris.len());
    let mut lo = [f64::INFINITY; 3];
    let mut hi = [f64::NEG_INFINITY; 3];
    for tri in &tris {
        let ids3 = tri.map(|p| {
            for i in 0..3 {
                lo[i] = lo[i].min(p[i]);
                hi[i] = hi[i].max(p[i]);
            }
            let k = key(p, weld);
            let next = ids.len();
            *ids.entry(k).or_insert(next)
        });
        face_ids.push(ids3);
    }
    let mut directed: HashMap<(usize, usize), usize> = HashMap::new();
    let mut undirected: HashMap<(usize, usize), usize> = HashMap::new();
    let mut degenerate = 0;
    for (face, tri) in face_ids.iter().zip(&tris) {
        let [a, b, c] = *tri;
        let u = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
        let w = [c[0] - a[0], c[1] - a[1], c[2] - a[2]];
        let cross = [
            u[1] * w[2] - u[2] * w[1],
            u[2] * w[0] - u[0] * w[2],
            u[0] * w[1] - u[1] * w[0],
        ];
        if face[0] == face[1] || face[1] == face[2] || face[2] == face[0] || cross == [0.0; 3] {
            degenerate += 1;
        }
        for (s, e) in [(face[0], face[1]), (face[1], face[2]), (face[2], face[0])] {
            if s != e {
                *directed.entry((s, e)).or_default() += 1;
                *undirected.entry((s.min(e), s.max(e))).or_default() += 1;
            }
        }
    }
    let boundary = undirected.values().filter(|&&n| n == 1).count();
    let nonmanifold = undirected.values().filter(|&&n| n > 2).count();
    let misoriented = undirected
        .iter()
        .filter(|(edge, n)| **n == 2 && directed.get(edge).copied().unwrap_or(0) != 1)
        .count();
    let dims = (0..3)
        .map(|i| py_g(hi[i] - lo[i]))
        .collect::<Vec<_>>()
        .join(",");
    Ok(format!(
        "bbox={dims} faces={} boundary_edges={boundary} nonmanifold_edges={nonmanifold} misoriented_edges={misoriented} degenerate_faces={degenerate} closed={} oriented={}",
        tris.len(),
        usize::from(boundary == 0 && nonmanifold == 0),
        usize::from(misoriented == 0)
    ))
}
fn main() {
    let mut args = env::args().skip(1).collect::<Vec<_>>();
    let mut weld = 0.0;
    if let Some(i) = args.iter().position(|a| a == "--weld") {
        if i + 1 >= args.len() {
            eprintln!("usage: mesh_facts FILE.stl [--weld EPS]");
            process::exit(1);
        }
        weld = args[i + 1].parse().unwrap_or(f64::NAN);
        args.drain(i..=i + 1);
    }
    if args.len() != 1 || !weld.is_finite() || weld < 0.0 {
        eprintln!("usage: mesh_facts FILE.stl [--weld EPS]");
        process::exit(1);
    }
    match fs::read(&args[0])
        .map_err(|e| e.to_string())
        .and_then(|b| facts(&b, weld))
    {
        Ok(result) => println!("{result}"),
        Err(error) => {
            eprintln!("{error}");
            process::exit(1);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn ascii_open_triangle_reports_the_independent_facts() {
        let input = b"solid x\n facet normal 0 0 1\n  outer loop\n   vertex 0 0 0\n   vertex 1 0 0\n   vertex 0 1 0\n  endloop\n endfacet\nendsolid x\n";
        assert_eq!(
            facts(input, 0.0).unwrap(),
            "bbox=1,1,0 faces=1 boundary_edges=3 nonmanifold_edges=0 misoriented_edges=0 degenerate_faces=0 closed=0 oriented=1"
        );
        assert!(facts(input, -1.0).is_ok()); // weld policy is validated by CLI
    }
    #[test]
    fn binary_open_triangle_reports_the_same_facts() {
        let mut input = vec![0_u8; 134];
        input[80..84].copy_from_slice(&1_u32.to_le_bytes());
        for (i, value) in [0_f32, 0., 1., 0., 0., 0., 1., 0., 0., 0., 1., 0.]
            .into_iter()
            .enumerate()
        {
            let at = 84 + 4 * i;
            input[at..at + 4].copy_from_slice(&value.to_le_bytes());
        }
        assert_eq!(
            facts(&input, 0.0).unwrap(),
            "bbox=1,1,0 faces=1 boundary_edges=3 nonmanifold_edges=0 misoriented_edges=0 degenerate_faces=0 closed=0 oriented=1"
        );
    }
    #[test]
    fn bad_weld_key_changes_topology() {
        let input = b"solid x\n facet normal 0 0 1\n  outer loop\n   vertex 0 0 0\n   vertex 1 0 0\n   vertex 0 1 0\n  endloop\n endfacet\nendsolid x\n";
        assert!(facts(input, 0.0).unwrap().contains("boundary_edges=3"));
        assert!(facts(input, 10.0).unwrap().contains("degenerate_faces=1"));
    }
}
