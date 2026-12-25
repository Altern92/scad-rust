//! Bounding-box extents for OpenSCAD's ASCII and binary STL output.

use scad_core::{Outcome, Verdict};
use std::{
    fs::File,
    io::{self, BufRead, BufReader, Read, Seek, SeekFrom},
    path::PathBuf,
};

pub const EXIT_MAP: scad_core::ExitMap = scad_core::ExitMap {
    pass: 0,
    fail: 3,
    degraded: None,
    usage: 4,
    extra: &[],
};

struct Bounds {
    low: [f64; 3],
    high: [f64; 3],
    non_finite: bool,
}

impl Bounds {
    fn new() -> Self {
        Self {
            low: [f64::INFINITY; 3],
            high: [f64::NEG_INFINITY; 3],
            non_finite: false,
        }
    }

    fn add(&mut self, vertex: [f64; 3]) {
        for (axis, value) in vertex.into_iter().enumerate() {
            // The Python oracle skipped NaN and printed inf; a measurement tool must refuse both.
            self.non_finite |= !value.is_finite();
            if value < self.low[axis] {
                self.low[axis] = value;
            }
            if value > self.high[axis] {
                self.high[axis] = value;
            }
        }
    }

    fn extent(&self) -> io::Result<[f64; 3]> {
        if self.non_finite {
            return Err(invalid("non-finite vertex coordinate (NaN or inf)"));
        }
        if (0..3).any(|axis| self.low[axis] > self.high[axis]) {
            return Err(invalid("STL contains no triangles"));
        }
        Ok(std::array::from_fn(|axis| self.high[axis] - self.low[axis]))
    }
}

fn invalid(message: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message.into())
}

fn binary_extent(mut input: impl Read) -> io::Result<[f64; 3]> {
    let mut header = [0; 84];
    input
        .read_exact(&mut header)
        .map_err(|error| match error.kind() {
            io::ErrorKind::UnexpectedEof => invalid("truncated binary STL header"),
            _ => error,
        })?;
    let count = u32::from_le_bytes([header[80], header[81], header[82], header[83]]);
    let mut record = [0; 50];
    let mut bounds = Bounds::new();
    for _ in 0..count {
        input
            .read_exact(&mut record)
            .map_err(|error| match error.kind() {
                io::ErrorKind::UnexpectedEof => {
                    invalid(format!("truncated binary STL: expected {count} triangles"))
                }
                _ => error,
            })?;
        for vertex in record[12..48].as_chunks::<12>().0 {
            bounds.add(std::array::from_fn(|axis| {
                let i = 4 * axis;
                f64::from(f32::from_le_bytes([
                    vertex[i],
                    vertex[i + 1],
                    vertex[i + 2],
                    vertex[i + 3],
                ]))
            }));
        }
    }
    bounds.extent()
}

fn stl_space(byte: &u8) -> bool {
    matches!(*byte, b' ' | b'\t'..=b'\r')
}

fn number(token: &[u8]) -> io::Result<f64> {
    str::from_utf8(token)
        .ok()
        .and_then(|text| text.parse().ok())
        .ok_or_else(|| {
            invalid(format!(
                "invalid ASCII STL coordinate: {}",
                String::from_utf8_lossy(token)
            ))
        })
}

fn ascii_extent(mut input: impl BufRead) -> io::Result<[f64; 3]> {
    let mut line = Vec::new();
    let mut bounds = Bounds::new();
    let mut seen = false;
    while input.read_until(b'\n', &mut line)? != 0 {
        let mut tokens = line.split(stl_space).filter(|token| !token.is_empty());
        if let [Some(keyword), Some(x), Some(y), Some(z)] = std::array::from_fn(|_| tokens.next())
            && keyword.starts_with(b"vertex")
        {
            bounds.add([number(x)?, number(y)?, number(z)?]);
            seen = true;
        }
        line.clear();
    }
    if !seen {
        return Err(invalid("no 'vertex' lines found -- not a recognisable STL"));
    }
    bounds.extent()
}

fn extent(mut input: impl BufRead + Seek) -> io::Result<[f64; 3]> {
    let mut head = Vec::with_capacity(512);
    (&mut input).take(512).read_to_end(&mut head)?;
    input.seek(SeekFrom::Start(0))?;
    let prefix = head
        .iter()
        .position(|byte| !stl_space(byte))
        .unwrap_or(head.len());
    let solid = head[prefix..]
        .get(..5)
        .is_some_and(|value| value.eq_ignore_ascii_case(b"solid"));
    let ascii = solid
        && (head.windows(5).any(|value| value == b"facet")
            || head.windows(6).any(|value| value == b"vertex"));
    if ascii {
        ascii_extent(input)
    } else {
        binary_extent(input)
    }
}

fn display_extent(value: f64) -> String {
    if value.is_nan() {
        "nan".to_owned()
    } else {
        format!("{value:.6}")
    }
}

/// Preserve the oracle's argument order and any successful lines preceding a
/// file error.
pub fn run(paths: &[PathBuf]) -> Outcome {
    if paths.is_empty() {
        return Outcome::new(Verdict::Usage(String::new()), Vec::new())
            .with_stderr(vec!["usage: stl_extent.py <file.stl> [...]".to_owned()]);
    }

    let mut lines = Vec::with_capacity(paths.len());
    let mut extents = Vec::with_capacity(paths.len());
    // --result-json `data.extents`: the measured files so far (stdout is unchanged).
    let with_data = |outcome: Outcome, extents: Vec<serde_json::Value>| Outcome {
        json: Some(serde_json::json!({"data": {"extents": extents}})),
        ..outcome
    };
    for path in paths {
        if scad_mesh::is_irregular_input(path) {
            let outcome =
                Outcome::new(Verdict::Usage(String::new()), lines).with_stderr(vec![format!(
                    "ERROR: cannot read {}: not a regular file",
                    path.display()
                )]);
            return with_data(outcome, extents);
        }
        match File::open(path).and_then(|file| extent(BufReader::new(file))) {
            Ok(bounds) => {
                lines.push(bounds.map(display_extent).join(" "));
                extents.push(serde_json::json!({
                    "path": path.display().to_string(), "x": bounds[0], "y": bounds[1], "z": bounds[2],
                }));
            }
            Err(error) => {
                let outcome = Outcome::new(Verdict::Fail, lines).with_stderr(vec![format!(
                    "ERROR: cannot read {}: {error}",
                    path.display()
                )]);
                return with_data(outcome, extents);
            }
        }
    }
    with_data(Outcome::new(Verdict::Done, lines), extents)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    #[test]
    fn reads_ascii_and_solid_prefixed_binary() -> io::Result<()> {
        let ascii =
            b"\tSOLID part\nfacet normal 0 0 0\nvertex -1 1 0\nvertex 2 0 3\nvertex 0 4 -2\n";
        let mut binary = vec![0; 80];
        binary[..5].copy_from_slice(b"solid");
        binary.extend(1u32.to_le_bytes());
        binary.extend([0; 12]);
        for coordinate in [-1.0f32, 1.0, 0.0, 2.0, 0.0, 3.0, 0.0, 4.0, -2.0] {
            binary.extend(coordinate.to_le_bytes());
        }
        binary.extend([0; 2]);
        assert_eq!(extent(Cursor::new(ascii))?, [3.0, 4.0, 5.0]);
        assert_eq!(extent(Cursor::new(binary))?, [3.0, 4.0, 5.0]);
        Ok(())
    }

    #[test]
    fn missing_files_is_usage_error() {
        let outcome = run(&[]);
        assert_eq!(EXIT_MAP.code_for(&outcome.verdict), 4);
        assert_eq!(
            outcome.stderr_lines,
            ["usage: stl_extent.py <file.stl> [...]"]
        );
    }

    #[test]
    fn rejects_truncated_binary_payload() {
        let mut bytes = vec![0; 80];
        bytes.extend(3u32.to_le_bytes());
        assert_eq!(
            extent(Cursor::new(bytes))
                .err()
                .as_ref()
                .map(ToString::to_string),
            Some("truncated binary STL: expected 3 triangles".to_owned())
        );
    }

    #[test]
    fn rejects_empty_and_non_finite_geometry() {
        let mut empty = vec![0; 80];
        empty.extend(0u32.to_le_bytes());
        assert!(extent(Cursor::new(empty)).is_err(), "zero triangles");
        for bad in ["inf 0 0", "nan nan nan", "1e400 0 0"] {
            let ascii = format!("solid p\nvertex 0 0 0\nvertex {bad}\nvertex 1 1 1\n");
            assert!(extent(Cursor::new(ascii)).is_err(), "{bad}");
        }
    }
}
