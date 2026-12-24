use super::{
    Selector,
    element::{self, QuadraticMesh},
    mesh::Tetrahedra,
    solve::{self, Level, StressProbe},
};
use scad_mesh::Point;
use serde_json::Value;
use std::{
    collections::BTreeMap,
    env, fs,
    path::Path,
    process::{Command, Stdio},
    thread,
    time::{Duration, Instant},
};

fn ccx_element_order(cell: &[usize; 10]) -> [usize; 10] {
    // CalculiX User's Manual §6.2.7, Fig. 63: corners 1..4; midsides 1-2, 2-3, 3-1,
    // 1-4, 2-4, 3-4 (https://www.dhondt.de/ccx_2.19.pdf, C3D10 numbering figure).
    [
        cell[0], cell[1], cell[2], cell[3], cell[4], cell[7], cell[5], cell[6], cell[8], cell[9],
    ]
}

pub(super) fn orient_positive(linear: &mut Tetrahedra) {
    for cell in &mut linear.cells {
        let [a, b, c, d] = cell.map(|node| linear.points[node]);
        let determinant = element::dot(
            element::subtract(b, a),
            element::cross(element::subtract(c, a), element::subtract(d, a)),
        );
        if determinant < 0.0 {
            cell.swap(0, 1);
        }
    }
}

fn write_input(
    mesh: &QuadraticMesh,
    young: f64,
    poisson: f64,
    fixed: &[Value],
    loads: &[Value],
    thermal: Option<super::ThermalLoad>,
) -> Result<(String, solve::Near, Point), String> {
    let mut out = String::from("*HEADING\nscad-check CalculiX adapter\n*NODE\n");
    for (i, p) in mesh.points.iter().enumerate() {
        use std::fmt::Write as _;
        writeln!(
            &mut out,
            "{}, {:.12e}, {:.12e}, {:.12e}",
            i + 1,
            p[0],
            p[1],
            p[2]
        )
        .map_err(|e| e.to_string())?;
    }
    out.push_str("*ELEMENT, TYPE=C3D10, ELSET=EALL\n");
    for (i, cell) in mesh.cells.iter().enumerate() {
        use std::fmt::Write as _;
        let order = ccx_element_order(cell)
            .map(|node| (node + 1).to_string())
            .join(", ");
        writeln!(&mut out, "{}, {order}", i + 1).map_err(|e| e.to_string())?;
    }
    if let Some(thermal) = &thermal {
        use std::fmt::Write as _;
        out.push_str("*NSET, NSET=NALL, GENERATE\n1, ");
        writeln!(&mut out, "{}", mesh.points.len()).map_err(|e| e.to_string())?;
        let initial_k = thermal.initial_c + 273.15;
        writeln!(
            &mut out,
            "*INITIAL CONDITIONS, TYPE=TEMPERATURE\nNALL, {initial_k:.12e}"
        )
        .map_err(|e| e.to_string())?;
    }
    use std::fmt::Write as _;
    if thermal.as_ref().is_some_and(super::thermal_is_orthotropic) {
        // ccx returns garbage displacements (~1e3 mm) for *EXPANSION,TYPE=ORTHO with an isotropic
        // *ELASTIC card; the same material as orthotropic engineering constants is exact.
        let shear = young / (2.0 * (1.0 + poisson));
        writeln!(
            &mut out,
            "*MATERIAL, NAME=MAT\n*ELASTIC, TYPE=ENGINEERING CONSTANTS\n{young:.12e}, {young:.12e}, {young:.12e}, {poisson:.12e}, {poisson:.12e}, {poisson:.12e}, {shear:.12e}, {shear:.12e}\n{shear:.12e}"
        )
        .map_err(|e| e.to_string())?;
    } else {
        out.push_str("*MATERIAL, NAME=MAT\n*ELASTIC\n");
        writeln!(&mut out, "{young:.12e}, {poisson:.12e}").map_err(|e| e.to_string())?;
    }
    if let Some(thermal) = &thermal {
        let zero = thermal.initial_c + 273.15;
        if thermal.alpha[0].to_bits() == thermal.alpha[1].to_bits()
            && thermal.alpha[1].to_bits() == thermal.alpha[2].to_bits()
        {
            writeln!(
                &mut out,
                "*EXPANSION, ZERO={zero:.12e}\n{:.12e}",
                thermal.alpha[0]
            )
            .map_err(|e| e.to_string())?;
        } else {
            // CalculiX 2.23 manual §7.57 says: “Following line for TYPE=ORTHO: α11, α22,
            // α33, Temperature.” This expansion card needs no *ORIENTATION entry.
            writeln!(
                &mut out,
                "*EXPANSION, TYPE=ORTHO, ZERO={zero:.12e}\n{:.12e}, {:.12e}, {:.12e}, {zero:.12e}",
                thermal.alpha[0], thermal.alpha[1], thermal.alpha[2]
            )
            .map_err(|e| e.to_string())?;
        }
    }
    out.push_str("*SOLID SECTION, ELSET=EALL, MATERIAL=MAT\n,\n*BOUNDARY\n");
    let mut boundary = BTreeMap::<(usize, usize), ()>::new();
    let mut near = solve::Near::default();
    for selector in fixed {
        let region = Selector::parse(selector)?;
        let dofs = solve::selected_components(selector)?;
        let mut count = 0;
        let mut support = Vec::new();
        for (node, &point) in mesh.points.iter().enumerate() {
            if region.contains(point) {
                support.push(point);
                for (axis, selected) in dofs.iter().enumerate() {
                    if *selected {
                        boundary.insert((node, axis), ());
                        count += 1;
                    }
                }
            }
        }
        if count == 0 {
            return Err("fixed selector selects no displacement DOF".into());
        }
        near.supports.push(support);
    }
    for ((node, axis), ()) in boundary {
        writeln!(&mut out, "{}, {}, {}", node + 1, axis + 1, axis + 1)
            .map_err(|e| e.to_string())?;
    }

    let mut nodal_loads = BTreeMap::<usize, Point>::new();
    // Both point forces and pressure are written as equivalent CLOAD values on the selected
    // quadratic face midside nodes; this matches the internal solver's face integration.
    let pressure_normals = if loads.iter().any(|load| load.get("pressure_mpa").is_some()) {
        Some(solve::boundary_outward_normals(mesh)?)
    } else {
        None
    };
    for load in loads {
        let region = Selector::parse(load)?;
        let force = load.get("force_N").and_then(super::point);
        let pressure = load
            .get("pressure_mpa")
            .and_then(|v| scad_core::num::finite(v, "pressure_mpa").ok());
        let selected = mesh
            .boundary
            .iter()
            .enumerate()
            .filter_map(|(i, face)| {
                let corners = [
                    mesh.points[face[0]],
                    mesh.points[face[1]],
                    mesh.points[face[2]],
                ];
                let center =
                    std::array::from_fn(|a| corners.iter().map(|p| p[a]).sum::<f64>() / 3.0);
                region
                    .contains_boundary_face(center, corners)
                    .then_some((i, face, corners))
            })
            .collect::<Vec<_>>();
        if selected.is_empty() {
            return Err("load selector selects no boundary face".into());
        }
        near.loads.extend(
            selected
                .iter()
                .flat_map(|(_, face, _)| face[..3].iter().map(|node| mesh.points[*node])),
        );
        let total_area: f64 = selected
            .iter()
            .map(|(_, _, c)| {
                element::dot(
                    element::cross(element::subtract(c[1], c[0]), element::subtract(c[2], c[0])),
                    element::cross(element::subtract(c[1], c[0]), element::subtract(c[2], c[0])),
                )
                .sqrt()
                    * 0.5
            })
            .sum();
        if !total_area.is_finite() || total_area <= 0.0 {
            return Err("load selector intersects a degenerate boundary face".into());
        }
        for (face_index, face, corners) in selected {
            let area = element::dot(
                element::cross(
                    element::subtract(corners[1], corners[0]),
                    element::subtract(corners[2], corners[0]),
                ),
                element::cross(
                    element::subtract(corners[1], corners[0]),
                    element::subtract(corners[2], corners[0]),
                ),
            )
            .sqrt()
                * 0.5;
            let traction = if let Some(force) = force {
                force.map(|v| v * area / (3.0 * total_area))
            } else {
                let normal = *pressure_normals
                    .as_ref()
                    .and_then(|n| n.get(face_index))
                    .ok_or("pressure boundary normal is unavailable")?;
                solve::pressure_traction(normal, pressure.ok_or("invalid pressure_mpa")?, area)
            };
            for node in &face[3..6] {
                let entry = nodal_loads.entry(*node).or_insert([0.0; 3]);
                for axis in 0..3 {
                    entry[axis] += traction[axis];
                }
            }
        }
    }
    out.push_str("*STEP\n*STATIC\n1., 1., 1e-8, 1.\n");
    if let Some(thermal) = &thermal {
        writeln!(
            &mut out,
            "*TEMPERATURE\nNALL, {:.12e}",
            thermal.final_c + 273.15
        )
        .map_err(|e| e.to_string())?;
    }
    out.push_str("*CLOAD\n");
    let applied_force =
        std::array::from_fn(|axis| nodal_loads.values().map(|force| force[axis]).sum());
    for (node, force) in nodal_loads {
        for (axis, value) in force.iter().enumerate() {
            if *value != 0.0 {
                writeln!(&mut out, "{}, {}, {:.12e}", node + 1, axis + 1, value)
                    .map_err(|e| e.to_string())?;
            }
        }
    }
    out.push_str("*NODE FILE\nU\n*EL FILE\nS\n*END STEP\n");
    Ok((out, near, applied_force))
}

fn number(text: &str) -> Option<f64> {
    text.replace(['D', 'd'], "E")
        .parse()
        .ok()
        .filter(|v: &f64| v.is_finite())
}

fn frd_record(line: &str) -> Option<(usize, Vec<f64>)> {
    let fields = line.trim().strip_prefix("-1")?.as_bytes();
    if fields.len() < 10 {
        return None;
    }
    let id = std::str::from_utf8(&fields[..10])
        .ok()?
        .trim()
        .parse::<usize>()
        .ok()?
        .checked_sub(1)?;
    let values = fields[10..]
        .chunks(12)
        .filter_map(|chunk| {
            std::str::from_utf8(chunk)
                .ok()
                .and_then(|value| number(value.trim()))
        })
        .collect();
    Some((id, values))
}

fn parse_frd(
    path: &Path,
    mesh: &QuadraticMesh,
    singular: f64,
    near: &solve::Near,
    applied_force: Point,
    probe: Option<StressProbe>,
) -> Result<Level, String> {
    let text =
        fs::read_to_string(path).map_err(|e| format!("CalculiX produced no FRD results: {e}"))?;
    let mut mode = "";
    let mut displacement = BTreeMap::<usize, Point>::new();
    let mut stress = BTreeMap::<usize, [f64; 6]>::new();
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with("-4 ") {
            mode = trimmed.split_whitespace().nth(1).unwrap_or("");
            continue;
        }
        if !trimmed.starts_with("-1 ") {
            continue;
        }
        let Some((id, vals)) = frd_record(trimmed) else {
            continue;
        };
        if mode == "DISP" && vals.len() >= 3 {
            displacement.insert(id, [vals[0], vals[1], vals[2]]);
        }
        if mode == "STRESS" && vals.len() >= 6 {
            stress.insert(id, [vals[0], vals[1], vals[2], vals[3], vals[4], vals[5]]);
        }
    }
    if displacement.is_empty() || stress.is_empty() {
        return Err("CalculiX FRD has no displacement or stress field".into());
    }
    let vm = |s: [f64; 6]| {
        (((s[0] - s[1]).powi(2)
            + (s[1] - s[2]).powi(2)
            + (s[2] - s[0]).powi(2)
            + 6.0 * (s[3].powi(2) + s[4].powi(2) + s[5].powi(2)))
            * 0.5)
            .sqrt()
    };
    let mut max_u = 0.0;
    let mut u_at = [0.0; 3];
    for (id, p) in mesh.points.iter().enumerate().take(mesh.corner_count) {
        if let Some(u) = displacement.get(&id) {
            let mag = element::dot(*u, *u).sqrt();
            if mag > max_u {
                max_u = mag;
                u_at = *p;
            }
        }
    }
    let mut max_s = 0.0;
    let mut excluded_peak = 0.0_f64;
    let mut s_at = [0.0; 3];
    let mut eligible = 0;
    let mut judged = Vec::new();
    for (id, s) in stress.iter().filter(|(id, _)| **id < mesh.corner_count) {
        let p = *mesh
            .points
            .get(*id)
            .ok_or("CalculiX FRD references an unknown node")?;
        if near.distance(p) < singular {
            excluded_peak = excluded_peak.max(vm(*s));
            continue;
        }
        let value = vm(*s);
        judged.push((p, value));
        if value > max_s {
            max_s = value;
            s_at = p;
        }
        eligible += 1;
    }
    if eligible == 0 || !max_u.is_finite() || !max_s.is_finite() {
        return Err("CalculiX returned no finite eligible result".into());
    }
    let stress_probe = probe.and_then(|query| {
        let (point_target, plane_target, component) = match query {
            StressProbe::Point(p, c) => (Some(p), None, c),
            StressProbe::XPlane(x, c) => (None, Some(x), c),
        };
        let eligible_stress = stress
            .iter()
            .filter(|(id, _)| **id < mesh.corner_count)
            .filter(|(id, _)| near.distance(mesh.points[**id]) >= singular)
            .collect::<Vec<_>>();
        let closest = eligible_stress
            .iter()
            .filter_map(|(id, _)| {
                mesh.points.get(**id).map(|p| {
                    point_target.map_or_else(
                        || (p[0] - plane_target.unwrap_or_default()).abs(),
                        |target| {
                            element::dot(
                                element::subtract(*p, target),
                                element::subtract(*p, target),
                            )
                            .sqrt()
                        },
                    )
                })
            })
            .fold(f64::INFINITY, f64::min);
        eligible_stress
            .iter()
            .filter_map(|(id, s)| {
                let p = *mesh.points.get(**id)?;
                let d = point_target.map_or_else(
                    || (p[0] - plane_target.unwrap_or_default()).abs(),
                    |target| {
                        element::dot(element::subtract(p, target), element::subtract(p, target))
                            .sqrt()
                    },
                );
                (d <= closest + 1e-9).then_some(match component {
                    element::StressComponent::VonMises => vm(**s),
                    element::StressComponent::Xx => s[0],
                    element::StressComponent::Yy => s[1],
                    element::StressComponent::Zz => s[2],
                    element::StressComponent::Xy => s[3],
                    element::StressComponent::Yz => s[4],
                    element::StressComponent::Zx => s[5],
                })
            })
            .reduce(f64::max)
    });
    let mesh_volume = mesh
        .cells
        .iter()
        .map(|cell| {
            element::barycentric_gradients([
                mesh.points[cell[0]],
                mesh.points[cell[1]],
                mesh.points[cell[2]],
                mesh.points[cell[3]],
            ])
            .map(|(_, v)| v)
        })
        .collect::<Result<Vec<_>, _>>()?
        .iter()
        .sum();
    Ok(Level {
        dofs: mesh.points.len() * 3,
        element_count: mesh.cells.len(),
        mesh_volume,
        stress: max_s,
        stress_at: s_at,
        excluded_peak,
        singular_mm: singular,
        support_stress: near.support_stress(&judged, singular),
        stress_probe,
        displacement: max_u,
        displacement_at: u_at,
        applied_force_n: applied_force,
        displacements: displacement,
    })
}

#[allow(clippy::too_many_arguments)]
pub(super) fn level(
    mesh: &QuadraticMesh,
    young: f64,
    poisson: f64,
    fixed: &[Value],
    loads: &[Value],
    thermal: Option<super::ThermalLoad>,
    singular: f64,
    probe: Option<StressProbe>,
) -> Result<Level, String> {
    let scratch = crate::scad_render::Scratch::new().map_err(|e| e.to_string())?;
    let (input, near, applied_force) = write_input(mesh, young, poisson, fixed, loads, thermal)?;
    fs::write(scratch.join("model.inp"), input).map_err(|e| e.to_string())?;
    let exe = env::var_os("CCX").unwrap_or_else(|| "ccx".into());
    let log_path = scratch.join("ccx.log");
    let log = fs::File::create(&log_path).map_err(|e| e.to_string())?;
    let error_log = log.try_clone().map_err(|e| e.to_string())?;
    let mut child = Command::new(exe)
        .current_dir(scratch.join("."))
        .arg("model")
        .stdin(Stdio::null())
        .stdout(Stdio::from(log))
        .stderr(Stdio::from(error_log))
        .spawn()
        .map_err(|e| format!("cannot start ccx: {e}"))?;
    let start = Instant::now();
    loop {
        if let Some(status) = child.try_wait().map_err(|e| e.to_string())? {
            if !status.success() {
                let log = fs::read(&log_path).unwrap_or_default();
                let dat = fs::read(scratch.join("model.dat")).unwrap_or_default();
                return Err(format!(
                    "CalculiX returned {status}; log tail: {}; .dat tail: {}",
                    tail(&log),
                    tail(&dat)
                ));
            }
            break;
        }
        if start.elapsed() > Duration::from_secs(300) {
            let _ = child.kill();
            let _ = child.wait();
            let log = fs::read(&log_path).unwrap_or_default();
            return Err(format!(
                "CalculiX timed out after 300 s; log tail: {}",
                tail(&log)
            ));
        }
        thread::sleep(Duration::from_millis(25));
    }
    parse_frd(
        &scratch.join("model.frd"),
        mesh,
        singular,
        &near,
        applied_force,
        probe,
    )
    .map_err(|e| {
        let log = fs::read(scratch.join("model.dat")).unwrap_or_default();
        format!("{e}; ccx log tail: {}", tail(&log))
    })
}

fn tail(bytes: &[u8]) -> String {
    let text = String::from_utf8_lossy(bytes);
    text.lines()
        .rev()
        .take(12)
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect::<Vec<_>>()
        .join(" | ")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn thermal_test_mesh() -> QuadraticMesh {
        QuadraticMesh::from_linear(
            Tetrahedra {
                points: vec![
                    [0.0, 0.0, 0.0],
                    [1.0, 0.0, 0.0],
                    [0.0, 1.0, 0.0],
                    [0.0, 0.0, 8.0],
                ],
                cells: vec![[0, 1, 2, 3]],
            },
            100,
        )
        .unwrap()
    }

    fn relative_error(measured: f64, target: f64) -> f64 {
        (measured - target).abs() / target.abs()
    }

    #[test]
    fn gmsh_calculix_c_shape_slot_gap_grows_by_analytic_thermal_expansion() {
        let gmsh = env::var_os("GMSH").unwrap_or_else(|| "gmsh".into());
        let ccx = env::var_os("CCX").unwrap_or_else(|| "ccx".into());
        let openscad = env::var_os("OPENSCAD").unwrap_or_else(|| "openscad".into());
        let gmsh_ready = Command::new(&gmsh)
            .arg("--version")
            .output()
            .is_ok_and(|o| o.status.success());
        let ccx_ready = Command::new(&ccx).arg("-v").output().is_ok_and(|o| {
            String::from_utf8_lossy(&o.stdout).contains("Version")
                || String::from_utf8_lossy(&o.stderr).contains("Version")
        });
        let openscad_ready = Command::new(&openscad)
            .arg("--version")
            .output()
            .is_ok_and(|o| o.status.success());
        if !(gmsh_ready && ccx_ready && openscad_ready) {
            assert_ne!(
                env::var("SCAD_TEST_REQUIRE_TOOLS").as_deref(),
                Ok("1"),
                "OpenSCAD, Gmsh and CalculiX are required"
            );
            eprintln!("SKIP C-shape thermal gap: OpenSCAD, Gmsh or CalculiX is missing");
            return;
        }
        let root = env::temp_dir().join(format!("ccx-thermal-gap-{}", std::process::id()));
        fs::create_dir_all(&root).unwrap();
        let stl = root.join("c_shape.stl");
        let source = root.join("c_shape.scad");
        fs::write(
            &source,
            "difference(){ cube([20,10,10]); translate([9,2,-1]) cube([2,9,12]); }\n",
        )
        .unwrap();
        let rendered = Command::new(openscad)
            .args(["-o"])
            .arg(&stl)
            .arg(&source)
            .output()
            .unwrap();
        assert!(
            rendered.status.success(),
            "{}",
            String::from_utf8_lossy(&rendered.stderr)
        );

        let gap = super::super::ThermalGap {
            a: Selector::parse(&serde_json::json!({"box":[[9,2,0],[9,10,10]],"tol":1e-6})).unwrap(),
            b: Selector::parse(&serde_json::json!({"box":[[11,2,0],[11,10,10]],"tol":1e-6}))
                .unwrap(),
            axis: 0,
            min_mm: None,
            max_mm: None,
        };
        for alpha in [[96e-6; 3], [96e-6, 99e-6, 74.36e-6]] {
            let thermal = super::super::ThermalLoad {
                initial_c: 20.0,
                final_c: 30.0,
                alpha,
                tg_c: None,
                profile: None,
            };
            let supports = [
                serde_json::json!({"box":[[0,0,0],[0,0,0]],"tol":1e-8,"dof":"xyz"}),
                serde_json::json!({"box":[[20,0,0],[20,0,0]],"tol":1e-8,"dof":"yz"}),
                serde_json::json!({"box":[[0,10,0],[0,10,0]],"tol":1e-8,"dof":"z"}),
            ];
            for h in [2.5, 1.25] {
                let mut linear = crate::fea::mesh::generate(&stl, h, None).unwrap();
                orient_positive(&mut linear);
                let model = QuadraticMesh::from_linear(linear, 200_000).unwrap();
                let result = level(
                    &model,
                    210_000.0,
                    0.3,
                    &supports,
                    &[],
                    Some(thermal.clone()),
                    0.0,
                    None,
                )
                .unwrap();
                let (initial, final_gap) =
                    super::super::thermal_gap(&model.points, &result.displacements, &gap).unwrap();
                let change = final_gap - initial;
                let expected = 0.001920;
                eprintln!(
                    "alpha={alpha:?} h={h}: initial gap={initial:.9} final={final_gap:.9} change={change:.9} expected={expected:.9}"
                );
                assert!((initial - 2.0).abs() < 1e-6, "initial gap {initial}");
                assert!(
                    relative_error(change, expected) <= 1e-3,
                    "alpha={alpha:?}, h={h}: gap change {change}, expected {expected}"
                );
            }
        }
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn gmsh_free_cube_validates_isotropic_and_orthotropic_thermal_growth_on_all_axes() {
        let gmsh = env::var_os("GMSH").unwrap_or_else(|| "gmsh".into());
        let ccx = env::var_os("CCX").unwrap_or_else(|| "ccx".into());
        let available = |exe: &std::ffi::OsStr, arg: &str| {
            Command::new(exe)
                .arg(arg)
                .output()
                .is_ok_and(|output| output.status.success())
        };
        let openscad = env::var_os("OPENSCAD").unwrap_or_else(|| "openscad".into());
        if !available(&gmsh, "--version")
            // ccx -v exits nonzero on some builds; detect it by the banner like the other ccx tests.
            || !Command::new(&ccx).arg("-v").output().is_ok_and(|output| {
                String::from_utf8_lossy(&output.stdout).contains("Version")
                    || String::from_utf8_lossy(&output.stderr).contains("Version")
            })
            || !available(&openscad, "--version")
        {
            assert_ne!(env::var("SCAD_TEST_REQUIRE_TOOLS").as_deref(), Ok("1"));
            eprintln!("SKIP orthotropic thermal cube: OpenSCAD, Gmsh or CalculiX is missing");
            return;
        }
        let root = env::temp_dir().join(format!("ccx-ortho-cube-{}", std::process::id()));
        fs::create_dir_all(&root).unwrap();
        let stl = root.join("cube.stl");
        let source = root.join("cube.scad");
        fs::write(&source, "cube([10,10,10]);\n").unwrap();
        let rendered = Command::new(openscad)
            .args(["-o"])
            .arg(&stl)
            .arg(&source)
            .output()
            .expect("render cube STL");
        assert!(
            rendered.status.success(),
            "{}",
            String::from_utf8_lossy(&rendered.stderr)
        );

        for alpha in [[96e-6; 3], [96e-6, 99e-6, 74.36e-6]] {
            let thermal = super::super::ThermalLoad {
                initial_c: 20.0,
                final_c: 30.0,
                alpha,
                tg_c: None,
                profile: None,
            };
            let supports = [
                serde_json::json!({"box":[[0,0,0],[0,0,0]],"tol":1e-8,"dof":"xyz"}),
                serde_json::json!({"box":[[10,0,0],[10,0,0]],"tol":1e-8,"dof":"yz"}),
                serde_json::json!({"box":[[0,10,0],[0,10,0]],"tol":1e-8,"dof":"z"}),
            ];
            for h in [5.0, 2.5] {
                let mut linear = crate::fea::mesh::generate(&stl, h, None).unwrap();
                orient_positive(&mut linear);
                let model = QuadraticMesh::from_linear(linear, 200_000).unwrap();
                let result = level(
                    &model,
                    210_000.0,
                    0.3,
                    &supports,
                    &[],
                    Some(thermal.clone()),
                    0.0,
                    None,
                )
                .unwrap();
                for axis in 0..3 {
                    let mean_displacement = |at_high: bool| {
                        let mut sum = 0.0;
                        let mut count = 0usize;
                        for (node, point) in model.points.iter().enumerate() {
                            if (point[axis] - if at_high { 10.0 } else { 0.0 }).abs() < 1e-7 {
                                sum += result.displacements[&node][axis];
                                count += 1;
                            }
                        }
                        assert!(count > 0, "no nodes on axis {axis} face at h={h}");
                        sum / count as f64
                    };
                    let growth = mean_displacement(true) - mean_displacement(false);
                    let expected = alpha[axis] * 10.0 * 10.0;
                    eprintln!(
                        "alpha={alpha:?} h={h}: axis {axis} growth={growth:.9} mm expected={expected:.9} mm relative_error={:.3e}",
                        relative_error(growth, expected)
                    );
                    assert!(
                        relative_error(growth, expected) <= 1e-3,
                        "h={h}: axis {axis} growth {growth}, expected {expected}"
                    );
                }
                eprintln!("h={h}: max von Mises stress={:.6} MPa", result.stress);
                assert!(
                    result.stress < 0.01,
                    "h={h}: free cube stress {} MPa",
                    result.stress
                );
            }
        }
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn calculix_thermal_free_and_axially_fixed_bars_match_analytic_references() {
        let ccx = env::var_os("CCX").unwrap_or_else(|| "ccx".into());
        if !Command::new(&ccx).arg("-v").output().is_ok_and(|output| {
            String::from_utf8_lossy(&output.stdout).contains("Version")
                || String::from_utf8_lossy(&output.stderr).contains("Version")
        }) {
            assert_ne!(
                env::var("SCAD_TEST_REQUIRE_TOOLS").as_deref(),
                Ok("1"),
                "CalculiX is required"
            );
            eprintln!("SKIP thermal CalculiX benchmarks: ccx is missing");
            return;
        }
        let thermal = super::super::ThermalLoad {
            initial_c: 19.85,
            final_c: 226.85,
            alpha: [1e-6; 3],
            tg_c: None,
            profile: None,
        };
        let free_fixed = [
            serde_json::json!({"plane":"z","at":0,"tol":1e-9,"dof":"z"}),
            serde_json::json!({"box":[[0,0,0],[0,0,0]],"tol":1e-9,"dof":"xy"}),
        ];
        let free = level(
            &thermal_test_mesh(),
            210_000.0,
            0.3,
            &free_fixed,
            &[],
            Some(thermal.clone()),
            0.0,
            Some(StressProbe::Point(
                [0.0, 0.0, 8.0],
                super::super::element::StressComponent::Zz,
            )),
        )
        .unwrap();
        let free_reference_mm = 1.656e-3;
        let d_length = free.displacements[&3][2];
        assert!(
            relative_error(d_length, free_reference_mm) <= 0.01,
            "free bar dL {d_length}, expected {free_reference_mm}"
        );
        assert!(
            free.stress_probe.unwrap().abs() < 0.01,
            "free bar stress {:?}",
            free.stress_probe
        );
        assert!(
            relative_error(free.displacement, 1.8e-3) > 0.01,
            "wrong free-bar reference unexpectedly passed"
        );

        let fixed = [
            free_fixed[0].clone(),
            serde_json::json!({"plane":"z","at":8,"tol":1e-9,"dof":"z"}),
            free_fixed[1].clone(),
        ];
        let restrained = level(
            &thermal_test_mesh(),
            210_000.0,
            0.3,
            &fixed,
            &[],
            Some(thermal),
            0.0,
            Some(StressProbe::Point(
                [0.0, 0.0, 8.0],
                super::super::element::StressComponent::Zz,
            )),
        )
        .unwrap();
        let stress = restrained.stress_probe.unwrap();
        let reference_mpa = -43.47;
        assert!(
            relative_error(stress, reference_mpa) <= 0.01,
            "fixed bar sigma_zz {stress}, expected {reference_mpa}"
        );
        assert!(
            relative_error(stress, -50.0) > 0.01,
            "wrong fixed-bar reference unexpectedly passed"
        );
    }
    #[test]
    fn ccx_c3d10_input_uses_calculix_midside_node_order() {
        let cell = [0, 1, 2, 3, 4, 5, 6, 7, 8, 9];
        assert_eq!(ccx_element_order(&cell), [0, 1, 2, 3, 4, 7, 5, 6, 8, 9]);
        assert_eq!(
            ccx_element_order(&cell).map(|n| n + 1),
            [1, 2, 3, 4, 5, 8, 6, 7, 9, 10]
        );
    }

    #[test]
    fn thermal_calculix_deck_writes_initial_final_and_orthotropic_expansion() {
        let mesh = QuadraticMesh::from_linear(
            Tetrahedra {
                points: vec![
                    [0.0, 0.0, 0.0],
                    [1.0, 0.0, 0.0],
                    [0.0, 1.0, 0.0],
                    [0.0, 0.0, 1.0],
                ],
                cells: vec![[0, 1, 2, 3]],
            },
            100,
        )
        .unwrap();
        let thermal = super::super::ThermalLoad {
            initial_c: 20.0,
            final_c: 30.0,
            alpha: [96e-6, 99e-6, 74.36e-6],
            tg_c: None,
            profile: None,
        };
        let (deck, _, _) = write_input(&mesh, 210_000.0, 0.3, &[], &[], Some(thermal)).unwrap();
        assert!(deck.contains("*EXPANSION, TYPE=ORTHO, ZERO=2.931500000000e2\n9.600000000000e-5, 9.900000000000e-5, 7.436000000000e-5, 2.931500000000e2"));
        assert!(deck.contains("*INITIAL CONDITIONS, TYPE=TEMPERATURE\nNALL, 2.931500000000e2"));
        assert!(deck.contains("*BOUNDARY\n"));
        assert!(deck.contains("*TEMPERATURE\nNALL, 3.031500000000e2"));
        assert!(deck.contains("*NSET, NSET=NALL, GENERATE\n1, 10"));
        assert!(!deck.contains("*EXPANSION, ZERO="));
        assert!(deck.contains("*ELASTIC, TYPE=ENGINEERING CONSTANTS\n2.100000000000e5, 2.100000000000e5, 2.100000000000e5, 3.000000000000e-1, 3.000000000000e-1, 3.000000000000e-1, 8.076923076923e4, 8.076923076923e4\n8.076923076923e4\n"));
        assert!(!deck.contains("*ELASTIC\n"));
    }

    #[test]
    fn ccx_elements_are_oriented_with_positive_jacobian() {
        let mut mesh = Tetrahedra {
            points: vec![
                [0.0, 0.0, 0.0],
                [1.0, 0.0, 0.0],
                [0.0, 1.0, 0.0],
                [0.0, 0.0, 1.0],
            ],
            cells: vec![[0, 2, 1, 3]],
        };
        orient_positive(&mut mesh);
        let [a, b, c, d] = mesh.cells[0].map(|node| mesh.points[node]);
        let determinant = element::dot(
            element::subtract(b, a),
            element::cross(element::subtract(c, a), element::subtract(d, a)),
        );
        assert!(determinant > 0.0);
    }

    #[test]
    fn frd_parser_reads_adjacent_fixed_width_values() {
        let (_, displacement) =
            frd_record(" -1         1 2.88601E-02 6.16111E-05-3.70625E-01").unwrap();
        assert_eq!(displacement.len(), 3);
        assert!((displacement[0] - 0.0288601).abs() < 1e-10);
        assert!((displacement[2] + 0.370625).abs() < 1e-10);
        let (_, stress) = frd_record(
            " -1     21956-9.84798E+00-3.03948E-03-2.25686E-04 4.73315E-03-3.10131E-03-4.95211E-01",
        )
        .unwrap();
        assert_eq!(stress.len(), 6);
        assert!((stress[0] + 9.84798).abs() < 1e-8);
        assert!((stress[5] + 0.495211).abs() < 1e-8);
    }

    #[test]
    fn frd_stress_is_extrapolated_to_the_support_from_outside_the_zone() {
        use std::fmt::Write as _;
        // A bar of 26 nodes, 4 mm apart, with sigma_xx = 39.12 (1 - x / 100): root 39.12, judged 32.86 at x = 16.
        let points: Vec<Point> = (0..26)
            .map(|i| (f64::from(i) * 4.0, f64::from(i) * 2.0))
            .map(|(x, turn)| [x, turn.cos(), turn.sin()])
            .collect();
        let mut linear = Tetrahedra {
            cells: (0..23).map(|i| [i, i + 1, i + 2, i + 3]).collect(),
            points: points.clone(),
        };
        orient_positive(&mut linear);
        let mesh = QuadraticMesh::from_linear(linear, 10_000).unwrap();
        let mut frd = String::from(" -4  DISP        4    1\n");
        for id in 1..=points.len() {
            writeln!(frd, " -1{id:10}{:12.5E}{:12.5E}{:12.5E}", 0.0, 0.0, 0.1).unwrap();
        }
        frd.push_str(" -4  STRESS      6    1\n");
        for (i, [x, ..]) in points.iter().enumerate() {
            let zero = format!("{:12.5E}", 0.0).repeat(5);
            let stress = 39.12 * (1.0 - x / 100.0);
            writeln!(frd, " -1{:10}{stress:12.5E}{zero}", i + 1).unwrap();
        }
        let scratch = crate::scad_render::Scratch::new().unwrap();
        let path = scratch.join("model.frd");
        fs::write(&path, frd).unwrap();
        // The support plane x = 0 is sampled under every node, so the distance to it is x.
        let near = solve::Near {
            supports: vec![points.iter().map(|p| [0.0, p[1], p[2]]).collect()],
            loads: vec![],
        };
        let level = parse_frd(&path, &mesh, 16.0, &near, [0.0; 3], None).unwrap();
        assert!((level.stress - 32.86).abs() < 0.01, "{}", level.stress);
        assert!((level.excluded_peak - 39.12).abs() < 0.01);
        let root = level.support_stress.unwrap();
        assert!((root - 39.12).abs() < 0.01, "{root}");
    }

    #[test]
    fn ccx_input_failure_returns_log_tail_for_inconclusive_adapter_result() {
        let exe = env::var_os("CCX").unwrap_or_else(|| "ccx".into());
        let available = Command::new(&exe).arg("-v").output().is_ok_and(|output| {
            output.status.success() || String::from_utf8_lossy(&output.stdout).contains("Version")
        });
        if !available {
            assert!(
                env::var("SCAD_TEST_REQUIRE_TOOLS").as_deref() != Ok("1"),
                "ccx is required"
            );
            eprintln!("SKIP CalculiX input-error path: ccx is missing");
            return;
        }
        let mesh = QuadraticMesh::from_linear(
            super::super::mesh::Tetrahedra {
                points: vec![
                    [0.0, 0.0, 0.0],
                    [1.0, 0.0, 0.0],
                    [0.0, 1.0, 0.0],
                    [0.0, 0.0, 1.0],
                ],
                cells: vec![[0, 1, 2, 3]],
            },
            100,
        )
        .unwrap();
        let fixed = [serde_json::json!({"box":[[-1,-1,-1],[2,2,2]],"dof":"xyz"})];
        let loads = [serde_json::json!({"box":[[-1,-1,-1],[2,2,2]],"force_N":[1,0,0]})];
        let error = match level(&mesh, -210000.0, 0.3, &fixed, &loads, None, 0.0, None) {
            Ok(_) => panic!("negative modulus unexpectedly produced a CalculiX result"),
            Err(error) => error,
        };
        assert!(
            error.contains("CalculiX returned") && error.contains("log tail"),
            "{error}"
        );
    }
}
