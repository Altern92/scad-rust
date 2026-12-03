use crate::{Mesh, Point};
use std::{cell::Cell, mem::size_of};

#[derive(Clone, Copy, Default)]
pub struct GeometryStats {
    pub stl_loads: usize,
    pub stl_source_bytes: u64,
    pub decoded_mesh_bytes: usize,
    pub bvh_builds: usize,
}

thread_local! {
    static CURRENT: Cell<Option<GeometryStats>> = const { Cell::new(None) };
}

/// Count operations on the validation thread and leave unrelated callers untouched.
pub fn measure<T>(operation: impl FnOnce() -> T) -> (T, GeometryStats) {
    struct Restore(Option<GeometryStats>);
    impl Drop for Restore {
        fn drop(&mut self) {
            CURRENT.set(self.0);
        }
    }

    let _restore = Restore(CURRENT.replace(Some(GeometryStats::default())));
    let output = operation();
    (output, CURRENT.get().unwrap_or_default())
}

pub(crate) fn record_stl(mesh: &Mesh, file_length: impl FnOnce() -> u64) {
    if let Some(mut stats) = CURRENT.get() {
        stats.stl_loads = stats.stl_loads.saturating_add(1);
        stats.stl_source_bytes = stats.stl_source_bytes.saturating_add(file_length());
        let bytes = mesh
            .vertices
            .len()
            .saturating_mul(size_of::<Point>())
            .saturating_add(mesh.faces.len().saturating_mul(size_of::<[u32; 3]>()));
        stats.decoded_mesh_bytes = stats.decoded_mesh_bytes.saturating_add(bytes);
        CURRENT.set(Some(stats));
    }
}

pub(crate) fn record_bvh() {
    if let Some(mut stats) = CURRENT.get() {
        stats.bvh_builds = stats.bvh_builds.saturating_add(1);
        CURRENT.set(Some(stats));
    }
}
