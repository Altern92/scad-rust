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
        if !self.root.bounds.contains(point) {
            return false;
        }
        let (estimate, error) = self.root.approximate(&self.triangles, point);
        let absolute = estimate.abs();
        if absolute - error > TAU + 1e-12 {
            true
        } else if absolute + error < TAU - 1e-12 {
            false
        } else {
            self.winding_number(point).abs() > 0.5
        }
    }
}
