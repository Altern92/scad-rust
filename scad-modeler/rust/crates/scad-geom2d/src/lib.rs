//! Plane geometry used by native CAD checkers.

pub type Point = [f64; 2];

#[derive(Clone, Debug)]
pub struct Ring {
    vertices: Vec<Point>,
    origin: Point,
    doubled_area: f64,
}

fn subtract(a: Point, b: Point) -> Point {
    [a[0] - b[0], a[1] - b[1]]
}

fn cross(a: Point, b: Point) -> f64 {
    a[0] * b[1] - a[1] * b[0]
}

impl Ring {
    pub fn new(mut vertices: Vec<Point>) -> Option<Self> {
        if vertices.first() == vertices.last() {
            vertices.pop();
        }
        if vertices.len() < 3 {
            return None;
        }
        let origin = vertices[0];
        let mut ring = Self {
            vertices,
            origin,
            doubled_area: 0.0,
        };
        ring.doubled_area = ring
            .edges()
            .map(|(a, b)| cross(subtract(a, origin), subtract(b, origin)))
            .sum();
        (ring.doubled_area.is_finite() && ring.doubled_area != 0.0).then_some(ring)
    }

    fn edges(&self) -> impl Iterator<Item = (Point, Point)> + '_ {
        self.vertices
            .iter()
            .copied()
            .zip(self.vertices.iter().copied().cycle().skip(1))
    }

    pub fn area(&self) -> f64 {
        self.doubled_area.abs() * 0.5
    }

    pub fn centroid(&self) -> Point {
        let mut weighted = [0.0; 2];
        for (a, b) in self.edges() {
            let a = subtract(a, self.origin);
            let b = subtract(b, self.origin);
            let oriented = cross(a, b);
            for axis in 0..2 {
                weighted[axis] += (a[axis] + b[axis]) * oriented;
            }
        }
        std::array::from_fn(|axis| self.origin[axis] + weighted[axis] / (3.0 * self.doubled_area))
    }

    #[allow(clippy::float_cmp)]
    pub fn contains(&self, point: Point) -> bool {
        let mut inside = false;
        for (a, b) in self.edges() {
            let edge = subtract(b, a);
            let offset = subtract(point, a);
            if a != b
                && cross(edge, offset) == 0.0
                && (0..2).all(|axis| {
                    (a[axis].min(b[axis])..=a[axis].max(b[axis])).contains(&point[axis])
                })
            {
                return false;
            }
            if (a[1] > point[1]) != (b[1] > point[1]) {
                let x = a[0] + (point[1] - a[1]) * edge[0] / edge[1];
                if x > point[0] {
                    inside = !inside;
                }
            }
        }
        inside
    }

    /// Pick a point on a scan line strictly between consecutive vertex levels.
    pub fn interior_point(&self) -> Option<Point> {
        let center = self.centroid();
        if self.contains(center) {
            return Some(center);
        }
        let mut levels: Vec<_> = self.vertices.iter().map(|point| point[1]).collect();
        levels.sort_by(f64::total_cmp);
        levels.dedup();
        let interval = levels
            .windows(2)
            .max_by(|a, b| (a[1] - a[0]).total_cmp(&(b[1] - b[0])))?;
        let y = interval[0].midpoint(interval[1]);
        let mut intersections: Vec<_> = self
            .edges()
            .filter(|(a, b)| (a[1] > y) != (b[1] > y))
            .map(|(a, b)| a[0] + (y - a[1]) * (b[0] - a[0]) / (b[1] - a[1]))
            .collect();
        intersections.sort_by(f64::total_cmp);
        intersections
            .as_chunks::<2>()
            .0
            .iter()
            .max_by(|a, b| (a[1] - a[0]).total_cmp(&(b[1] - b[0])))
            .map(|chord| [chord[0].midpoint(chord[1]), y])
    }

    pub fn edge_distance(&self, point: Point) -> f64 {
        self.edges()
            .map(|(a, b)| {
                let edge = subtract(b, a);
                let offset = subtract(point, a);
                let denominator = edge[0] * edge[0] + edge[1] * edge[1];
                let u = if denominator == 0.0 {
                    0.0
                } else {
                    ((offset[0] * edge[0] + offset[1] * edge[1]) / denominator).clamp(0.0, 1.0)
                };
                (offset[0] - u * edge[0]).hypot(offset[1] - u * edge[1])
            })
            .fold(f64::INFINITY, f64::min)
    }

    pub fn farthest_vertex_distance(&self, point: Point) -> f64 {
        self.vertices
            .iter()
            .map(|vertex| (vertex[0] - point[0]).hypot(vertex[1] - point[1]))
            .fold(0.0, f64::max)
    }
}
