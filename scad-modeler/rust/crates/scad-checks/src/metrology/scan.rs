//! Point-cloud ingest for STL, PLY, XYZ and E57 inputs.

use e57::{CartesianCoordinate, E57Reader, Point as E57Point};
use ply_rs_bw::ply::{
    DefaultElement, Encoding, Property, PropertyAccess, PropertyAccessResult, PropertyType,
};
use std::fmt;
use std::io::{BufReader, Cursor, Read};
use std::path::Path;

#[derive(Clone, Debug, PartialEq)]
pub struct PointCloud {
    pub points: Vec<[f64; 3]>,
    pub normals: Option<Vec<[f64; 3]>>,
    pub source_format: &'static str,
    pub declared_count: Option<u64>,
    pub rejected_non_finite: u64,
    /// E57 records without a usable Cartesian location; always zero for PLY/XYZ.
    pub invalid_e57_points: u64,
    pub warnings: Vec<&'static str>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ScanError(String);

impl fmt::Display for ScanError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for ScanError {}

fn error(message: impl Into<String>) -> ScanError {
    ScanError(message.into())
}

#[derive(Default)]
struct Vertex {
    values: [f64; 6],
    present: u8,
    invalid_type: u8,
}

impl PropertyAccess for Vertex {
    fn new() -> Self {
        Self::default()
    }

    fn set_property(&mut self, name: &str, property: Property) -> PropertyAccessResult {
        let Some(index) = vertex_property_index(name) else {
            return PropertyAccessResult::Ignored;
        };
        let value = match property {
            Property::Float(value) => f64::from(value),
            Property::Double(value) => value,
            _ => {
                self.invalid_type |= 1 << index;
                return PropertyAccessResult::Set;
            }
        };
        self.values[index] = value;
        self.present |= 1 << index;
        PropertyAccessResult::Set
    }
}

fn vertex_property_index(name: &str) -> Option<usize> {
    match name {
        "x" => Some(0),
        "y" => Some(1),
        "z" => Some(2),
        "nx" => Some(3),
        "ny" => Some(4),
        "nz" => Some(5),
        _ => None,
    }
}

/// Load a point cloud based on its file extension. E57 poses and spherical-to-Cartesian
/// conversion are applied by `e57::PointCloudReaderSimple` (both enabled by default).
pub fn load(path: &Path) -> Result<PointCloud, ScanError> {
    let ext = path
        .extension()
        .and_then(|value| value.to_str())
        .ok_or_else(|| error("scan file has no supported extension"))?
        .to_ascii_lowercase();
    let cloud = match ext.as_str() {
        "ply" => load_ply(path)?,
        "xyz" | "txt" => load_xyz(path)?,
        "e57" => load_e57(path)?,
        "stl" => load_stl_vertices(path)?,
        _ => return Err(error(format!("unsupported scan extension: .{ext}"))),
    };
    if cloud.points.is_empty() {
        return Err(error("scan contains zero finite points"));
    }
    Ok(cloud)
}

/// Stream binary STL triangle vertices into one point buffer, then sort and deduplicate exact
/// coordinates. Sorting in place bounds working memory to one 24-byte point per triangle corner.
fn load_stl_vertices(path: &Path) -> Result<PointCloud, ScanError> {
    let file = std::fs::File::open(path).map_err(|e| error(format!("cannot open STL: {e}")))?;
    let mut reader = BufReader::new(file);
    let mut header = [0_u8; 84];
    reader
        .read_exact(&mut header)
        .map_err(|e| error(format!("invalid binary STL header: {e}")))?;
    let triangle_count = u32::from_le_bytes([header[80], header[81], header[82], header[83]]);
    let expected_len = 84_u64 + u64::from(triangle_count) * 50;
    let actual_len = reader
        .get_ref()
        .metadata()
        .map_err(|e| error(format!("cannot stat STL: {e}")))?
        .len();
    if actual_len != expected_len {
        return Err(error(format!(
            "binary STL length {actual_len} does not match declared triangle count {triangle_count} (expected {expected_len})"
        )));
    }
    let point_capacity = usize::try_from(u64::from(triangle_count) * 3)
        .map_err(|_| error("STL point count exceeds addressable size"))?;
    let mut points = Vec::new();
    points
        .try_reserve_exact(point_capacity)
        .map_err(|e| error(format!("cannot allocate STL point buffer: {e}")))?;
    let mut triangle = [0_u8; 50];
    let mut rejected_non_finite = 0_u64;
    for _ in 0..triangle_count {
        reader
            .read_exact(&mut triangle)
            .map_err(|e| error(format!("truncated binary STL triangle: {e}")))?;
        for vertex in 0..3 {
            let offset = 12 + vertex * 12;
            let mut point = [0.0; 3];
            for (axis, coordinate) in point.iter_mut().enumerate() {
                let start = offset + axis * 4;
                *coordinate = f64::from(f32::from_le_bytes([
                    triangle[start],
                    triangle[start + 1],
                    triangle[start + 2],
                    triangle[start + 3],
                ]));
            }
            if point.iter().all(|coordinate| coordinate.is_finite()) {
                points.push(point);
            } else {
                rejected_non_finite += 1;
            }
        }
    }
    points.sort_unstable_by(|a, b| {
        a[0].total_cmp(&b[0])
            .then_with(|| a[1].total_cmp(&b[1]))
            .then_with(|| a[2].total_cmp(&b[2]))
    });
    // Exact equality is the stated STL deduplication rule; no geometric tolerance is applied.
    #[allow(clippy::float_cmp)]
    points.dedup_by(|a, b| a[0] == b[0] && a[1] == b[1] && a[2] == b[2]);
    points.shrink_to_fit();
    Ok(PointCloud {
        points,
        normals: None,
        source_format: "STL",
        declared_count: Some(u64::from(triangle_count) * 3),
        rejected_non_finite,
        invalid_e57_points: 0,
        warnings: vec!["binary STL triangle vertices were sorted and exactly deduplicated"],
    })
}

fn load_ply(path: &Path) -> Result<PointCloud, ScanError> {
    let mut bytes = std::fs::read(path).map_err(|e| error(format!("cannot open PLY: {e}")))?;
    check_unique_ply_names(&bytes)?;
    let parser = ply_rs_bw::parser::Parser::<DefaultElement>::new();
    let (payload_start, rejected_ascii_vertices) = {
        let mut reader = ply_rs_bw::parser::Reader::new(Cursor::new(bytes.as_slice()));
        let header = parser.read_header(&mut reader).map_err(|e| {
            error(format!(
                "invalid PLY header, payload or declared element count: {e}"
            ))
        })?;
        let payload_start = usize::try_from(reader.get_ref().position())
            .map_err(|_| error("PLY payload offset exceeds addressable size"))?;
        let rejected = sanitize_ascii_coordinates(&mut bytes, payload_start, &header)?;
        (payload_start, rejected)
    };
    let mut reader = ply_rs_bw::parser::Reader::new(Cursor::new(bytes.as_slice()));
    let header = parser.read_header(&mut reader).map_err(|e| {
        error(format!(
            "invalid PLY header, payload or declared element count: {e}"
        ))
    })?;
    validate_ascii_rows(&bytes[payload_start..], &header)?;
    let vertex_parser = ply_rs_bw::parser::Parser::<Vertex>::new();
    let mut vertices = Vec::new();
    for element in header.elements.values() {
        if element.name == "vertex" {
            vertices = vertex_parser
                .read_payload_for_element(&mut reader, element, &header)
                .map_err(|e| error(format!("invalid PLY vertex payload: {e}")))?;
        } else {
            parser
                .read_payload_for_element(&mut reader, element, &header)
                .map_err(|e| error(format!("invalid PLY element payload: {e}")))?;
        }
    }
    let consumed = usize::try_from(reader.get_ref().position())
        .map_err(|_| error("PLY payload offset exceeds addressable size"))?;
    let trailing = &bytes[consumed..];
    let trailing_allowed = trailing.iter().all(u8::is_ascii_whitespace);
    if !trailing.is_empty() && !trailing_allowed {
        return Err(error(
            "PLY has trailing data after declared vertex or other elements",
        ));
    }
    let vertex_def = header
        .elements
        .get("vertex")
        .ok_or_else(|| error("PLY header has no vertex element"))?;
    let declared_count =
        u64::try_from(vertex_def.count).map_err(|_| error("PLY vertex count exceeds u64"))?;
    check_vertex_count(vertex_def.count, vertices.len())?;
    let has_normals = ["nx", "ny", "nz"]
        .iter()
        .filter(|key| vertex_def.properties.contains_key(**key))
        .count();
    if has_normals != 0 && has_normals != 3 {
        return Err(error("PLY normals must include nx, ny and nz"));
    }
    let mut points = Vec::with_capacity(vertices.len());
    let mut candidate_normals = has_normals
        .eq(&3)
        .then(|| Vec::with_capacity(vertices.len()));
    let mut rejected_non_finite = 0;
    for (index, vertex) in vertices.iter().enumerate() {
        if rejected_ascii_vertices.contains(&index) {
            rejected_non_finite += 1;
            continue;
        }
        let point = [
            property_float(vertex, 0, "x")?,
            property_float(vertex, 1, "y")?,
            property_float(vertex, 2, "z")?,
        ];
        if !point.iter().all(|v| v.is_finite()) {
            rejected_non_finite += 1;
            continue;
        }
        if let Some(normals) = &mut candidate_normals {
            let normal = [
                property_float(vertex, 3, "nx")?,
                property_float(vertex, 4, "ny")?,
                property_float(vertex, 5, "nz")?,
            ];
            normals.push(normal);
        }
        points.push(point);
    }
    if candidate_normals
        .as_ref()
        .is_some_and(|values| values.len() != points.len())
    {
        return Err(error(
            "PLY normals could not be aligned with finite vertices",
        ));
    }
    let normals = candidate_normals.filter(|values| values.iter().all(is_unit_normal));
    let warnings = (has_normals == 3 && normals.is_none())
        .then_some("extra columns, not normals")
        .into_iter()
        .collect();
    Ok(PointCloud {
        points,
        normals,
        source_format: "PLY",
        declared_count: Some(declared_count),
        rejected_non_finite,
        invalid_e57_points: 0,
        warnings,
    })
}

fn sanitize_ascii_coordinates(
    bytes: &mut [u8],
    payload_start: usize,
    header: &ply_rs_bw::ply::Header,
) -> Result<std::collections::BTreeSet<usize>, ScanError> {
    let Some(vertex_def) = header.elements.get("vertex") else {
        return Ok(std::collections::BTreeSet::new());
    };
    if header.encoding != Encoding::Ascii {
        return Ok(std::collections::BTreeSet::new());
    }
    let text = std::str::from_utf8(&bytes[payload_start..])
        .map_err(|_| error("PLY ASCII payload is not UTF-8"))?
        .to_owned();
    let mut offset = payload_start;
    let mut rejected = std::collections::BTreeSet::new();
    for element in header.elements.values() {
        for row_index in 0..element.count {
            let line = text
                .get(offset - payload_start..)
                .and_then(|remaining| remaining.split_inclusive('\n').next())
                .ok_or_else(|| {
                    error(format!(
                        "PLY declared {} count exceeds available payload",
                        element.name
                    ))
                })?
                .to_owned();
            if element.name == "vertex" {
                let mut spans = Vec::new();
                // Token spans are collected with byte offsets so replacements preserve row layout.
                let mut in_token = false;
                let mut token_start = 0;
                for (index, byte) in line.bytes().enumerate() {
                    if byte.is_ascii_whitespace() {
                        if in_token {
                            spans.push(token_start..index);
                            in_token = false;
                        }
                    } else if !in_token {
                        token_start = index;
                        in_token = true;
                    }
                }
                if in_token {
                    spans.push(token_start..line.len());
                }
                let mut token_index = 0;
                for property in vertex_def.properties.values() {
                    let coordinate = matches!(property.name.as_str(), "x" | "y" | "z");
                    match &property.data_type {
                        PropertyType::Scalar(_) => {
                            if coordinate && let Some(span) = spans.get(token_index) {
                                let token = std::str::from_utf8(
                                    &bytes[offset + span.start..offset + span.end],
                                )
                                .unwrap_or_default();
                                if token.parse::<f64>().is_ok_and(|value| !value.is_finite())
                                    || matches!(
                                        token.to_ascii_lowercase().as_str(),
                                        "nan"
                                            | "+nan"
                                            | "-nan"
                                            | "inf"
                                            | "+inf"
                                            | "-inf"
                                            | "infinity"
                                            | "+infinity"
                                            | "-infinity"
                                    )
                                {
                                    rejected.insert(row_index);
                                    let replacement_len = span.end - span.start;
                                    let mut replacement = vec![b'0'; replacement_len];
                                    if replacement_len >= 3 {
                                        replacement[0] = b'0';
                                        replacement[1] = b'e';
                                    }
                                    bytes[offset + span.start..offset + span.end]
                                        .copy_from_slice(&replacement);
                                }
                            }
                            token_index += 1;
                        }
                        PropertyType::List(_, _) => {
                            let length = spans
                                .get(token_index)
                                .and_then(|span| {
                                    std::str::from_utf8(
                                        &bytes[offset + span.start..offset + span.end],
                                    )
                                    .ok()
                                })
                                .and_then(|value| value.parse::<usize>().ok())
                                .unwrap_or(0);
                            token_index = token_index.saturating_add(1 + length);
                        }
                    }
                }
            }
            offset += line.len();
        }
    }
    Ok(rejected)
}

fn check_unique_ply_names(bytes: &[u8]) -> Result<(), ScanError> {
    let header_end = bytes
        .windows(b"end_header\n".len())
        .position(|window| window == b"end_header\n")
        .map(|index| index + b"end_header\n".len())
        .or_else(|| {
            bytes
                .windows(b"end_header\r\n".len())
                .position(|window| window == b"end_header\r\n")
                .map(|index| index + b"end_header\r\n".len())
        })
        .ok_or_else(|| error("PLY header is missing end_header"))?;
    let text = std::str::from_utf8(&bytes[..header_end])
        .map_err(|_| error("PLY header is not valid UTF-8"))?;
    let mut elements = std::collections::BTreeSet::new();
    let mut properties = std::collections::BTreeSet::new();
    let mut current_element = None;
    for line in text.lines() {
        let line = line.trim_end_matches('\r');
        let fields: Vec<_> = line.split_whitespace().collect();
        match fields.as_slice() {
            ["element", name, _count] => {
                if !elements.insert(*name) {
                    return Err(error(format!("PLY header has duplicate element {name}")));
                }
                current_element = Some(*name);
                properties.clear();
            }
            ["property", "list", _count_type, _item_type, name] => {
                let element = current_element.unwrap_or("unknown");
                if !properties.insert(*name) {
                    return Err(error(format!(
                        "PLY element {element} has duplicate property {name}"
                    )));
                }
            }
            ["property", _scalar_type, name] => {
                let element = current_element.unwrap_or("unknown");
                if !properties.insert(*name) {
                    return Err(error(format!(
                        "PLY element {element} has duplicate property {name}"
                    )));
                }
            }
            ["end_header"] => break,
            _ => {}
        }
    }
    Ok(())
}

fn validate_ascii_rows(payload: &[u8], header: &ply_rs_bw::ply::Header) -> Result<(), ScanError> {
    if header.encoding != Encoding::Ascii {
        return Ok(());
    }
    let text = std::str::from_utf8(payload).map_err(|_| error("PLY ASCII payload is not UTF-8"))?;
    let mut lines = text.lines();
    for element in header.elements.values() {
        for row_index in 0..element.count {
            let line = lines.next().ok_or_else(|| {
                error(format!(
                    "PLY element {} is missing row {}",
                    element.name,
                    row_index + 1
                ))
            })?;
            let tokens: Vec<_> = line.split_whitespace().collect();
            let mut cursor = 0;
            for property in element.properties.values() {
                match &property.data_type {
                    PropertyType::Scalar(_) => cursor += 1,
                    PropertyType::List(_, _) => {
                        let length = tokens
                            .get(cursor)
                            .and_then(|token| token.parse::<usize>().ok())
                            .ok_or_else(|| {
                                error(format!(
                                    "PLY list property {} has invalid length",
                                    property.name
                                ))
                            })?;
                        cursor = cursor
                            .checked_add(1 + length)
                            .ok_or_else(|| error("PLY row token count overflow"))?;
                    }
                }
                if cursor > tokens.len() {
                    break;
                }
            }
            if cursor != tokens.len() {
                return Err(error(format!(
                    "PLY element {} row {} has {} tokens; expected {cursor}",
                    element.name,
                    row_index + 1,
                    tokens.len()
                )));
            }
        }
    }
    Ok(())
}

fn property_float(vertex: &Vertex, index: usize, name: &str) -> Result<f64, ScanError> {
    let bit = 1 << index;
    if vertex.invalid_type & bit != 0 {
        return Err(error(format!(
            "PLY property {name} must be float or double"
        )));
    }
    if vertex.present & bit == 0 {
        return Err(error(format!("PLY vertex is missing {name}")));
    }
    Ok(vertex.values[index])
}

fn is_unit_normal(normal: &[f64; 3]) -> bool {
    let length = normal.iter().map(|value| value * value).sum::<f64>().sqrt();
    length.is_finite() && (0.9..=1.1).contains(&length)
}

fn check_vertex_count(declared: usize, read: usize) -> Result<(), ScanError> {
    if declared == read {
        Ok(())
    } else {
        Err(error(format!(
            "PLY vertex count mismatch: header declares {declared}, read {read}"
        )))
    }
}

fn load_xyz(path: &Path) -> Result<PointCloud, ScanError> {
    let text = std::fs::read_to_string(path).map_err(|e| error(format!("cannot read XYZ: {e}")))?;
    let mut points = Vec::new();
    let mut normals = Vec::new();
    let mut has_normals = None;
    let mut rejected_non_finite = 0;
    for (line_index, raw_line) in text.lines().enumerate() {
        let line = raw_line.split('#').next().unwrap_or_default().trim();
        if line.is_empty() {
            continue;
        }
        // `1, 2, 3` is plain CSV; `1,5 2,5 3,5` (decimal commas) has whitespace inside a comma field.
        if line.contains(',')
            && line
                .split(',')
                .any(|field| field.trim().contains(char::is_whitespace))
        {
            return Err(error(format!(
                "XYZ line {} mixes comma and whitespace separators",
                line_index + 1
            )));
        }
        let columns: Vec<&str> = line
            .split(|c: char| c.is_whitespace() || c == ',')
            .filter(|s| !s.is_empty())
            .collect();
        if columns.len() != 3 && columns.len() != 6 {
            return Err(error(format!(
                "XYZ line {} must have 3 or 6 columns",
                line_index + 1
            )));
        }
        let values = columns
            .iter()
            .map(|column| {
                column.parse::<f64>().map_err(|_| {
                    error(format!(
                        "XYZ line {} contains a non-numeric value",
                        line_index + 1
                    ))
                })
            })
            .collect::<Result<Vec<_>, _>>()?;
        let line_has_normals = columns.len() == 6;
        if *has_normals.get_or_insert(line_has_normals) != line_has_normals {
            return Err(error(format!(
                "XYZ line {} mixes 3- and 6-column rows",
                line_index + 1
            )));
        }
        let point = [values[0], values[1], values[2]];
        if !point.iter().all(|v| v.is_finite()) {
            rejected_non_finite += 1;
            continue;
        }
        if line_has_normals {
            let normal = [values[3], values[4], values[5]];
            if !normal.iter().all(|v| v.is_finite()) {
                return Err(error(format!(
                    "XYZ line {} has a non-finite normal",
                    line_index + 1
                )));
            }
            normals.push(normal);
        }
        points.push(point);
    }
    let normals = has_normals.unwrap_or(false).then_some(normals);
    let normals = normals.filter(|values| values.iter().all(is_unit_normal));
    let warnings = (has_normals.unwrap_or(false) && normals.is_none())
        .then_some("extra columns, not normals")
        .into_iter()
        .collect();
    Ok(PointCloud {
        points,
        normals,
        source_format: "XYZ",
        declared_count: None,
        rejected_non_finite,
        invalid_e57_points: 0,
        warnings,
    })
}

fn load_e57(path: &Path) -> Result<PointCloud, ScanError> {
    let mut reader = E57Reader::from_file(path).map_err(|e| error(format!("invalid E57: {e}")))?;
    let clouds = reader.pointclouds();
    let declared_count = clouds
        .iter()
        .try_fold(0_u64, |sum, cloud| sum.checked_add(cloud.records))
        .ok_or_else(|| error("E57 declared point count exceeds u64"))?;
    for cloud in &clouds {
        if let Some(pose) = &cloud.transform {
            let q = &pose.rotation;
            let norm_squared = q.w * q.w + q.x * q.x + q.y * q.y + q.z * q.z;
            if !norm_squared.is_finite() || (norm_squared - 1.0).abs() > 1e-6 {
                return Err(error(format!(
                    "E57 pose quaternion is not unit length (squared norm {norm_squared})"
                )));
            }
        }
    }
    let mut points = Vec::new();
    let mut invalid_e57_points = 0_u64;
    let mut rejected_non_finite = 0_u64;
    for cloud in clouds {
        let mut iter = reader
            .pointcloud_simple(&cloud)
            .map_err(|e| error(format!("invalid E57 point cloud: {e}")))?;
        for item in &mut iter {
            let point = item.map_err(|e| error(format!("invalid E57 point record: {e}")))?;
            match e57_position(point) {
                Some([x, y, z]) => {
                    let scaled = [x * 1000.0, y * 1000.0, z * 1000.0];
                    if scaled.iter().all(|v| v.is_finite()) {
                        points.push(scaled);
                    } else {
                        rejected_non_finite += 1;
                    }
                }
                None => invalid_e57_points += 1,
            }
        }
    }
    Ok(PointCloud {
        points,
        normals: None,
        source_format: "E57",
        declared_count: Some(declared_count),
        rejected_non_finite,
        invalid_e57_points,
        warnings: Vec::new(),
    })
}

// PointCloudReaderSimple already converts spherical records to Cartesian with the pose applied;
// anything still not Cartesian here has no usable location.
fn e57_position(point: E57Point) -> Option<[f64; 3]> {
    match point.cartesian {
        CartesianCoordinate::Valid { x, y, z } => Some([x, y, z]),
        CartesianCoordinate::Direction { .. } | CartesianCoordinate::Invalid => None,
    }
}

#[cfg(test)]
mod tests {
    use super::check_vertex_count;

    #[test]
    fn declared_vertex_count_guard_rejects_mismatch() {
        let error = check_vertex_count(6, 5).expect_err("mismatched vertex counts must fail");
        assert!(error.to_string().contains("header declares 6, read 5"));
    }
}
