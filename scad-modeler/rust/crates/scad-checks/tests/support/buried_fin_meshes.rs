//! Closed meshes for the buried-fin depth tests (job 221, audit fable-03 finding F-04), built here
//! instead of rendered so the tests run without OpenSCAD.
//!
//! The audit fixtures (`fable-03-repro/fe`), copied verbatim:
//! - `block.scad`:  `cube([20,20,20]);`
//! - `fin.scad`:    `translate([20,0,0]) cube([10,20,20]); translate([8,9.8,2]) cube([12,0.4,16]);`
//! - `slab04.scad`: `translate([19.6,0,0]) cube([20,20,20]);`
//! - `slab.scad`:   `translate([17,0,0]) cube([20,20,20]);`
//!
//! The audit has no fixture for a cylindrical press-fit pin; `bored_block` and `pin` build one: a
//! 32-facet hole and a 32-facet pin in phase, so the overlap is a thin ring that is long along x.

use scad_mesh::Mesh;

pub type P = [f64; 3];

/// One planar convex polygon (vertices in cyclic order) and a vector pointing out of the solid.
pub type Polygon = (Vec<P>, P);

/// Facets of the pin and of the hole (OpenSCAD `$fn = 32`).
pub const SEGMENTS: u32 = 32;

fn vertex(vertices: &mut Vec<P>, p: P) -> u32 {
    let bits = p.map(f64::to_bits);
    let at = if let Some(at) = vertices.iter().position(|q| q.map(f64::to_bits) == bits) {
        at
    } else {
        vertices.push(p);
        vertices.len() - 1
    };
    u32::try_from(at).unwrap()
}

fn sub(a: P, b: P) -> P {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn cross(a: P, b: P) -> P {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn dot(a: P, b: P) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

/// Fan-triangulates every polygon and winds each triangle so its normal points along the polygon's
/// outward vector. Shared corners are welded by exact coordinate, so the polygons must meet
/// edge to edge (no T-junctions) for the result to be watertight.
pub fn solid(polygons: &[Polygon]) -> Mesh {
    let mut vertices = Vec::new();
    let mut faces = Vec::new();
    for (points, outward) in polygons {
        for k in 1..points.len() - 1 {
            let (a, mut b, mut c) = (points[0], points[k], points[k + 1]);
            if dot(cross(sub(b, a), sub(c, a)), *outward) < 0.0 {
                std::mem::swap(&mut b, &mut c);
            }
            faces.push([
                vertex(&mut vertices, a),
                vertex(&mut vertices, b),
                vertex(&mut vertices, c),
            ]);
        }
    }
    Mesh { vertices, faces }
}

/// The faces of the box `lo..hi`; `skip_low_x` leaves out the face at x = `lo[0]`.
fn box_polygons(lo: P, hi: P, skip_low_x: bool) -> Vec<Polygon> {
    let [x0, y0, z0] = lo;
    let [x1, y1, z1] = hi;
    let mut faces = vec![
        (
            vec![[x1, y0, z0], [x1, y1, z0], [x1, y1, z1], [x1, y0, z1]],
            [1.0, 0.0, 0.0],
        ),
        (
            vec![[x0, y0, z0], [x1, y0, z0], [x1, y0, z1], [x0, y0, z1]],
            [0.0, -1.0, 0.0],
        ),
        (
            vec![[x0, y1, z0], [x1, y1, z0], [x1, y1, z1], [x0, y1, z1]],
            [0.0, 1.0, 0.0],
        ),
        (
            vec![[x0, y0, z0], [x1, y0, z0], [x1, y1, z0], [x0, y1, z0]],
            [0.0, 0.0, -1.0],
        ),
        (
            vec![[x0, y0, z1], [x1, y0, z1], [x1, y1, z1], [x0, y1, z1]],
            [0.0, 0.0, 1.0],
        ),
    ];
    if !skip_low_x {
        faces.push((
            vec![[x0, y0, z0], [x0, y1, z0], [x0, y1, z1], [x0, y0, z1]],
            [-1.0, 0.0, 0.0],
        ));
    }
    faces
}

/// `translate(lo) cube(hi - lo);`
pub fn cuboid(lo: P, hi: P) -> Mesh {
    solid(&box_polygons(lo, hi, false))
}

/// `fin.scad` as one closed solid, with the fin spanning `fin_y0..fin_y1` in y:
/// `translate([20,0,0]) cube([10,20,20]); translate([8,fin_y0,2]) cube([12,fin_y1-fin_y0,16]);`
/// The face of the base at x = 20 is a square ring around the fin root.
pub fn fin_part(fin_y0: f64, fin_y1: f64) -> Mesh {
    let (z0, z1, root, tip) = (2.0, 18.0, 20.0, 8.0);
    let mut polygons = box_polygons([20.0, 0.0, 0.0], [30.0, 20.0, 20.0], true);
    let outer = [[0.0, 0.0], [20.0, 0.0], [20.0, 20.0], [0.0, 20.0]];
    let inner = [[fin_y0, z0], [fin_y1, z0], [fin_y1, z1], [fin_y0, z1]];
    let at = |x: f64, [y, z]: [f64; 2]| [x, y, z];
    // outward normals of the fin sides inner[i] -> inner[i + 1]
    let sides = [
        [0.0, 0.0, -1.0],
        [0.0, 1.0, 0.0],
        [0.0, 0.0, 1.0],
        [0.0, -1.0, 0.0],
    ];
    for (i, side) in sides.into_iter().enumerate() {
        let j = (i + 1) % 4;
        polygons.push((
            vec![
                at(root, outer[i]),
                at(root, outer[j]),
                at(root, inner[j]),
                at(root, inner[i]),
            ],
            [-1.0, 0.0, 0.0],
        ));
        polygons.push((
            vec![
                at(root, inner[i]),
                at(root, inner[j]),
                at(tip, inner[j]),
                at(tip, inner[i]),
            ],
            side,
        ));
    }
    polygons.push((
        inner.iter().map(|&p| at(tip, p)).collect(),
        [-1.0, 0.0, 0.0],
    ));
    solid(&polygons)
}

fn angles() -> impl Iterator<Item = (f64, f64)> {
    (0..SEGMENTS).map(|i| {
        let angle = std::f64::consts::TAU * f64::from(i) / f64::from(SEGMENTS);
        (angle.cos(), angle.sin())
    })
}

/// Regular polygon of circumradius `radius` around (y, z) = (10, 10).
fn circle(radius: f64) -> Vec<[f64; 2]> {
    angles()
        .map(|(c, s)| [10.0 + radius * c, 10.0 + radius * s])
        .collect()
}

/// The boundary of the square (y, z) in [0, 20]^2, one point on each ray of `circle`; corners
/// (rays at 45 deg) land exactly on 0 or 20.
fn square() -> Vec<[f64; 2]> {
    let snap = |v: f64| {
        if v.abs() < 1e-9 {
            0.0
        } else if (v - 20.0).abs() < 1e-9 {
            20.0
        } else {
            v
        }
    };
    angles()
        .map(|(c, s)| {
            let m = c.abs().max(s.abs());
            [snap(10.0 + 10.0 * c / m), snap(10.0 + 10.0 * s / m)]
        })
        .collect()
}

/// Closed prism along x from `x0` to `x1` over the loop `outer` in (y, z), with an optional
/// hole loop of the same length whose points lie on the same rays.
fn prism_x(outer: &[[f64; 2]], hole: Option<&[[f64; 2]]>, x0: f64, x1: f64) -> Mesh {
    let at = |x: f64, [y, z]: [f64; 2]| [x, y, z];
    let radial = |a: [f64; 2], b: [f64; 2], sign: f64| {
        [
            0.0,
            sign * ((a[0] + b[0]) / 2.0 - 10.0),
            sign * ((a[1] + b[1]) / 2.0 - 10.0),
        ]
    };
    let n = outer.len();
    let mut polygons = Vec::new();
    for (i, &a) in outer.iter().enumerate() {
        let b = outer[(i + 1) % n];
        polygons.push((
            vec![at(x0, a), at(x0, b), at(x1, b), at(x1, a)],
            radial(a, b, 1.0),
        ));
    }
    if let Some(hole) = hole {
        for (i, (&a, &ha)) in outer.iter().zip(hole).enumerate() {
            let (b, hb) = (outer[(i + 1) % n], hole[(i + 1) % n]);
            polygons.push((
                vec![at(x0, ha), at(x0, hb), at(x1, hb), at(x1, ha)],
                radial(ha, hb, -1.0),
            ));
            for (x, normal) in [(x0, -1.0), (x1, 1.0)] {
                polygons.push((
                    vec![at(x, a), at(x, b), at(x, hb), at(x, ha)],
                    [normal, 0.0, 0.0],
                ));
            }
        }
    } else {
        for (x, normal) in [(x0, -1.0), (x1, 1.0)] {
            polygons.push((
                outer.iter().map(|&p| at(x, p)).collect(),
                [normal, 0.0, 0.0],
            ));
        }
    }
    solid(&polygons)
}

/// `difference() { cube([20,20,20]); translate([0,10,10]) rotate([0,90,0]) cylinder(r=hole_radius, h=20, $fn=32); }`
pub fn bored_block(hole_radius: f64) -> Mesh {
    prism_x(&square(), Some(&circle(hole_radius)), 0.0, 20.0)
}

/// `translate([-5,10,10]) rotate([0,90,0]) cylinder(r=radius, h=30, $fn=32);` in phase with the hole,
/// sticking out 5 mm on both sides of the bored block.
pub fn pin(radius: f64) -> Mesh {
    prism_x(&circle(radius), None, -5.0, 25.0)
}
