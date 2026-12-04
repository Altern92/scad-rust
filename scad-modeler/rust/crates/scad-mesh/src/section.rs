use crate::{Mesh, Point};
use std::collections::{BTreeSet, HashMap};

const PLANE_TOLERANCE: f64 = 1e-8;
const PATH_DECIMAL_SCALE: f64 = 100_000.0;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Section {
    /// Closed rings in 3D plane coordinates, with the first point repeated.
    pub closed: Vec<Vec<Point>>,
    pub open: Vec<Vec<Point>>,
}

fn side(distance: f64) -> i8 {
    if distance > PLANE_TOLERANCE {
        1
    } else if distance < -PLANE_TOLERANCE {
        -1
    } else {
        0
    }
}

fn intersection(points: [Point; 3], distances: [f64; 3]) -> Option<[Point; 2]> {
    let signs = distances.map(side);
    let mut output = Vec::with_capacity(2);
    if signs.contains(&1) && signs.contains(&-1) {
        for i in 0..3 {
            let j = (i + 1) % 3;
            if signs[i] == 0 {
                output.push(points[i]);
            } else if signs[i] * signs[j] == -1 {
                let t = distances[i] / (distances[i] - distances[j]);
                output.push(std::array::from_fn(|axis| {
                    points[i][axis] + t * (points[j][axis] - points[i][axis])
                }));
            }
        }
    } else if signs.contains(&1) {
        // Only the positive third vertex contributes an edge on the plane.
        output.extend((0..3).filter_map(|i| (signs[i] == 0).then_some(points[i])));
    }
    output.try_into().ok()
}

fn edge(a: usize, b: usize) -> [usize; 2] {
    [a.min(b), a.max(b)]
}

fn extract_path(
    start: usize,
    next: usize,
    remaining: &mut BTreeSet<[usize; 2]>,
    adjacent: &[Vec<usize>],
) -> Vec<usize> {
    let mut path = vec![start, next];
    remaining.remove(&edge(start, next));
    let mut current = next;
    while current != start && adjacent[current].len() == 2 {
        let Some(&next) = adjacent[current]
            .iter()
            .find(|&&neighbor| remaining.remove(&edge(current, neighbor)))
        else {
            break;
        };
        path.push(next);
        current = next;
    }
    path
}

#[allow(clippy::cast_possible_truncation)]
fn build_paths(segments: impl Iterator<Item = [Point; 2]>) -> Option<Section> {
    let mut vertices = Vec::new();
    let mut by_point = HashMap::new();
    let mut edges = BTreeSet::new();
    for segment in segments {
        let ids = segment.map(|point| {
            let key =
                point.map(|coordinate| (coordinate * PATH_DECIMAL_SCALE).round_ties_even() as i64);
            *by_point.entry(key).or_insert_with(|| {
                vertices.push(point);
                vertices.len() - 1
            })
        });
        if ids[0] != ids[1] {
            edges.insert(edge(ids[0], ids[1]));
        }
    }
    if edges.is_empty() {
        return None;
    }

    let mut adjacent = vec![Vec::new(); vertices.len()];
    for [a, b] in &edges {
        adjacent[*a].push(*b);
        adjacent[*b].push(*a);
    }
    let mut section = Section::default();
    let mut store_path = |path: Vec<usize>| {
        let points = path.iter().map(|&index| vertices[index]).collect();
        if path.first() == path.last() {
            section.closed.push(points);
        } else {
            section.open.push(points);
        }
    };
    // Endpoints and branches first, then any remaining isolated rings.
    for (index, neighbors) in adjacent.iter().enumerate() {
        if neighbors.len() == 2 {
            continue;
        }
        for &next in neighbors {
            if edges.contains(&edge(index, next)) {
                store_path(extract_path(index, next, &mut edges, &adjacent));
            }
        }
    }
    while let Some(&[start, next]) = edges.first() {
        store_path(extract_path(start, next, &mut edges, &adjacent));
    }
    Some(section)
}

impl Mesh {
    /// Slice the mesh with a plane and join the intersections into rings and
    /// open paths. The normal and origin use the same coordinate system as STL.
    pub fn section(&self, origin: Point, normal: Point) -> Option<Section> {
        if normal.iter().all(|component| *component == 0.0)
            || !normal.iter().chain(&origin).all(|value| value.is_finite())
        {
            return None;
        }
        let distances: Vec<_> = self
            .vertices
            .iter()
            .map(|point| {
                (0..3)
                    .map(|axis| (point[axis] - origin[axis]) * normal[axis])
                    .sum()
            })
            .collect();
        let segments = self.faces.iter().filter_map(|face| {
            let indices = face.map(|index| index as usize);
            intersection(
                indices.map(|index| self.vertices[index]),
                indices.map(|index| distances[index]),
            )
        });
        build_paths(segments)
    }
}
