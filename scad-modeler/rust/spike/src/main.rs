use manifold3d::{Manifold, OpType};
use parry3d_f64::{
    math::{Pose3, Vector},
    query,
    shape::TriMesh,
};
use std::{env, fs::File, path::Path};

fn load(path: &str) -> Result<(Vec<[f64; 3]>, Vec<[u32; 3]>), Box<dyn std::error::Error>> {
    let mesh = stl_io::read_stl(&mut File::open(path)?)?;
    let vertices: Vec<[f64; 3]> = mesh
        .vertices
        .iter()
        .map(|v| [v[0] as f64, v[1] as f64, v[2] as f64])
        .collect();
    let faces = mesh
        .faces
        .iter()
        .map(|f| {
            [
                f.vertices[0] as u32,
                f.vertices[1] as u32,
                f.vertices[2] as u32,
            ]
        })
        .collect();
    Ok((vertices, faces))
}
fn parry_mesh(v: &[[f64; 3]], f: &[[u32; 3]]) -> Result<TriMesh, Box<dyn std::error::Error>> {
    let pts = v.iter().map(|p| Vector::new(p[0], p[1], p[2])).collect();
    Ok(TriMesh::new(pts, f.to_vec())?)
}
fn manifold_mesh(v: &[[f64; 3]], f: &[[u32; 3]]) -> Result<Manifold, Box<dyn std::error::Error>> {
    let props: Vec<f64> = v.iter().flat_map(|p| p.iter().copied()).collect();
    let indices: Vec<u64> = f
        .iter()
        .flat_map(|face| face.iter().map(|i| *i as u64))
        .collect();
    Ok(Manifold::from_mesh_f64(&props, 3, &indices)?)
}
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = env::args().collect();
    if args.len() != 3 {
        eprintln!("usage: scad-geometry-spike <mesh-a.stl> <mesh-b.stl>");
        std::process::exit(2);
    }
    let (va, fa) = load(&args[1])?;
    let (vb, fb) = load(&args[2])?;
    let a = parry_mesh(&va, &fa)?;
    let b = parry_mesh(&vb, &fb)?;
    let iso = Pose3::IDENTITY;
    let distance = query::distance(&iso, &a, &iso, &b)?.distance;
    let contact = query::contact(&iso, &a, &iso, &b, 0.0)?;
    let ma = manifold_mesh(&va, &fa)?;
    let mb = manifold_mesh(&vb, &fb)?;
    let intersection = ma.boolean(&mb, OpType::Intersect);
    println!(
        "a={} vertices={} triangles={} b={} vertices={} triangles={}",
        Path::new(&args[1]).display(),
        va.len(),
        fa.len(),
        Path::new(&args[2]).display(),
        vb.len(),
        fb.len()
    );
    println!(
        "parry_distance={distance:.12} contact={}",
        contact.is_some()
    );
    println!(
        "manifold_a_volume={:.12} manifold_b_volume={:.12} manifold_intersection_volume={:.12}",
        ma.volume(),
        mb.volume(),
        intersection.volume()
    );
    Ok(())
}
