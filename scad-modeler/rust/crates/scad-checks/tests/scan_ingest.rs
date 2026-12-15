#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use e57::{
    E57Writer, Quaternion, Record, RecordDataType, RecordName, RecordValue, Transform, Translation,
};
use scad_checks::metrology::scan;
use std::fs;
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT_ID: AtomicU64 = AtomicU64::new(0);

struct Scratch(PathBuf);

impl Scratch {
    fn new() -> Self {
        let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!("scan-ingest-{}-{id}", std::process::id()));
        fs::create_dir_all(&path).unwrap();
        Self(path)
    }

    fn file(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn ply_header(format: &str, count: usize) -> String {
    format!(
        "ply\nformat {format} 1.0\nelement vertex {count}\nproperty double x\nproperty double y\nproperty double z\nend_header\n"
    )
}

fn expected_points() -> Vec<[f64; 3]> {
    vec![
        [0.125, -2.0, 3.5],
        [4.0, 5.0, 6.0],
        [-7.0, 8.0, 9.0],
        [10.0, 11.0, 12.0],
    ]
}

fn write_ply(path: &Path, encoding: &str) {
    let mut bytes = ply_header(encoding, 5).into_bytes();
    let rows = [
        [0.125, -2.0, 3.5],
        [4.0, 5.0, 6.0],
        [f64::NAN, 8.0, 9.0],
        [-7.0, 8.0, 9.0],
        [10.0, 11.0, 12.0],
    ];
    match encoding {
        "ascii" => {
            for (index, row) in rows.into_iter().enumerate() {
                if index == 2 {
                    bytes.extend_from_slice(b"1e999 8 9\n");
                } else {
                    bytes.extend_from_slice(
                        format!("{} {} {}\n", row[0], row[1], row[2]).as_bytes(),
                    );
                }
            }
        }
        "binary_little_endian" => {
            for row in rows {
                for value in row {
                    bytes.extend_from_slice(&value.to_le_bytes());
                }
            }
        }
        "binary_big_endian" => {
            for row in rows {
                for value in row {
                    bytes.extend_from_slice(&value.to_be_bytes());
                }
            }
        }
        _ => unreachable!(),
    }
    fs::write(path, bytes).unwrap();
}

#[test]
fn binary_stl_vertices_are_streamed_and_exact_duplicates_are_removed() {
    let scratch = Scratch::new();
    let path = scratch.file("triangles.stl");
    let mut bytes = vec![0_u8; 80];
    bytes.extend_from_slice(&2_u32.to_le_bytes());
    for triangle in [
        [[0.0_f32, 0.0, 0.0], [0.1, 0.0, 0.0], [0.0, 1.0, 0.0]],
        [[0.0_f32, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
    ] {
        bytes.extend_from_slice(&[0_u8; 12]); // facet normal
        for vertex in triangle {
            for coordinate in vertex {
                bytes.extend_from_slice(&coordinate.to_le_bytes());
            }
        }
        bytes.extend_from_slice(&0_u16.to_le_bytes());
    }
    fs::write(&path, bytes).unwrap();
    let cloud = scan::load(&path).unwrap();
    assert_eq!(cloud.source_format, "STL");
    assert_eq!(cloud.declared_count, Some(6));
    assert_eq!(cloud.points.len(), 4);
    assert_eq!(cloud.points.capacity(), cloud.points.len());
    assert_eq!(cloud.rejected_non_finite, 0);
    assert!(cloud.points.contains(&[0.0, 0.0, 0.0]));
    assert!(cloud.points.contains(&[0.0, 0.0, 1.0]));

    let expected = vec![
        [0.0, 0.0, 0.0],
        [0.0, 0.0, 1.0],
        [0.0, 1.0, 0.0],
        [f64::from(0.1_f32), 0.0, 0.0],
    ];
    assert_eq!(cloud.points, expected);

    let non_finite_path = scratch.file("non-finite-triangle.stl");
    let mut non_finite_bytes = vec![0_u8; 80];
    non_finite_bytes.extend_from_slice(&1_u32.to_le_bytes());
    non_finite_bytes.extend_from_slice(&[0_u8; 12]);
    for vertex in [[f32::NAN, 1.0, 2.0], [3.0, 4.0, 5.0], [6.0, 7.0, 8.0]] {
        for coordinate in vertex {
            non_finite_bytes.extend_from_slice(&coordinate.to_le_bytes());
        }
    }
    non_finite_bytes.extend_from_slice(&0_u16.to_le_bytes());
    fs::write(&non_finite_path, non_finite_bytes).unwrap();
    let non_finite_cloud = scan::load(&non_finite_path).unwrap();
    assert_eq!(non_finite_cloud.rejected_non_finite, 1);
    assert_eq!(non_finite_cloud.points.len(), 2);

    fs::write(scratch.file("truncated.stl"), b"not an STL").unwrap();
    assert!(scan::load(&scratch.file("truncated.stl")).is_err());
}

#[test]
fn ascii_and_both_binary_ply_encodings_load_same_finite_points() {
    let scratch = Scratch::new();
    for format in ["ascii", "binary_little_endian", "binary_big_endian"] {
        let path = scratch.file(&format!("{format}.ply"));
        write_ply(&path, format);
        let cloud = scan::load(&path).unwrap();
        assert_eq!(
            cloud
                .points
                .iter()
                .map(|p| p.map(f64::to_bits))
                .collect::<Vec<_>>(),
            expected_points()
                .iter()
                .map(|p| p.map(f64::to_bits))
                .collect::<Vec<_>>()
        );
        assert_eq!(cloud.rejected_non_finite, 1);
        assert_eq!(cloud.declared_count, Some(5));
        assert_eq!(cloud.invalid_e57_points, 0);
        assert!(cloud.warnings.is_empty());
    }
}

#[test]
fn ply_declared_vertex_count_mismatch_is_an_error() {
    let scratch = Scratch::new();
    let path = scratch.file("wrong-count.ply");
    let mut bytes = ply_header("ascii", 6).into_bytes();
    for point in expected_points().iter().take(4) {
        bytes.extend_from_slice(format!("{} {} {}\n", point[0], point[1], point[2]).as_bytes());
    }
    bytes.extend_from_slice(b"1 2 3\n");
    fs::write(path, bytes).unwrap();
    assert!(
        scan::load(&scratch.file("wrong-count.ply"))
            .unwrap_err()
            .to_string()
            .contains("vertex")
    );
}

fn assert_bad_ply(name: &str, bytes: Vec<u8>) {
    let scratch = Scratch::new();
    let path = scratch.file(name);
    fs::write(&path, bytes).unwrap();
    let error = scan::load(&path).expect_err("corrupted PLY must be rejected");
    assert!(!error.to_string().is_empty());
}

fn assert_bad_ply_contains(name: &str, bytes: Vec<u8>, expected: &str) {
    let scratch = Scratch::new();
    let path = scratch.file(name);
    fs::write(&path, bytes).unwrap();
    let error = scan::load(&path)
        .expect_err("corrupted PLY must be rejected")
        .to_string();
    assert!(error.contains(expected), "{error}");
}

fn simple_header(format: &str, count: usize) -> Vec<u8> {
    ply_header(format, count).into_bytes()
}

#[test]
fn ply_rejects_all_data_after_declared_elements() {
    let mut float_over_double = simple_header("binary_little_endian", 1);
    float_over_double = String::from_utf8(float_over_double)
        .unwrap()
        .replace("property double", "property float")
        .into_bytes();
    for value in [1.0_f64, 2.0, 3.0] {
        float_over_double.extend_from_slice(&value.to_le_bytes());
    }
    assert_bad_ply("float-over-double.ply", float_over_double);

    let mut binary_over_ascii = simple_header("ascii", 1);
    binary_over_ascii.extend_from_slice(b"1 2 3\n");
    // Rewrite only the declared format; the payload remains ASCII and is malformed binary.
    let binary_over_ascii = String::from_utf8(binary_over_ascii)
        .unwrap()
        .replace("format ascii", "format binary_little_endian")
        .into_bytes();
    assert_bad_ply("binary-over-ascii.ply", binary_over_ascii);

    let mut small_binary = simple_header("binary_little_endian", 1);
    for value in [1.0_f64, 2.0, 3.0, 4.0, 5.0, 6.0] {
        small_binary.extend_from_slice(&value.to_le_bytes());
    }
    assert_bad_ply("small-binary-count.ply", small_binary);

    let mut small_ascii = simple_header("ascii", 1);
    small_ascii.extend_from_slice(b"1 2 3\n4 5 6\n");
    assert_bad_ply("small-ascii-count.ply", small_ascii);

    let mut garbage = simple_header("ascii", 1);
    garbage.extend_from_slice(b"1 2 3\nnot whitespace\n");
    assert_bad_ply("trailing-garbage.ply", garbage);
}

#[test]
fn ply_rejects_duplicate_header_names_and_extra_ascii_columns() {
    let duplicate_property = b"ply\nformat ascii 1.0\nelement vertex 1\nproperty double x\nproperty double x\nproperty double z\nend_header\n1 2 3\n".to_vec();
    assert_bad_ply_contains(
        "duplicate-property.ply",
        duplicate_property,
        "duplicate property",
    );

    let duplicate_crlf_property = b"ply\r\nformat ascii 1.0\r\nelement vertex 1\r\nproperty double x\r\nproperty double x\r\nproperty double z\r\nend_header\r\n1 2 3\r\n".to_vec();
    assert_bad_ply_contains(
        "duplicate-crlf-property.ply",
        duplicate_crlf_property,
        "duplicate property",
    );

    let duplicate_list_property = b"ply\nformat ascii 1.0\nelement face 1\nproperty list uchar int vertex_indices\nproperty list uchar int vertex_indices\nelement vertex 1\nproperty double x\nproperty double y\nproperty double z\nend_header\n3 0 1 2 3 0 1 2\n1 2 3\n".to_vec();
    assert_bad_ply_contains(
        "duplicate-list-property.ply",
        duplicate_list_property,
        "duplicate property",
    );

    let duplicate_element = b"ply\nformat ascii 1.0\nelement vertex 1\nproperty double x\nproperty double y\nproperty double z\nelement vertex 0\nend_header\n1 2 3\n".to_vec();
    assert_bad_ply_contains(
        "duplicate-element.ply",
        duplicate_element,
        "duplicate element",
    );

    let extra_columns = b"ply\nformat ascii 1.0\nelement vertex 1\nproperty double x\nproperty double y\nproperty double z\nend_header\n1 2 3 4\n".to_vec();
    assert_bad_ply("extra-columns.ply", extra_columns);
}

#[test]
fn ply_float_properties_load_and_integer_coordinates_are_rejected() {
    let scratch = Scratch::new();
    let float_path = scratch.file("float-properties.ply");
    fs::write(
        &float_path,
        b"ply\nformat ascii 1.0\nelement vertex 1\nproperty float x\nproperty float y\nproperty float z\nproperty float nx\nproperty float ny\nproperty float nz\nend_header\n1.25 -2.5 3.75 0 0 1\n",
    )
    .unwrap();
    let cloud = scan::load(&float_path).expect("PLY float coordinates and normals are supported");
    assert_eq!(cloud.points, vec![[1.25, -2.5, 3.75]]);
    assert_eq!(cloud.normals, Some(vec![[0.0, 0.0, 1.0]]));

    let integer_path = scratch.file("integer-coordinate.ply");
    fs::write(
        &integer_path,
        b"ply\nformat ascii 1.0\nelement vertex 1\nproperty double x\nproperty double y\nproperty int z\nend_header\n1 2 3\n",
    )
    .unwrap();
    let error = scan::load(&integer_path)
        .expect_err("integer coordinate properties must not be accepted as measured floats");
    assert!(error.to_string().contains("z must be float or double"));
}

#[test]
fn ply_ascii_non_finite_coordinates_after_list_elements_are_counted() {
    let scratch = Scratch::new();
    let path = scratch.file("face-before-nonfinite-vertex.ply");
    fs::write(
        &path,
        b"ply\nformat ascii 1.0\nelement face 1\nproperty list uchar int vertex_indices\nelement vertex 2\nproperty double x\nproperty double y\nproperty double z\nend_header\n3 0 1 2\nnan 2 3\n4 5 6\n",
    )
    .unwrap();
    let cloud = scan::load(&path).expect("non-finite coordinate rows are counted and skipped");
    assert_eq!(cloud.points, vec![[4.0, 5.0, 6.0]]);
    assert_eq!(cloud.rejected_non_finite, 1);
}

#[test]
fn ply_ascii_vertex_list_preserves_following_coordinate_indices() {
    let scratch = Scratch::new();
    let path = scratch.file("vertex-list-before-coordinates.ply");
    fs::write(
        &path,
        b"ply\nformat ascii 1.0\nelement vertex 2\nproperty list uchar int vertex_ids\nproperty double x\nproperty double y\nproperty double z\nend_header\n 3 0 1 2 nan 2 3\n 3 0 1 2 4 5 6\n",
    )
    .unwrap();
    let cloud = scan::load(&path).expect("list length must keep later coordinate indices aligned");
    assert_eq!(cloud.points, vec![[4.0, 5.0, 6.0]]);
    assert_eq!(cloud.rejected_non_finite, 1);
}

#[test]
fn ply_rejects_missing_coordinate_properties() {
    let scratch = Scratch::new();
    let path = scratch.file("missing-z.ply");
    fs::write(
        &path,
        b"ply\nformat ascii 1.0\nelement vertex 1\nproperty double x\nproperty double y\nend_header\n1 2\n",
    )
    .unwrap();
    let error = scan::load(&path).expect_err("every vertex needs x, y and z coordinates");
    assert!(error.to_string().contains("missing z"));
}

#[test]
fn ply_ascii_nan_and_infinity_are_counted_as_rejected_points() {
    let mut bytes = simple_header("ascii", 3);
    bytes.extend_from_slice(b"nan 2 3\n1 inf 3\n4 5 6\n");
    let scratch = Scratch::new();
    let path = scratch.file("non-finite-ascii.ply");
    fs::write(&path, bytes).unwrap();
    let cloud = scan::load(&path).expect("non-finite coordinates should be counted");
    assert_eq!(cloud.points, vec![[4.0, 5.0, 6.0]]);
    assert_eq!(cloud.rejected_non_finite, 2);
}

#[test]
fn ply_ascii_whitespace_after_payload_is_allowed() {
    let mut bytes = simple_header("ascii", 1);
    bytes.extend_from_slice(b"1 2 3\n \t\r\n");
    let scratch = Scratch::new();
    let path = scratch.file("trailing-whitespace.ply");
    fs::write(&path, bytes).unwrap();
    assert_eq!(scan::load(&path).unwrap().points, vec![[1.0, 2.0, 3.0]]);
}

#[test]
fn ply_keeps_face_before_vertex_lists_and_extra_properties() {
    let bytes = b"ply\nformat ascii 1.0\ncomment ordered face before vertices\nelement face 1\nproperty list uchar int vertex_indices\nelement vertex 1\nproperty double x\nproperty double y\nproperty double z\nproperty float confidence\nend_header\n3 0 1 2\n1 2 3 0.75\n";
    let scratch = Scratch::new();
    let path = scratch.file("face-first.ply");
    fs::write(&path, bytes).unwrap();
    assert_eq!(scan::load(&path).unwrap().points, vec![[1.0, 2.0, 3.0]]);
}

#[test]
fn ply_keeps_crlf_comments_and_rejects_zero_or_huge_vertex_counts() {
    let scratch = Scratch::new();
    let crlf = scratch.file("crlf.ply");
    fs::write(
        &crlf,
        b"ply\r\nformat ascii 1.0\r\ncomment CRLF header\r\nelement vertex 1\r\nproperty double x\r\nproperty double y\r\nproperty double z\r\nend_header\r\n1 2 3\r\n",
    )
    .unwrap();
    assert_eq!(scan::load(&crlf).unwrap().points, vec![[1.0, 2.0, 3.0]]);

    let empty = scratch.file("empty.ply");
    fs::write(&empty, simple_header("ascii", 0)).unwrap();
    assert!(scan::load(&empty).is_err());

    let huge = scratch.file("huge-count.ply");
    let mut huge_header = simple_header("ascii", usize::MAX);
    fs::write(&huge, &mut huge_header).unwrap();
    assert!(scan::load(&huge).is_err());
}

#[test]
fn xyz_accepts_three_or_six_columns_and_names_bad_line() {
    let scratch = Scratch::new();
    let valid = scratch.file("valid.xyz");
    fs::write(&valid, "# points\n\n1 2 3\n4,5,6 # comma separated\n").unwrap();
    let cloud = scan::load(&valid).unwrap();
    assert_eq!(cloud.points, vec![[1.0, 2.0, 3.0], [4.0, 5.0, 6.0]]);
    assert_eq!(cloud.normals, None);
    assert!(cloud.warnings.is_empty());
    let with_normals = scratch.file("normals.xyz");
    fs::write(&with_normals, "1 2 3 0 0 1\n4 5 6 1 0 0\n").unwrap();
    assert_eq!(
        scan::load(&with_normals).unwrap().normals,
        Some(vec![[0.0, 0.0, 1.0], [1.0, 0.0, 0.0]])
    );
    let mixed = scratch.file("mixed.xyz");
    fs::write(&mixed, "1 2 3\n4 5 6 0 0 1\n").unwrap();
    let error = scan::load(&mixed).unwrap_err().to_string();
    assert!(
        error.contains("line 2") && error.contains("mixes"),
        "{error}"
    );
    let bad = scratch.file("bad.xyz");
    fs::write(&bad, "1 2 3\nnot a point\n").unwrap();
    let error = scan::load(&bad).unwrap_err().to_string();
    assert!(error.contains("line 2"), "{error}");
}

#[test]
fn xyz_rejects_mixed_decimal_commas_and_whitespace_with_line_number() {
    let scratch = Scratch::new();
    let path = scratch.file("ambiguous.xyz");
    fs::write(&path, "1,2,3\n1,5 2,5 3,5\n").unwrap();
    let error = scan::load(&path).unwrap_err().to_string();
    assert!(error.contains("line 2"), "{error}");
}

#[test]
fn xyz_counts_each_non_finite_point_without_dropping_finite_rows() {
    let scratch = Scratch::new();
    let path = scratch.file("non-finite.xyz");
    fs::write(&path, "nan 2 3\n1 inf 3\n4 5 6\n").unwrap();
    let cloud = scan::load(&path).expect("finite XYZ point remains available");
    assert_eq!(cloud.points, vec![[4.0, 5.0, 6.0]]);
    assert_eq!(cloud.rejected_non_finite, 2);
}

#[test]
fn xyz_accepts_comma_separated_columns_with_spaces() {
    let scratch = Scratch::new();
    let path = scratch.file("csv_spaces.xyz");
    fs::write(&path, "1, 2, 3\n4,\t5, 6\n").unwrap();
    let cloud = scan::load(&path).unwrap();
    assert_eq!(cloud.points, vec![[1.0, 2.0, 3.0], [4.0, 5.0, 6.0]]);
}

#[test]
fn xyz_drops_six_columns_when_any_normal_is_not_unit_length() {
    let scratch = Scratch::new();
    let path = scratch.file("rgb.xyz");
    fs::write(&path, "1 2 3 255 0 0\n4 5 6 0 255 0\n").unwrap();
    let cloud = scan::load(&path).unwrap();
    assert_eq!(cloud.points.len(), 2);
    assert_eq!(cloud.normals, None);
    assert!(cloud.warnings.contains(&"extra columns, not normals"));
}

#[test]
fn ply_drops_zero_length_normals_as_extra_properties() {
    let scratch = Scratch::new();
    let path = scratch.file("zero-normals.ply");
    fs::write(
        &path,
        b"ply\nformat ascii 1.0\nelement vertex 2\nproperty double x\nproperty double y\nproperty double z\nproperty double nx\nproperty double ny\nproperty double nz\nend_header\n1 2 3 0 0 0\n4 5 6 0 0 0\n",
    )
    .unwrap();
    let cloud = scan::load(&path).unwrap();
    assert_eq!(cloud.normals, None);
    assert!(cloud.warnings.contains(&"extra columns, not normals"));
}

#[test]
#[ignore = "large memory regression test; measure with /usr/bin/time -l"]
fn large_binary_ply_loads_two_million_vertices() {
    let scratch = Scratch::new();
    let path = scratch.file("two-million.ply");
    let file = fs::File::create(&path).unwrap();
    let mut writer = BufWriter::new(file);
    writer
        .write_all(ply_header("binary_little_endian", 2_000_000).as_bytes())
        .unwrap();
    for index in 0..2_000_000_u32 {
        let value = f64::from(index);
        for coordinate in [value, value + 1.0, value + 2.0] {
            writer.write_all(&coordinate.to_le_bytes()).unwrap();
        }
    }
    writer.flush().unwrap();
    let cloud = scan::load(&path).unwrap();
    assert_eq!(cloud.points.len(), 2_000_000);
    assert_eq!(
        cloud.points[1_999_999],
        [1_999_999.0, 2_000_000.0, 2_000_001.0]
    );
}

fn e57_record(name: RecordName, ty: RecordDataType) -> Record {
    Record {
        name,
        data_type: ty,
    }
}

fn write_e57(path: &Path) {
    let mut writer = E57Writer::from_file(path, "scan-ingest-test-guid").unwrap();
    let prototype = vec![
        e57_record(
            RecordName::CartesianX,
            RecordDataType::Double {
                min: None,
                max: None,
            },
        ),
        e57_record(
            RecordName::CartesianY,
            RecordDataType::Double {
                min: None,
                max: None,
            },
        ),
        e57_record(
            RecordName::CartesianZ,
            RecordDataType::Double {
                min: None,
                max: None,
            },
        ),
        e57_record(
            RecordName::CartesianInvalidState,
            RecordDataType::Integer { min: 0, max: 2 },
        ),
    ];
    {
        let mut first = writer
            .add_pointcloud("scan-one", prototype.clone())
            .unwrap();
        first
            .add_point(vec![
                RecordValue::Double(1.0),
                RecordValue::Double(0.0),
                RecordValue::Double(0.0),
                RecordValue::Integer(0),
            ])
            .unwrap();
        first
            .add_point(vec![
                RecordValue::Double(f64::NAN),
                RecordValue::Double(0.0),
                RecordValue::Double(0.0),
                RecordValue::Integer(0),
            ])
            .unwrap();
        first
            .add_point(vec![
                RecordValue::Double(0.0),
                RecordValue::Double(0.0),
                RecordValue::Double(0.0),
                RecordValue::Integer(2),
            ])
            .unwrap();
        first.finalize().unwrap();
    }
    {
        let mut second = writer.add_pointcloud("scan-two", prototype).unwrap();
        second.set_transform(Some(Transform {
            rotation: Quaternion {
                w: std::f64::consts::FRAC_1_SQRT_2,
                x: 0.0,
                y: 0.0,
                z: std::f64::consts::FRAC_1_SQRT_2,
            },
            translation: Translation {
                x: 1.0,
                y: 2.0,
                z: 3.0,
            },
        }));
        second
            .add_point(vec![
                RecordValue::Double(1.0),
                RecordValue::Double(0.0),
                RecordValue::Double(0.0),
                RecordValue::Integer(0),
            ])
            .unwrap();
        second.finalize().unwrap();
    }
    writer.finalize().unwrap();
}

#[test]
fn e57_reads_every_scan_applies_pose_and_separates_invalid_from_non_finite() {
    let scratch = Scratch::new();
    let path = scratch.file("scans.e57");
    write_e57(&path);
    let cloud = scan::load(&path).unwrap();
    assert_eq!(cloud.declared_count, Some(4));
    assert_eq!(cloud.points.len(), 2);
    assert_eq!(cloud.invalid_e57_points, 1);
    assert_eq!(cloud.rejected_non_finite, 1);
    assert_eq!(cloud.points[0], [1000.0, 0.0, 0.0]);
    for (actual, expected) in cloud.points[1].iter().zip([1000.0, 3000.0, 3000.0]) {
        assert!((actual - expected).abs() <= 1e-9);
    }
}

#[test]
fn e57_accepts_unit_pose_with_all_quaternion_components_nonzero() {
    let scratch = Scratch::new();
    let path = scratch.file("four-component-pose.e57");
    let mut writer = E57Writer::from_file(&path, "four-component-pose-test-guid").unwrap();
    let prototype = vec![
        e57_record(
            RecordName::CartesianX,
            RecordDataType::Double {
                min: None,
                max: None,
            },
        ),
        e57_record(
            RecordName::CartesianY,
            RecordDataType::Double {
                min: None,
                max: None,
            },
        ),
        e57_record(
            RecordName::CartesianZ,
            RecordDataType::Double {
                min: None,
                max: None,
            },
        ),
    ];
    let mut cloud = writer.add_pointcloud("scan", prototype).unwrap();
    cloud.set_transform(Some(Transform {
        rotation: Quaternion {
            w: 0.5,
            x: 0.5,
            y: 0.5,
            z: 0.5,
        },
        translation: Translation {
            x: 0.0,
            y: 0.0,
            z: 0.0,
        },
    }));
    cloud
        .add_point(vec![
            RecordValue::Double(1.0),
            RecordValue::Double(2.0),
            RecordValue::Double(3.0),
        ])
        .unwrap();
    cloud.finalize().unwrap();
    writer.finalize().unwrap();

    let loaded = scan::load(&path).expect("all four quaternion terms contribute to unit length");
    assert_eq!(loaded.points.len(), 1);
    assert_eq!(loaded.declared_count, Some(1));
    assert!(
        loaded.points[0]
            .iter()
            .all(|coordinate| coordinate.is_finite())
    );
    assert_ne!(loaded.points[0], [1000.0, 2000.0, 3000.0]);
}

#[test]
fn e57_rejects_pose_quaternions_outside_unit_length() {
    let scratch = Scratch::new();
    let path = scratch.file("non-unit-pose.e57");
    let mut writer = E57Writer::from_file(&path, "non-unit-pose-test-guid").unwrap();
    let prototype = vec![
        e57_record(
            RecordName::CartesianX,
            RecordDataType::Double {
                min: None,
                max: None,
            },
        ),
        e57_record(
            RecordName::CartesianY,
            RecordDataType::Double {
                min: None,
                max: None,
            },
        ),
        e57_record(
            RecordName::CartesianZ,
            RecordDataType::Double {
                min: None,
                max: None,
            },
        ),
    ];
    let mut cloud = writer.add_pointcloud("scan", prototype).unwrap();
    cloud.set_transform(Some(Transform {
        rotation: Quaternion {
            w: 2.0,
            x: 0.0,
            y: 0.0,
            z: 0.0,
        },
        translation: Translation {
            x: 0.0,
            y: 0.0,
            z: 0.0,
        },
    }));
    cloud
        .add_point(vec![
            RecordValue::Double(1.0),
            RecordValue::Double(2.0),
            RecordValue::Double(3.0),
        ])
        .unwrap();
    cloud.finalize().unwrap();
    writer.finalize().unwrap();

    let error = scan::load(&path).expect_err("non-unit E57 pose quaternions must be rejected");
    assert!(error.to_string().contains("not unit length"));
}

#[test]
fn unknown_extensions_are_rejected() {
    let scratch = Scratch::new();
    let path = scratch.file("input.csv");
    fs::write(path, "1,2,3").unwrap();
    assert!(
        scan::load(&scratch.file("input.csv"))
            .unwrap_err()
            .to_string()
            .contains("unsupported")
    );
}
