//! STL intake with trimesh 5.2.0 default vertex welding.

use std::{
    collections::HashMap,
    fs::File,
    io::{self, Read, Seek, SeekFrom},
    path::Path,
};

mod contains;
pub mod boolean;
mod metrics;
pub mod query;
pub mod sampling;
mod section;
mod topology;

pub use contains::Containment;
pub use metrics::Metrics;
pub use section::Section;
pub use topology::Topology;

pub type Point = [f64; 3];

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Mesh {
    pub vertices: Vec<Point>,
    pub faces: Vec<[u32; 3]>,
}

fn invalid(message: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message.into())
}

struct Welder<'a> {
    output: &'a mut Mesh,
    lookup: HashMap<[i64; 3], u32>,
}

impl Welder<'_> {
    fn index(&mut self, point: Point) -> io::Result<u32> {
        let key = point.map(quantize);
        if let Some(&index) = self.lookup.get(&key) {
            return Ok(index);
        }
        let index = u32::try_from(self.output.vertices.len())
            .map_err(|_| io::Error::other("STL has more than u32::MAX welded vertices"))?;
        self.lookup.insert(key, index);
        self.output.vertices.push(point);
        Ok(index)
    }
}

fn finite(point: &Point) -> bool {
    point.iter().all(|coordinate| coordinate.is_finite())
}

fn attach_solid(
    output: &mut Mesh,
    triangles: impl IntoIterator<Item = [Point; 3]>,
) -> io::Result<()> {
    let mut weld = Welder {
        output,
        lookup: HashMap::new(),
    };
    let first_face = weld.output.faces.len();
    let mut orphaned = Vec::new();
    for vertices in triangles {
        if !vertices.iter().all(finite) {
            if weld.output.faces.len() == first_face {
                orphaned.extend(vertices.into_iter().filter(finite));
            }
            continue;
        }
        orphaned.clear();
        let indices = [
            weld.index(vertices[0])?,
            weld.index(vertices[1])?,
            weld.index(vertices[2])?,
        ];
        weld.output.faces.push(indices);
    }
    // When all faces were removed, trimesh still keeps the finite vertices.
    for vertex in orphaned {
        weld.index(vertex)?;
    }
    Ok(())
}

fn quantize(value: f64) -> i64 {
    let rounded = (value * 100_000_000.0).round_ties_even();
    // NumPy casts values outside the int64 range to INT64_MIN.
    let limit = 9_223_372_036_854_775_808.0;
    if (-limit..limit).contains(&rounded) {
        rounded as i64
    } else {
        i64::MIN
    }
}

fn binary_header_matches(file: &mut File) -> io::Result<bool> {
    let mut header = [0; 84];
    let matched = match file.read_exact(&mut header) {
        Ok(()) => {
            let count = u32::from_le_bytes([header[80], header[81], header[82], header[83]]);
            file.metadata()?.len() == 84 + u64::from(count) * 50
        }
        Err(error) if error.kind() == io::ErrorKind::UnexpectedEof => false,
        Err(error) => return Err(error),
    };
    file.seek(SeekFrom::Start(0))?;
    Ok(matched)
}

fn load_binary(mut file: File) -> io::Result<Mesh> {
    let indexed =
        stl_io::read_stl(&mut file).map_err(|error| invalid(format!("invalid STL: {error}")))?;
    let triangles = indexed.faces.iter().map(|face| {
        face.vertices.map(|index| {
            let point = indexed.vertices[index];
            [
                f64::from(point[0]),
                f64::from(point[1]),
                f64::from(point[2]),
            ]
        })
    });
    let mut mesh = Mesh::default();
    attach_solid(&mut mesh, triangles)?;
    Ok(mesh)
}

fn load_ascii(mut file: File) -> io::Result<Mesh> {
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes)?;
    let text = String::from_utf8_lossy(&bytes).to_ascii_lowercase();
    let mut mesh = Mesh::default();
    let mut position = 0;
    for (end, closing) in text.match_indices("endsolid") {
        let chunk = &text[position..end];
        position = end + closing.len();
        let Some((_, solid)) = chunk.split_once("solid") else {
            break;
        };
        let mut numbers = Vec::new();
        for vertex in solid.split("vertex").skip(1) {
            let line = vertex.split('\n').next().unwrap_or_default();
            for token in line.split_whitespace() {
                numbers.push(
                    token
                        .parse::<f64>()
                        .map_err(|_| invalid(format!("invalid ASCII STL coordinate: {token}")))?,
                );
            }
        }
        if numbers.len() < 3 {
            continue;
        }
        let (faces, leftover) = numbers.as_chunks::<9>();
        if !leftover.is_empty() {
            return Err(invalid("incorrect number of vertices"));
        }
        // Each complete solid has its own welding pass before concatenation.
        attach_solid(
            &mut mesh,
            faces.iter().map(|face| {
                std::array::from_fn(|index| {
                    let offset = index * 3;
                    [face[offset], face[offset + 1], face[offset + 2]]
                })
            }),
        )?;
    }
    Ok(mesh)
}

/// Read binary f32 or ASCII f64 STL coordinates. Default processing welds
/// vertices and removes non-finite coordinates. Degenerate and duplicate faces
/// are retained, matching the unvalidated trimesh load.
pub fn load(path: impl AsRef<Path>) -> io::Result<Mesh> {
    let mut file = File::open(path)?;
    if binary_header_matches(&mut file)? {
        load_binary(file)
    } else {
        load_ascii(file)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn load_text(label: &str, text: &str) -> io::Result<Mesh> {
        let path =
            std::env::temp_dir().join(format!("scad-stl-test-{}-{label}", std::process::id()));
        let mut file = File::options().create_new(true).write(true).open(&path)?;
        let result = file.write_all(text.as_bytes()).and_then(|_| load(&path));
        let _ = std::fs::remove_file(path);
        result
    }

    #[test]
    fn golden_load_preserves_ascii_f64_and_separate_solids() -> io::Result<()> {
        let triangle = "vertex 1234.5678901 0 0\nvertex 1234.5678901 1 0\nvertex 0 1 0\n";
        let input = format!("solid a\n{triangle}endsolid a\nsolid b\n{triangle}endsolid b\n");
        let mesh = load_text("f64", &input)?;
        assert_eq!(mesh.vertices.len(), 6);
        assert_eq!(mesh.vertices[0], [1234.5678901, 0.0, 0.0]);
        assert_eq!(mesh.vertices[..3], mesh.vertices[3..]);
        assert_eq!(mesh.faces, [[0, 1, 2], [3, 4, 5]]);
        Ok(())
    }

    #[test]
    fn golden_load_removes_invalid_faces_and_unused_coordinates() -> io::Result<()> {
        let input = "solid a
vertex nan 0 0
vertex 90 0 0
vertex 90 1 0
vertex 0 0 0
vertex 0.000000004 0 0
vertex 0 1 0
endsolid a\n";
        let mesh = load_text("finite", input)?;
        assert_eq!(mesh.vertices, [[0.0, 0.0, 0.0], [0.0, 1.0, 0.0]]);
        assert_eq!(mesh.faces, [[0, 0, 1]]);
        Ok(())
    }

    #[test]
    fn golden_load_keeps_finite_coordinates_if_all_faces_are_removed() -> io::Result<()> {
        let mesh = load_text(
            "no-faces",
            "solid a\nvertex nan 0 0\nvertex 1 0 0\nvertex 0 1 0\nendsolid a\n",
        )?;
        assert!(mesh.faces.is_empty());
        assert_eq!(mesh.vertices, [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0]]);
        Ok(())
    }
}
