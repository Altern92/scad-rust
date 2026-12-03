use crate::scad_render::Scratch;
use scad_mesh::Point;
use std::{
    collections::HashMap,
    env, fs,
    io::{self, Read, Write},
    path::Path,
    process::{Command, Stdio},
    time::{Duration, Instant},
};

fn copy_mesh_input(source: &Path, destination: &Path) -> io::Result<()> {
    let mut source = fs::File::open(source)?;
    let mut destination = fs::File::create(destination)?;
    let mut buffer = [0; 16 * 1024];
    loop {
        let count = match source.read(&mut buffer) {
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            result => result?,
        };
        if count == 0 {
            return Ok(());
        }
        destination.write_all(&buffer[..count])?;
    }
}

pub(super) struct Refinement {
    pub center: Point,
    pub radius: f64,
    pub step: f64,
}

pub(super) struct Tetrahedra {
    pub points: Vec<Point>,
    pub cells: Vec<[usize; 4]>,
}

fn parse<T: std::str::FromStr>(field: Option<&str>, what: &str) -> Result<T, String> {
    field
        .and_then(|field| field.parse().ok())
        .ok_or_else(|| format!("invalid {what} in Gmsh mesh"))
}

fn parse_msh2(input: &str) -> Result<Tetrahedra, String> {
    let mut lines = input.lines().map(str::trim);
    if lines.next() != Some("$MeshFormat") || lines.next() != Some("2.2 0 8") {
        return Err("Gmsh produced an unsupported mesh format (expected MSH 2.2 ASCII)".into());
    }
    let Some("$Nodes") = lines.find(|line| *line == "$Nodes") else {
        return Err("Gmsh mesh has no node section".into());
    };
    let count: usize = parse(lines.next(), "node count")?;
    let mut points = Vec::<Point>::new();
    let mut nodes = HashMap::<u64, usize>::new();
    for (index, line) in lines.by_ref().take(count).enumerate() {
        let mut fields = line.split_whitespace();
        let tag = parse(fields.next(), "node tag")?;
        let point: Point = [
            parse(fields.next(), "node x")?,
            parse(fields.next(), "node y")?,
            parse(fields.next(), "node z")?,
        ];
        if nodes.insert(tag, index).is_some()
            || !point.iter().all(|coordinate| coordinate.is_finite())
        {
            return Err("Gmsh mesh contains duplicate or non-finite nodes".into());
        }
        points.push(point);
    }
    if points.len() != count || lines.next() != Some("$EndNodes") {
        return Err("Gmsh node section is incomplete".into());
    }
    let Some("$Elements") = lines.find(|line| *line == "$Elements") else {
        return Err("Gmsh mesh has no element section".into());
    };
    let count: usize = parse(lines.next(), "element count")?;
    let mut cells = Vec::new();
    for line in lines.by_ref().take(count) {
        let mut fields = line.split_whitespace();
        fields.next();
        let kind: u32 = parse(fields.next(), "element type")?;
        if kind != 4 {
            continue;
        }
        let number_of_tags: usize = parse(fields.next(), "element tag count")?;
        let mut connectivity = fields.skip(number_of_tags);
        let mut cell = [0; 4];
        for node in &mut cell {
            let tag: u64 = parse(connectivity.next(), "tetrahedron node id")?;
            *node = *nodes
                .get(&tag)
                .ok_or("Gmsh tetrahedron references an unknown node")?;
        }
        cells.push(cell);
    }
    if lines.next() != Some("$EndElements") || cells.is_empty() {
        return Err("Gmsh produced no complete tetrahedra".into());
    }
    // Drop nodes that belong exclusively to an unused lower-dimensional entity.
    let mut remap = vec![None; points.len()];
    let mut used = Vec::new();
    for cell in &mut cells {
        for node in cell {
            *node = *remap[*node].get_or_insert_with(|| {
                let index = used.len();
                used.push(points[*node]);
                index
            });
        }
    }
    Ok(Tetrahedra {
        points: used,
        cells,
    })
}

pub(super) fn generate(
    stl: &Path,
    step: f64,
    refine: Option<&Refinement>,
) -> Result<Tetrahedra, String> {
    let scratch = Scratch::new().map_err(|error| error.to_string())?;
    copy_mesh_input(stl, &scratch.join("model.stl"))
        .map_err(|error| format!("cannot copy STL: {error}"))?;
    let mut geometry = format!(
        r#"Merge "model.stl";
ClassifySurfaces{{40*Pi/180, 1, 1, Pi}};
CreateGeometry;
surfaces() = Surface{{:}};
Surface Loop(1) = {{surfaces()}};
Volume(1) = {{1}};
Mesh.MeshSizeMax = {step};
Mesh.MeshSizeFromCurvature = 0;
Mesh.Algorithm3D = 10;
Mesh.MshFileVersion = 2.2;
Mesh.Binary = 0;
"#
    );
    if let Some(refine) = refine {
        use std::fmt::Write as _;
        let [x, y, z] = refine.center;
        let radius = refine.radius;
        let inner = refine.step;
        write!(&mut geometry, "Field[1] = Ball;\nField[1].XCenter = {x};\nField[1].YCenter = {y};\nField[1].ZCenter = {z};\nField[1].Radius = {radius};\nField[1].VIn = {inner};\nField[1].VOut = {step};\nField[1].Thickness = {radius};\nBackground Field = 1;\nMesh.MeshSizeExtendFromBoundary = 0;\n")
            .map_err(|error| error.to_string())?;
    }
    fs::write(scratch.join("mesh.geo"), geometry).map_err(|error| error.to_string())?;
    let log_file = fs::File::create(scratch.join("gmsh.log")).map_err(|error| error.to_string())?;
    let exe = env::var_os("GMSH").unwrap_or_else(|| "gmsh".into());
    let mut child = Command::new(exe)
        .current_dir(scratch.join("."))
        .args([
            "mesh.geo", "-3", "-format", "msh2", "-o", "mesh.msh", "-v", "2",
        ])
        .stdout(Stdio::null())
        .stderr(Stdio::from(log_file))
        .spawn()
        .map_err(|error| format!("cannot start Gmsh ({error}); install it or set GMSH"))?;
    let start = Instant::now();
    let status = loop {
        if let Some(status) = child.try_wait().map_err(|error| error.to_string())? {
            break status;
        }
        if start.elapsed() >= Duration::from_secs(180) {
            let _ = child.kill();
            let _ = child.wait();
            return Err("Gmsh did not finish within 180 seconds".into());
        }
        std::thread::sleep(Duration::from_millis(25));
    };
    if !status.success() {
        let log = fs::read_to_string(scratch.join("gmsh.log")).unwrap_or_default();
        return Err(format!("Gmsh meshing failed: {}", log.trim()));
    }
    let mesh = fs::read_to_string(scratch.join("mesh.msh"))
        .map_err(|error| format!("cannot read Gmsh mesh: {error}"))?;
    parse_msh2(&mesh)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_tetrahedra_with_sparse_ids_and_drops_unused_surface_nodes() -> Result<(), String> {
        let mesh = parse_msh2(
            "$MeshFormat\n2.2 0 8\n$EndMeshFormat\n$Nodes\n5\n101 0 0 0\n205 1 0 0\n501 0 1 0\n5 0 0 -9\n909 0 0 1\n$EndNodes\n$Elements\n2\n1 2 0 101 205 501\n2 4 2 19 29 101 205 501 909\n$EndElements\n",
        )?;
        assert_eq!(mesh.cells, [[0, 1, 2, 3]]);
        assert_eq!(mesh.points[3], [0.0, 0.0, 1.0]);
        Ok(())
    }
}
