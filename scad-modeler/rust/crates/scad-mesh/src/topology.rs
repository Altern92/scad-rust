use crate::Mesh;
use std::collections::{HashMap, HashSet};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Topology {
    pub euler_number: i64,
    pub body_count: usize,
    pub split_count: usize,
    pub is_watertight: bool,
    pub is_winding_consistent: bool,
    pub is_volume: bool,
}

struct Components {
    parent: Vec<usize>,
    size: Vec<usize>,
    count: usize,
}

impl Components {
    fn new(count: usize) -> Self {
        Self {
            parent: (0..count).collect(),
            size: vec![1; count],
            count,
        }
    }

    fn root(&mut self, mut index: usize) -> usize {
        while self.parent[index] != index {
            self.parent[index] = self.parent[self.parent[index]];
            index = self.parent[index];
        }
        index
    }

    fn connect(&mut self, a: usize, b: usize) {
        let mut a = self.root(a);
        let mut b = self.root(b);
        if a == b {
            return;
        }
        if self.size[a] < self.size[b] {
            std::mem::swap(&mut a, &mut b);
        }
        self.parent[b] = a;
        self.size[a] += self.size[b];
        self.count -= 1;
    }
}

struct Edge {
    first_face: usize,
    first_start: u32,
    second_face: usize,
    opposite: bool,
    count: usize,
}

impl Mesh {
    /// Compute the length of each undirected, unique edge.
    pub fn unique_edge_lengths(&self) -> Vec<f64> {
        let mut edges = HashSet::new();
        for &[a, b, c] in &self.faces {
            for (start, end) in [(a, b), (b, c), (c, a)] {
                edges.insert([start.min(end), start.max(end)]);
            }
        }
        edges
            .into_iter()
            .map(|[a, b]| {
                let a = self.vertices[a as usize];
                let b = self.vertices[b as usize];
                (0..3).map(|i| (a[i] - b[i]).powi(2)).sum::<f64>().sqrt()
            })
            .collect()
    }

    #[allow(clippy::iter_over_hash_type)]
    fn face_topology(&self) -> (Topology, Components) {
        let mut edges: HashMap<[u32; 2], Edge> = HashMap::new();
        let mut referenced = vec![false; self.vertices.len()];
        let mut vertices = Components::new(self.vertices.len());
        let mut faces = Components::new(self.faces.len());
        for (face, &[a, b, c]) in self.faces.iter().enumerate() {
            for (start, end) in [(a, b), (b, c), (c, a)] {
                referenced[start as usize] = true;
                vertices.connect(start as usize, end as usize);
                let key = [start.min(end), start.max(end)];
                let edge = edges.entry(key).or_insert(Edge {
                    first_face: face,
                    first_start: start,
                    second_face: face,
                    opposite: false,
                    count: 0,
                });
                edge.count += 1;
                if edge.count == 2 {
                    edge.second_face = face;
                    edge.opposite = edge.first_start == end;
                }
            }
        }
        let mut watertight = !edges.is_empty();
        let mut winding = !edges.is_empty();
        for edge in edges.values() {
            if edge.count == 2 {
                faces.connect(edge.first_face, edge.second_face);
                winding &= edge.opposite;
            } else {
                watertight = false;
            }
        }
        let is_volume = if watertight && winding {
            let metrics = self.metrics();
            metrics.volume > 0.0 && metrics.center_mass.is_some()
        } else {
            false
        };
        let topology = Topology {
            euler_number: referenced.iter().filter(|vertex| **vertex).count() as i64
                - edges.len() as i64
                + self.faces.len() as i64,
            body_count: vertices.count,
            split_count: faces.count,
            is_watertight: watertight,
            is_winding_consistent: winding,
            is_volume,
        };
        (topology, faces)
    }

    /// Count vertex-connected bodies and edge-connected face groups separately.
    pub fn topology(&self) -> Topology {
        self.face_topology().0
    }

    /// Split by face adjacency and keep open groups. Small-hole repair is a
    /// separate operation.
    #[allow(clippy::cast_possible_truncation)]
    pub fn split(&self) -> Vec<Self> {
        let (_, mut groups) = self.face_topology();
        let mut by_label = HashMap::new();
        let mut members: Vec<Vec<[u32; 3]>> = Vec::new();
        for (index, face) in self.faces.iter().enumerate() {
            let group = groups.root(index);
            let slot = *by_label.entry(group).or_insert_with(|| {
                members.push(Vec::new());
                members.len() - 1
            });
            members[slot].push(*face);
        }
        members
            .into_iter()
            .map(|faces| {
                let mut indices: Vec<_> = faces
                    .iter()
                    .flatten()
                    .copied()
                    .collect::<HashSet<_>>()
                    .into_iter()
                    .collect();
                indices.sort_unstable();
                let remap: HashMap<_, _> = indices
                    .iter()
                    .enumerate()
                    .map(|(new, &index)| (index, new as u32))
                    .collect();
                let vertices = indices
                    .into_iter()
                    .map(|index| self.vertices[index as usize])
                    .collect();
                let faces = faces
                    .into_iter()
                    .map(|face| face.map(|index| remap[&index]))
                    .collect();
                Self { vertices, faces }
            })
            .collect()
    }
}
