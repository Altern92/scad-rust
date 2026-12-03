use scad_mesh::{
    Mesh, Point,
    boolean::PreparedSolid,
    query::{QueryError, QueryMesh},
};
use std::{
    cell::{Cell, OnceCell},
    collections::BTreeMap,
    io,
    mem::size_of,
    path::{Path, PathBuf},
    rc::Rc,
};

const CAPACITY_BYTES: usize = 64 * 1024 * 1024;

#[derive(Default)]
pub(crate) struct MeshAssets {
    meshes: BTreeMap<PathBuf, MeshAsset>,
    bytes: Cell<usize>,
}

struct MeshAsset {
    mesh: Rc<Mesh>,
    query: OnceCell<Rc<QueryMesh>>,
    prepared: OnceCell<Result<Rc<PreparedSolid>, String>>,
}

fn bytes(mesh: &Mesh) -> usize {
    mesh.vertices
        .capacity()
        .saturating_mul(size_of::<Point>())
        .saturating_add(mesh.faces.capacity().saturating_mul(size_of::<[u32; 3]>()))
}

fn query_bytes(mesh: &Mesh) -> usize {
    // Parry copies the triangle arrays and stores a binary BVH. Reserve two
    // node allowances per face when admitting an index to the shared budget.
    bytes(mesh).saturating_add(mesh.faces.len().saturating_mul(192))
}

impl MeshAssets {
    pub(crate) fn load(&mut self, path: &Path) -> io::Result<Rc<Mesh>> {
        if let Some(mesh) = self.meshes.get(path) {
            return Ok(Rc::clone(&mesh.mesh));
        }
        let mesh = Rc::new(scad_mesh::load(path)?);
        let used = self.bytes.get().saturating_add(bytes(&mesh));
        if !mesh.faces.is_empty() && used <= CAPACITY_BYTES {
            self.meshes.insert(
                path.to_owned(),
                MeshAsset {
                    mesh: Rc::clone(&mesh),
                    query: OnceCell::new(),
                    prepared: OnceCell::new(),
                },
            );
            self.bytes.set(used);
        }
        Ok(mesh)
    }

    pub(crate) fn get(&self, path: &Path) -> Option<&Mesh> {
        self.meshes.get(path).map(|asset| asset.mesh.as_ref())
    }

    pub(crate) fn query(&self, path: &Path, mesh: &Mesh) -> Result<Rc<QueryMesh>, QueryError> {
        let asset = self.meshes.get(path);
        if let Some(query) = asset.and_then(|asset| asset.query.get()) {
            return Ok(Rc::clone(query));
        }
        let query = Rc::new(QueryMesh::new(mesh)?);
        let used = self.bytes.get().saturating_add(query_bytes(mesh));
        if let Some(asset) = asset
            && used <= CAPACITY_BYTES
        {
            let _ = asset.query.set(Rc::clone(&query));
            self.bytes.set(used);
        }
        Ok(query)
    }

    pub(crate) fn prepared(&self, path: &Path, mesh: &Mesh) -> Result<Rc<PreparedSolid>, String> {
        let Some(asset) = self.meshes.get(path) else {
            return PreparedSolid::new(mesh)
                .map(Rc::new)
                .map_err(|error| error.to_string());
        };
        asset
            .prepared
            .get_or_init(|| {
                PreparedSolid::new(mesh)
                    .map(Rc::new)
                    .map_err(|error| error.to_string())
            })
            .as_ref()
            .map(Rc::clone)
            .map_err(String::clone)
    }

    pub(crate) fn invalidate(&mut self, path: &Path) {
        if let Some(asset) = self.meshes.remove(path) {
            let charge =
                bytes(&asset.mesh) + asset.query.get().map_or(0, |_| query_bytes(&asset.mesh));
            self.bytes.set(self.bytes.get() - charge);
        }
    }
}
