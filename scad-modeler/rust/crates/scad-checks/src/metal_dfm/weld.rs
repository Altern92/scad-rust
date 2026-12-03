use scad_mesh::{
    Mesh, Point,
    query::{QueryMesh, QueryPose},
};
use serde_json::Value;
use std::path::Path;

fn number(spec: &Value, key: &str) -> Result<f64, String> {
    let value = spec.get(key).ok_or_else(|| format!("{key} is required"))?;
    let parsed = value
        .as_f64()
        .or_else(|| value.as_str().and_then(|text| text.parse::<f64>().ok()))
        .ok_or_else(|| format!("{key} is not a number"))?;
    if !parsed.is_finite() {
        return Err(format!("{key} is not a finite number"));
    }
    if parsed <= 0.0 {
        return Err(format!("{key} must be > 0"));
    }
    Ok(parsed)
}

fn point(spec: &Value, key: &str) -> Result<Point, String> {
    let values = spec
        .get(key)
        .and_then(Value::as_array)
        .filter(|values| values.len() == 3)
        .ok_or_else(|| format!("{key} must be a three-number vector"))?;
    let mut result = [0.0; 3];
    for (index, value) in values.iter().enumerate() {
        result[index] = value
            .as_f64()
            .or_else(|| value.as_str().and_then(|text| text.parse::<f64>().ok()))
            .filter(|number| number.is_finite())
            .ok_or_else(|| format!("{key} must contain finite numbers"))?;
    }
    Ok(result)
}

fn cross(a: Point, b: Point) -> Point {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn unit(vector: Point, key: &str) -> Result<Point, String> {
    let norm = vector.iter().map(|value| value * value).sum::<f64>().sqrt();
    if !norm.is_finite() || norm == 0.0 {
        return Err(format!("{key} must be a non-zero [x, y, z]"));
    }
    Ok(vector.map(|value| value / norm))
}

fn clearance_origins(point: Point, direction: Point, standoff: f64, diameter: f64) -> Vec<Point> {
    let reference = if direction[0].abs() < 0.9 {
        [1.0, 0.0, 0.0]
    } else {
        [0.0, 1.0, 0.0]
    };
    let perpendicular = cross(direction, reference);
    let norm = perpendicular
        .iter()
        .map(|value| value * value)
        .sum::<f64>()
        .sqrt();
    let u = perpendicular.map(|value| value / norm);
    let v = cross(direction, u);
    let tip = std::array::from_fn(|i| point[i] + standoff * direction[i]);
    let mut origins = Vec::with_capacity(33);
    origins.push(tip);
    for radius in [diameter / 2.0, diameter / 4.0] {
        for index in 0..16 {
            let angle = std::f64::consts::TAU * f64::from(index) / 16.0;
            let cosine = angle.cos();
            let sine = angle.sin();
            origins.push(std::array::from_fn(|i| {
                tip[i] + radius * (cosine * u[i] + sine * v[i])
            }));
        }
    }
    origins
}

pub(super) fn check(
    _name: &str,
    spec: &Value,
    build: &Path,
) -> Result<(Vec<String>, Vec<String>), String> {
    let diameter = number(spec, "torch_diameter_mm")?;
    let length = number(spec, "torch_length_mm")?;
    let standoff = number(spec, "standoff_mm")?;
    let direction = unit(point(spec, "torch_dir")?, "torch_dir")?;
    let weld_point = point(spec, "point")?;
    let parts = spec
        .get("parts")
        .and_then(Value::as_array)
        .ok_or_else(|| "parts must be an array".to_owned())?;
    if parts.is_empty() {
        return Err("parts must name at least one mesh".into());
    }

    let mut queries = Vec::with_capacity(parts.len());
    for part in parts {
        let part = part
            .as_str()
            .filter(|part| !part.is_empty())
            .ok_or_else(|| "parts must contain non-empty names".to_owned())?;
        let path = super::mesh_path(build, part)?;
        if !path.is_file() {
            return Err(format!("no mesh {}", path.display()));
        }
        let mesh: Mesh =
            scad_mesh::load(&path).map_err(|error| format!("{}: {error}", path.display()))?;
        queries.push(QueryMesh::new(&mesh).map_err(|error| error.to_string())?);
    }

    let origins = clearance_origins(weld_point, direction, standoff, diameter);
    let pose = QueryPose::identity();
    let mut nearest: Option<(f64, Point)> = None;
    let mut hits = 0;
    for origin in &origins {
        let mut ray_hit: Option<(f64, Point)> = None;
        for query in &queries {
            if let Some(hit) = query
                .cast_ray(&pose, *origin, direction, length)
                .map_err(|error| error.to_string())?
                .filter(|hit| hit.distance <= length)
                && ray_hit.is_none_or(|(distance, _)| hit.distance < distance)
            {
                ray_hit = Some((hit.distance, hit.point));
            }
        }
        if let Some((distance, location)) = ray_hit {
            hits += 1;
            if nearest.is_none_or(|(best, _)| distance < best) {
                nearest = Some((distance, location));
            }
        }
    }

    let mut info = vec![format!(
        "torch d {diameter}, standoff {standoff}, length {length}"
    )];
    let findings = match nearest {
        None => {
            info.push("torch clear".into());
            Vec::new()
        }
        Some((distance, [x, y, z])) => vec![format!(
            "torch blocked: {hits} of {} clearance rays hit material, nearest {distance:.2} mm from the torch tip at ({x:.1}, {y:.1}, {z:.1}) -- Hint: tilt the torch (torch_dir), weld before fitting the part in the way, move it, or declare a smaller torch",
            origins.len()
        )],
    };
    Ok((info, findings))
}

#[cfg(test)]
mod tests {
    use super::{clearance_origins, unit};

    #[test]
    fn torch_clearance_samples_tip_and_two_concentric_rings() {
        let direction = unit([1.0, 0.0, 1.0], "torch_dir").unwrap_or([0.0; 3]);
        let origins = clearance_origins([27.5, 20.0, 5.0], direction, 12.0, 16.0);
        assert_eq!(origins.len(), 33);
        let tip = [
            27.5 + 12.0 / 2.0_f64.sqrt(),
            20.0,
            5.0 + 12.0 / 2.0_f64.sqrt(),
        ];
        assert!(
            origins[0]
                .iter()
                .zip(tip)
                .all(|(actual, expected)| (actual - expected).abs() < 1e-12)
        );
        let outer_radius = origins[1]
            .iter()
            .zip(tip)
            .map(|(actual, expected)| (actual - expected).powi(2))
            .sum::<f64>()
            .sqrt();
        assert!((outer_radius - 8.0).abs() < 1e-12);
        let inner_radius = origins[17]
            .iter()
            .zip(tip)
            .map(|(actual, expected)| (actual - expected).powi(2))
            .sum::<f64>()
            .sqrt();
        assert!((inner_radius - 4.0).abs() < 1e-12);
    }
}
