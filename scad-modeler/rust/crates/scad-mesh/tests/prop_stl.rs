//! H2 property tests: the STL reader never panics, and every mesh it returns
//! holds only finite coordinates and in-range face indices, whatever the bytes.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use proptest::prelude::*;
use std::sync::atomic::{AtomicU64, Ordering};

fn load_bytes(bytes: &[u8]) -> std::io::Result<scad_mesh::Mesh> {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let path = std::env::temp_dir().join(format!(
        "scad-prop-stl-{}-{}.stl",
        std::process::id(),
        COUNTER.fetch_add(1, Ordering::Relaxed)
    ));
    std::fs::write(&path, bytes)?;
    let result = scad_mesh::load(&path);
    let _ = std::fs::remove_file(path);
    result
}

fn assert_sound(mesh: &scad_mesh::Mesh) -> Result<(), TestCaseError> {
    for v in &mesh.vertices {
        prop_assert!(v.iter().all(|c| c.is_finite()), "non-finite vertex {v:?}");
    }
    for f in &mesh.faces {
        prop_assert!(
            f.iter().all(|&i| (i as usize) < mesh.vertices.len()),
            "face {f:?} out of range"
        );
    }
    Ok(())
}

/// f32 bit patterns biased towards NaN, infinities and subnormals.
fn coord_bits() -> impl Strategy<Value = u32> {
    prop_oneof![
        any::<u32>(),
        Just(f32::NAN.to_bits()),
        Just(f32::INFINITY.to_bits()),
        Just(f32::NEG_INFINITY.to_bits()),
        Just(1),
        (-100.0f32..100.0).prop_map(f32::to_bits),
    ]
}

fn ascii_token() -> impl Strategy<Value = String> {
    prop_oneof![
        (-1e3f64..1e3).prop_map(|x| format!("{x:?}")),
        Just("nan".to_owned()),
        Just("inf".to_owned()),
        Just("-Infinity".to_owned()),
        Just("1e999".to_owned()),
        Just("5e-324".to_owned()),
        Just("x".to_owned()),
        Just("".to_owned()),
    ]
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(256))]

    #[test]
    fn random_bytes_never_panic(bytes in proptest::collection::vec(any::<u8>(), 0..600)) {
        if let Ok(mesh) = load_bytes(&bytes) {
            assert_sound(&mesh)?;
        }
    }

    /// Binary STL with arbitrary coordinates, a triangle count that may lie and
    /// an optional truncation.
    #[test]
    fn binary_with_lying_count_or_non_finite_coords(
        coords in proptest::collection::vec(coord_bits(), 0..9 * 8),
        lie in -2i64..3,
        cut in 0usize..60,
    ) {
        let n = coords.len() / 9;
        let mut bytes = vec![0u8; 80];
        let count = u32::try_from((n as i64 + lie).max(0)).unwrap_or(0);
        bytes.extend(count.to_le_bytes());
        for tri in coords.as_chunks::<9>().0 {
            bytes.extend([0u8; 12]); // normal
            for bits in tri {
                bytes.extend(bits.to_le_bytes());
            }
            bytes.extend([0u8; 2]);
        }
        bytes.truncate(bytes.len().saturating_sub(cut));
        let result = load_bytes(&bytes);
        let all_finite = coords.iter().all(|b| f32::from_bits(*b).is_finite());
        if lie == 0 && cut == 0 && n > 0 && all_finite {
            prop_assert!(result.is_ok(), "well-formed binary STL rejected: {result:?}");
        }
        if let Ok(mesh) = result {
            assert_sound(&mesh)?;
        }
    }

    #[test]
    fn ascii_with_non_finite_or_bad_tokens(
        solids in proptest::collection::vec(
            proptest::collection::vec(ascii_token(), 0..20), 0..3),
        close in any::<bool>(),
    ) {
        let mut text = String::new();
        for tokens in &solids {
            text.push_str("solid s\n");
            for vertex in tokens.chunks(3) {
                text.push_str(&format!("vertex {}\n", vertex.join(" ")));
            }
            if close {
                text.push_str("endsolid s\n");
            }
        }
        if let Ok(mesh) = load_bytes(text.as_bytes()) {
            assert_sound(&mesh)?;
        }
    }
}
