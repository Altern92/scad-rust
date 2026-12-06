use crate::{Mesh, Point};
use std::f64::consts::{PI, TAU};

type Triangle = [Point; 3];

#[derive(Clone, Copy)]
struct Bounds {
    low: Point,
    high: Point,
}

impl Bounds {
    fn new(point: Point) -> Self {
        Self {
            low: point,
            high: point,
        }
    }

    fn add(&mut self, point: Point) {
        for (axis, value) in point.into_iter().enumerate() {
            self.low[axis] = self.low[axis].min(value);
            self.high[axis] = self.high[axis].max(value);
        }
    }

    fn contains(self, point: Point) -> bool {
        (0..3).all(|axis| (self.low[axis]..=self.high[axis]).contains(&point[axis]))
    }
}

fn difference(a: Point, b: Point) -> Point {
    std::array::from_fn(|i| a[i] - b[i])
}

fn dot(a: Point, b: Point) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn cross(a: Point, b: Point) -> Point {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn length(vector: Point) -> f64 {
    dot(vector, vector).sqrt()
}

fn solid_angle([a, b, c]: Triangle, point: Point) -> f64 {
    let [a, b, c] = [a, b, c].map(|vertex| difference(vertex, point));
    let [la, lb, lc] = [a, b, c].map(length);
    let denominator = la * lb * lc + dot(a, b) * lc + dot(b, c) * la + dot(c, a) * lb;
    2.0 * dot(a, cross(b, c)).atan2(denominator)
}

fn on_triangle([a, b, c]: Triangle, point: Point) -> bool {
    use robust::{Coord, Coord3D};
    if robust::orient3d(
        Coord3D {
            x: a[0],
            y: a[1],
            z: a[2],
        },
        Coord3D {
            x: b[0],
            y: b[1],
            z: b[2],
        },
        Coord3D {
            x: c[0],
            y: c[1],
            z: c[2],
        },
        Coord3D {
            x: point[0],
            y: point[1],
            z: point[2],
        },
    ) != 0.0
    {
        return false;
    }
    let normal = cross(difference(b, a), difference(c, a));
    let drop = (0..3)
        .max_by(|&i, &j| normal[i].abs().total_cmp(&normal[j].abs()))
        .unwrap_or(0);
    let project = |p: Point| match drop {
        0 => Coord { x: p[1], y: p[2] },
        1 => Coord { x: p[0], y: p[2] },
        _ => Coord { x: p[0], y: p[1] },
    };
    let (a, b, c, p) = (project(a), project(b), project(c), project(point));
    let signs = [
        robust::orient2d(a, b, p),
        robust::orient2d(b, c, p),
        robust::orient2d(c, a, p),
    ];
    signs.iter().all(|s| *s >= 0.0) || signs.iter().all(|s| *s <= 0.0)
}

struct Node {
    bounds: Bounds,
    center: Point,
    radius: f64,
    oriented_area: Point,
    area: f64,
    range: std::ops::Range<usize>,
    children: Option<[Box<Node>; 2]>,
}

impl Node {
    fn has_boundary_point(&self, triangles: &[Triangle], point: Point) -> bool {
        if !self.bounds.contains(point) {
            return false;
        }
        if let Some([left, right]) = &self.children {
            left.has_boundary_point(triangles, point) || right.has_boundary_point(triangles, point)
        } else {
            triangles[self.range.clone()]
                .iter()
                .any(|&triangle| on_triangle(triangle, point))
        }
    }
}

/// Location of a point relative to a closed triangle surface.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PointClassification {
    Inside,
    Outside,
    OnBoundary,
}

impl Node {
    fn build(triangles: &mut [Triangle], start: usize) -> Self {
        let mut bounds = Bounds::new(triangles[0][0]);
        let mut oriented_area = [0.0; 3];
        let mut area = 0.0;
        for triangle in &*triangles {
            for &point in triangle {
                bounds.add(point);
            }
            let [a, b, c] = *triangle;
            let normal = cross(difference(b, a), difference(c, a)).map(|value| value * 0.5);
            area += length(normal);
            for axis in 0..3 {
                oriented_area[axis] += normal[axis];
            }
        }
        let center: Point =
            std::array::from_fn(|axis| bounds.low[axis].midpoint(bounds.high[axis]));
        let radius = length(difference(bounds.high, bounds.low)) * 0.5;
        let range = start..start + triangles.len();
        let children = if triangles.len() > 8 {
            let extents = difference(bounds.high, bounds.low);
            let axis = (0..3)
                .max_by(|&a, &b| extents[a].total_cmp(&extents[b]))
                .unwrap_or(0);
            let midpoint = triangles.len() / 2;
            triangles.select_nth_unstable_by(midpoint, |a, b| {
                let center_sum =
                    |values: &Triangle| values[0][axis] + values[1][axis] + values[2][axis];
                center_sum(a).total_cmp(&center_sum(b))
            });
            let (left, right) = triangles.split_at_mut(midpoint);
            Some([
                Box::new(Self::build(left, start)),
                Box::new(Self::build(right, start + midpoint)),
            ])
        } else {
            None
        };
        Self {
            bounds,
            center,
            radius,
            oriented_area,
            area,
            range,
            children,
        }
    }

    fn approximate(&self, triangles: &[Triangle], point: Point) -> (f64, f64) {
        let Some([left, right]) = &self.children else {
            let exact = triangles[self.range.clone()]
                .iter()
                .map(|&triangle| solid_angle(triangle, point))
                .sum();
            return (exact, 0.0);
        };
        let direction = difference(self.center, point);
        let distance = length(direction);
        if distance > 4.0 * self.radius && distance > 0.0 {
            let estimate = dot(self.oriented_area, direction) / distance.powi(3);
            // Bound the dipole error over a sphere that contains this node:
            // the norm of the derivative of x / |x|^3 is at most 2 / |x|^3.
            let error = 2.0 * self.area * self.radius / (distance - self.radius).powi(3);
            (estimate, error)
        } else {
            let (a, e) = left.approximate(triangles, point);
            let (b, f) = right.approximate(triangles, point);
            (a + b, e + f)
        }
    }
}

/// Spatial index for repeated generalized-winding queries on a triangle mesh.
pub struct Containment {
    triangles: Vec<Triangle>,
    root: Node,
}

impl Containment {
    pub fn new(mesh: &Mesh) -> Option<Self> {
        let mut triangles: Vec<_> = mesh
            .faces
            .iter()
            .map(|face| face.map(|index| mesh.vertices[index as usize]))
            .collect();
        if triangles.is_empty() {
            return None;
        }
        let root = Node::build(&mut triangles, 0);
        Some(Self { triangles, root })
    }

    /// Exact signed winding. This is undefined at points on the surface.
    pub fn winding_number(&self, point: Point) -> f64 {
        self.triangles
            .iter()
            .map(|&triangle| solid_angle(triangle, point))
            .sum::<f64>()
            / (4.0 * PI)
    }

    /// Classify points against a closed surface. Refine to exact angles when
    /// the BVH error interval crosses the winding threshold.
    pub fn contains(&self, point: Point) -> bool {
        self.classify(point) != PointClassification::Outside
    }

    /// Classify a point, distinguishing the surface from the enclosed volume.
    pub fn classify(&self, point: Point) -> PointClassification {
        if !self.root.bounds.contains(point) {
            return PointClassification::Outside;
        }
        if self.root.has_boundary_point(&self.triangles, point) {
            return PointClassification::OnBoundary;
        }
        let (estimate, error) = self.root.approximate(&self.triangles, point);
        let absolute = estimate.abs();
        if absolute - error > TAU + 1e-12 {
            PointClassification::Inside
        } else if absolute + error < TAU - 1e-12 {
            PointClassification::Outside
        } else {
            if self.winding_number(point).abs() > 0.5 {
                PointClassification::Inside
            } else {
                PointClassification::Outside
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cube_boundary_classifies_face_edge_and_vertex() {
        let mesh = Mesh {
            vertices: vec![
                [0., 0., 0.],
                [1., 0., 0.],
                [1., 1., 0.],
                [0., 1., 0.],
                [0., 0., 1.],
                [1., 0., 1.],
                [1., 1., 1.],
                [0., 1., 1.],
            ],
            faces: vec![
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
            ],
        };
        let c = Containment::new(&mesh).unwrap();
        for point in [[0.5, 0.5, 0.0], [0.5, 0.0, 0.0], [0.0, 0.0, 0.0]] {
            assert_eq!(c.classify(point), PointClassification::OnBoundary);
        }
        assert_eq!(c.classify([0.5, 0.5, 1e-12]), PointClassification::Inside);
        assert_eq!(c.classify([0.5, 0.5, -1e-12]), PointClassification::Outside);
    }
}
