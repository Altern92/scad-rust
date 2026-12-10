//! Point-cloud ingest for PLY, XYZ and E57 inputs.

use e57::{CartesianCoordinate, E57Reader, Point as E57Point, SphericalCoordinate};
use ply_rs_bw::ply::{DefaultElement, Property};
use std::fmt;
use std::fs::File;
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
        _ => return Err(error(format!("unsupported scan extension: .{ext}"))),
    };
    if cloud.points.is_empty() {
        return Err(error("scan contains zero finite points"));
    }
    Ok(cloud)
}

fn load_ply(path: &Path) -> Result<PointCloud, ScanError> {
    let mut file = File::open(path).map_err(|e| error(format!("cannot open PLY: {e}")))?;
    let parser = ply_rs_bw::parser::Parser::<DefaultElement>::new();
    let ply = parser.read_ply(&mut file).map_err(|e| {
        error(format!(
            "invalid PLY header, payload or declared element count: {e}"
        ))
    })?;
    let vertex_def = ply
        .header
        .elements
        .get("vertex")
        .ok_or_else(|| error("PLY header has no vertex element"))?;
    let declared_count =
        u64::try_from(vertex_def.count).map_err(|_| error("PLY vertex count exceeds u64"))?;
    let vertices = ply
        .payload
        .get("vertex")
        .ok_or_else(|| error("PLY payload has no vertex element"))?;
    check_vertex_count(vertex_def.count, vertices.len())?;
    let has_normals = ["nx", "ny", "nz"]
        .iter()
        .filter(|key| vertex_def.properties.contains_key(**key))
        .count();
    if has_normals != 0 && has_normals != 3 {
        return Err(error("PLY normals must include nx, ny and nz"));
    }
    let mut points = Vec::with_capacity(vertices.len());
    let mut normals = has_normals
        .eq(&3)
        .then(|| Vec::with_capacity(vertices.len()));
    let mut rejected_non_finite = 0;
    for (index, vertex) in vertices.iter().enumerate() {
        let point = [
            property_float(vertex, "x")?,
            property_float(vertex, "y")?,
            property_float(vertex, "z")?,
        ];
        if !point.iter().all(|v| v.is_finite()) {
            rejected_non_finite += 1;
            continue;
        }
        if let Some(normals) = &mut normals {
            let normal = [
                property_float(vertex, "nx")?,
                property_float(vertex, "ny")?,
                property_float(vertex, "nz")?,
            ];
            if !normal.iter().all(|v| v.is_finite()) {
                return Err(error(format!(
                    "PLY vertex {} has non-finite normal",
                    index + 1
                )));
            }
            normals.push(normal);
        }
        points.push(point);
    }
    if normals
        .as_ref()
        .is_some_and(|values| values.len() != points.len())
    {
        return Err(error(
            "PLY normals could not be aligned with finite vertices",
        ));
    }
    Ok(PointCloud {
        points,
        normals,
        source_format: "PLY",
        declared_count: Some(declared_count),
        rejected_non_finite,
        invalid_e57_points: 0,
    })
}

fn property_float(element: &DefaultElement, name: &str) -> Result<f64, ScanError> {
    match element.get(name) {
        Some(Property::Float(value)) => Ok(f64::from(*value)),
        Some(Property::Double(value)) => Ok(*value),
        Some(_) => Err(error(format!(
            "PLY property {name} must be float or double"
        ))),
        None => Err(error(format!("PLY vertex is missing {name}"))),
    }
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
        has_normals = Some(has_normals.unwrap_or(true) && line_has_normals);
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
    Ok(PointCloud {
        points,
        normals: has_normals.unwrap_or(false).then_some(normals),
        source_format: "XYZ",
        declared_count: None,
        rejected_non_finite,
        invalid_e57_points: 0,
    })
}

fn load_e57(path: &Path) -> Result<PointCloud, ScanError> {
    let mut reader = E57Reader::from_file(path).map_err(|e| error(format!("invalid E57: {e}")))?;
    let clouds = reader.pointclouds();
    let declared_count = clouds
        .iter()
        .try_fold(0_u64, |sum, cloud| sum.checked_add(cloud.records))
        .ok_or_else(|| error("E57 declared point count exceeds u64"))?;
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
                Some([x, y, z]) if [x, y, z].iter().all(|v| v.is_finite()) => {
                    points.push([x * 1000.0, y * 1000.0, z * 1000.0]);
                }
                Some(_) => rejected_non_finite += 1,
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
    })
}

fn e57_position(point: E57Point) -> Option<[f64; 3]> {
    match point.cartesian {
        CartesianCoordinate::Valid { x, y, z } => Some([x, y, z]),
        CartesianCoordinate::Direction { .. } | CartesianCoordinate::Invalid => {
            match point.spherical {
                SphericalCoordinate::Valid {
                    range,
                    azimuth,
                    elevation,
                } => {
                    let cos_elevation = elevation.cos();
                    Some([
                        range * cos_elevation * azimuth.cos(),
                        range * cos_elevation * azimuth.sin(),
                        range * elevation.sin(),
                    ])
                }
                SphericalCoordinate::Direction { .. } | SphericalCoordinate::Invalid => None,
            }
        }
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
