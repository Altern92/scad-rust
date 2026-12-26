//! STEP solid import, comparison with an STL, and native STEP export.
//!
//! Truck imports STEP shells into compressed B-rep topology and tessellates
//! them for volume/area comparison with the STL. PASS requires every represented
//! solid root to resolve to a closed, consistently oriented shell, separated
//! compound components, supported analytic geometry, and stable metrics across
//! a finer tessellation for curved shells. Unsupported free-form geometry stays
//! INCONCLUSIVE.

use scad_core::{Checked, ExitMap, Outcome, Verdict};
#[cfg(feature = "occt")]
use std::process::Command;
use std::{
    collections::{BTreeMap, HashMap},
    fs,
    io::{self, Write},
    path::Path,
    sync::atomic::{AtomicU64, Ordering},
};
use truck_meshalgo::tessellation::{MeshedShape, RobustMeshableShape};
use truck_modeling::{Edge, Point3, Solid, Vector3, Vertex, Wire, builder};
use truck_stepio::{
    r#in::{
        Table,
        alias::{Conic2D, Conic3D, Curve2D, Curve3D, ElementarySurface, Surface as StepSurface},
        ruststep,
    },
    out::{CompleteStepDisplay, StepHeaderDescriptor, StepModels},
};
use truck_topology::compress::CompressedShell;

/// Oracle exit conventions: pass 0, inconclusive/unavailable 2, fail 3, usage 4.
pub const EXIT_MAP: ExitMap = ExitMap {
    pass: 0,
    fail: 3,
    degraded: Some(2),
    usage: 4,
    extra: &[
        ("step-inconclusive", 2),
        ("step-gvp-inconclusive", 5),
        ("step-occt-failure", 5),
    ],
};

const STL_TOLERANCE_MM: f64 = 0.01;
const IMPORT_TESSELLATION_TOLERANCE_MM: f64 = 0.001;
const REFINED_TESSELLATION_TOLERANCE_MM: f64 = IMPORT_TESSELLATION_TOLERANCE_MM * 0.5;
const MAX_REFINED_AREA_RELATIVE_CHANGE: f64 = 0.001;
const MAX_STEP_STL_AREA_RELATIVE_CHANGE: f64 = 0.01;
static STAGING_SEQUENCE: AtomicU64 = AtomicU64::new(0);

type Metrics = scad_mesh::Metrics;

struct ImportedSolid {
    root_id: u64,
    product_name: String,
    product_id: u64,
    instance_id: String,
    shell: CompressedShell<Point3, Curve3D, StepSurface>,
    declared_faces: usize,
    transform: [[f64; 4]; 3],
}

/// Metadata and assembly-space measurements for one STEP solid occurrence.
#[derive(Clone, Debug)]
pub struct StepPart {
    pub product_name: String,
    pub product_id: u64,
    pub instance_id: String,
    pub transform: [[f64; 4]; 3],
    pub volume: f64,
    pub bbox: [[f64; 3]; 2],
}

/// User supplied material metadata associated with a STEP product.
#[derive(Clone, Debug, PartialEq)]
pub struct StepMaterial {
    pub name: Option<String>,
    pub density_kg_m3: Option<f64>,
    pub material_id: Option<scad_core::model::MaterialId>,
}

impl StepMaterial {
    /// Transfer a resolved STEP profile identifier into the shared engineering model.
    pub fn apply_to_part(&self, part: &mut scad_core::model::Part) {
        part.material = self.material_id.clone();
    }
}

/// `#id=BODY` per entity, whitespace removed outside quoted strings, no full STEP parse.
// shortcut: splits entities on ';', so a ';' inside a STEP string breaks that entity; use a real parser if it bites.
fn scan_entities(text: &str) -> BTreeMap<u64, String> {
    text.split(';')
        .filter_map(|chunk| {
            let mut quoted = false;
            let flat = chunk
                .chars()
                .filter(|c| {
                    if *c == '\'' {
                        quoted = !quoted;
                    }
                    quoted || !c.is_whitespace()
                })
                .collect::<String>();
            let (id, body) = flat.strip_prefix('#')?.split_once('=')?;
            Some((id.parse().ok()?, body.to_owned()))
        })
        .collect()
}

/// Read supported material attributes without parsing unrelated STEP geometry.
pub fn material_properties(text: &str) -> StepMaterial {
    let entities = scan_entities(text);
    let refs = |s: &str| -> Vec<u64> {
        s.split('#')
            .skip(1)
            .filter_map(|v| v.split(|c: char| !c.is_ascii_digit()).next()?.parse().ok())
            .collect()
    };
    // Two different designations in one file are ambiguous for a single part: report none.
    let names = entities
        .values()
        .filter(|body| body.starts_with("MATERIAL_DESIGNATION("))
        .filter_map(|body| quoted(body).into_iter().next())
        .collect::<std::collections::BTreeSet<_>>();
    let name = (names.len() == 1)
        .then(|| names.into_iter().next())
        .flatten();
    let density = entities.iter().find_map(|(id, body)| {
        if !body.starts_with("PROPERTY_DEFINITION(")
            || !quoted(body)
                .first()
                .is_some_and(|s| s.eq_ignore_ascii_case("Density"))
        {
            return None;
        }
        let rel = entities.values().find(|v| {
            v.starts_with("PROPERTY_DEFINITION_REPRESENTATION(") && refs(v).first() == Some(id)
        })?;
        let rep = entities.get(refs(rel).get(1)?)?;
        let item = entities.get(refs(rep).first()?)?;
        let value: f64 = item
            .split_once("POSITIVE_RATIO_MEASURE(")
            .or_else(|| item.split_once("MASS_DENSITY_MEASURE("))?
            .1
            .split([',', ')'])
            .next()?
            .parse()
            .ok()?;
        // Rounded to 1e-9 kg/m^3 so 1.24 g/cm^3 reads as 1240, not 1239.9999999999998.
        density_factor(&entities, *refs(item).last()?, &refs)
            .map(|factor| (value * factor * 1e9).round() / 1e9)
    });
    StepMaterial {
        name,
        density_kg_m3: density.filter(|d| d.is_finite() && *d > 0.0),
        material_id: None,
    }
}

/// kg/m^3 per declared unit; None unless the unit is exactly mass^1 * length^-3 with known SI prefixes.
fn density_factor(
    entities: &BTreeMap<u64, String>,
    unit: u64,
    refs: &dyn Fn(&str) -> Vec<u64>,
) -> Option<f64> {
    let unit = entities.get(&unit)?;
    if !unit.starts_with("DERIVED_UNIT(") {
        return None;
    }
    let prefix = |base: &str| -> Option<f64> {
        let si = base.split_once("SI_UNIT(")?.1;
        Some(match si.split(',').next()? {
            "$" => 1.0,
            ".MEGA." => 1e6,
            ".KILO." => 1e3,
            ".CENTI." => 1e-2,
            ".MILLI." => 1e-3,
            ".MICRO." => 1e-6,
            _ => return None,
        })
    };
    let (mut mass, mut length) = (None, None);
    for element in refs(unit) {
        let element = entities.get(&element)?;
        let exponent: f64 = element
            .rsplit_once(',')?
            .1
            .trim_end_matches(')')
            .parse()
            .ok()?;
        let base = entities.get(refs(element).first()?)?;
        if base.contains("MASS_UNIT") && base.contains(".GRAM.") && (exponent - 1.0).abs() < 1e-9 {
            mass = Some(prefix(base)? * 1e-3);
        } else if base.contains("LENGTH_UNIT")
            && base.contains(".METRE.")
            && (exponent + 3.0).abs() < 1e-9
        {
            length = Some(prefix(base)?);
        } else {
            return None;
        }
    }
    Some(mass? / length?.powi(3))
}

fn quoted(body: &str) -> Vec<String> {
    body.split('\'')
        .skip(1)
        .step_by(2)
        .map(str::to_owned)
        .collect()
}

#[cfg(test)]
mod material_metadata_tests {
    use super::{geometric_validation_properties, material_properties};

    #[test]
    fn density_converts_gram_per_cubic_centimetre_and_ignores_volume_attribute() {
        let input = "#1=PROPERTY_DEFINITION('Density','',#9);\n#2=PROPERTY_DEFINITION_REPRESENTATION(#1,#3);\n#3=REPRESENTATION('',(#4),#8);\n#4=MEASURE_REPRESENTATION_ITEM('',POSITIVE_RATIO_MEASURE(1.24),#5);\n#5=DERIVED_UNIT((#6,#7));\n#6=DERIVED_UNIT_ELEMENT(#10,1.);\n#7=DERIVED_UNIT_ELEMENT(#11,-3.);\n#10=(MASS_UNIT()NAMED_UNIT(*)SI_UNIT($,.GRAM.));\n#11=(LENGTH_UNIT()NAMED_UNIT(*)SI_UNIT(.CENTI.,.METRE.));\n#12=PROPERTY_DEFINITION('Volume','',#9);\n#13=MEASURE_REPRESENTATION_ITEM('',VOLUME_MEASURE(0.),#11);";
        let props = material_properties(input);
        assert_eq!(props.density_kg_m3, Some(1240.0));
    }

    #[test]
    fn missing_density_stays_absent() {
        let props = material_properties("#1=GENERAL_PROPERTY('','Volume',$);");
        assert_eq!(props.density_kg_m3, None);
    }

    #[test]
    fn user_volume_attribute_is_not_a_geometric_validation_property() {
        let input = "ISO-10303-21;\nHEADER;\nFILE_DESCRIPTION((''),'2;1');\nFILE_NAME('a','',(''),(''),'','','');\nFILE_SCHEMA(('AP214'));\nENDSEC;\nDATA;\n#1=GENERAL_PROPERTY('','Volume',$);\n#2=PROPERTY_DEFINITION('Volume','',#9);\n#3=PROPERTY_DEFINITION_REPRESENTATION(#2,#4);\n#4=REPRESENTATION('',(#5),$);\n#5=MEASURE_REPRESENTATION_ITEM('',VOLUME_MEASURE(0.),$);\nENDSEC;\nEND-ISO-10303-21;";
        assert!(geometric_validation_properties(input).unwrap().is_empty());
        assert_eq!(material_properties(input).density_kg_m3, None);
    }

    #[test]
    fn material_designation_is_read_and_unknown_names_remain_unresolved() {
        let props = material_properties("#2=MATERIAL_DESIGNATION('unknown-polymer');");
        assert_eq!(props.name.as_deref(), Some("unknown-polymer"));
        assert_eq!(props.material_id, None);
        let two = "#1=MATERIAL_DESIGNATION('pla_song2017_machined_ud');\n#2=MATERIAL_DESIGNATION('unknown-polymer');";
        assert_eq!(material_properties(two).name, None);
        // Spaces inside STEP strings survive the scanner; spaces between tokens do not matter.
        let spaced = material_properties("#3 = MATERIAL_DESIGNATION ( 'PLA  Song\n2017' ) ;");
        assert_eq!(spaced.name.as_deref(), Some("PLA  Song\n2017"));
    }

    #[test]
    fn resolved_step_material_populates_model_part_id() {
        let mut part = scad_core::model::Part {
            id: scad_core::model::PartId("part".to_owned()),
            scad: std::path::PathBuf::from("parts/part.scad"),
            material: None,
        };
        let props = super::StepMaterial {
            name: Some("pla_song2017_machined_ud".to_owned()),
            density_kg_m3: Some(1240.0),
            material_id: Some(scad_core::model::MaterialId(
                "pla_song2017_machined_ud".to_owned(),
            )),
        };
        props.apply_to_part(&mut part);
        assert_eq!(
            part.material,
            Some(scad_core::model::MaterialId(
                "pla_song2017_machined_ud".to_owned()
            ))
        );
        let unknown = super::StepMaterial {
            name: Some("unknown-polymer".to_owned()),
            density_kg_m3: None,
            material_id: None,
        };
        unknown.apply_to_part(&mut part);
        assert_eq!(part.material, None);
    }

    #[test]
    fn nist_ctc_04_density_excerpt_reads_1000_kg_m3_and_rejects_unknown_units() {
        // Verbatim from NIST nist_ctc_04_asme1_ap242-e1.stp (#18072-#18082), one entity split over lines.
        let input = "#18073=(MASS_UNIT()NAMED_UNIT(*)SI_UNIT(.KILO.,.GRAM.));\n#18074=DERIVED_UNIT_ELEMENT(#18073,1.0);\n#18075=(LENGTH_UNIT()NAMED_UNIT(*)\n  SI_UNIT($,.METRE.));\n#18076=DERIVED_UNIT_ELEMENT(#18075,-3.0);\n#18077=DERIVED_UNIT((#18074,#18076));\n#18078=MEASURE_REPRESENTATION_ITEM('',POSITIVE_RATIO_MEASURE(1000.0),#18077);\n#18079=PROPERTY_DEFINITION('Density','',#11);\n#18080=REPRESENTATION('',(#18078),#5);\n#18081=PROPERTY_DEFINITION_REPRESENTATION(#18079,#18080);\n";
        assert_eq!(material_properties(input).density_kg_m3, Some(1000.0));
        let wrong_exponent = input.replace("#18075,-3.0", "#18075,-2.0");
        assert_eq!(material_properties(&wrong_exponent).density_kg_m3, None);
        let unknown_prefix = input.replace(".KILO.,.GRAM.", ".DECA.,.GRAM.");
        assert_eq!(material_properties(&unknown_prefix).density_kg_m3, None);
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GvpKind {
    Volume,
    Area,
    Centroid,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Gvp {
    pub kind: GvpKind,
    pub value: [f64; 3],
}

/// Read declared geometric validation properties from a STEP exchange file.
/// A file ruststep cannot parse is an error, not "no GVP": the caller must not report that as absent.
pub fn geometric_validation_properties(text: &str) -> Result<Vec<Gvp>, String> {
    // Like material_properties, scan entities independently so unsupported geometry syntax
    // (notably AP242 complex triangulated sets) does not hide unrelated declarations.
    let entities = scan_entities(text);
    let refs = |s: &str| -> Vec<u64> {
        s.split('#')
            .skip(1)
            .filter_map(|v| v.split(|c: char| !c.is_ascii_digit()).next()?.parse().ok())
            .collect()
    };
    let mut properties = Vec::new();
    for (relation_id, relation) in &entities {
        if !relation.starts_with("PROPERTY_DEFINITION_REPRESENTATION(") {
            continue;
        }
        let relation_refs = refs(relation);
        let (Some(property_id), Some(representation_id)) =
            (relation_refs.first(), relation_refs.get(1))
        else {
            continue;
        };
        let Some(property) = entities.get(property_id) else {
            continue;
        };
        let valid_property = property.starts_with("PROPERTY_DEFINITION(")
            && quoted(property)
                .first()
                .is_some_and(|kind| kind.eq_ignore_ascii_case("geometric validation property"));
        if !valid_property {
            continue;
        }
        let Some(representation) = entities.get(representation_id) else {
            continue;
        };
        if !representation.starts_with("REPRESENTATION(") {
            continue;
        }
        for item_id in refs(representation)
            .into_iter()
            .take_while(|id| id != relation_id)
        {
            let Some(item) = entities.get(&item_id) else {
                continue;
            };
            let (kind, value) = if item.contains("VOLUME_MEASURE(") {
                (
                    GvpKind::Volume,
                    scanner_measure(item, "VOLUME_MEASURE(").map(|v| [v, 0., 0.]),
                )
            } else if item.contains("AREA_MEASURE(") {
                (
                    GvpKind::Area,
                    scanner_measure(item, "AREA_MEASURE(").map(|v| [v, 0., 0.]),
                )
            } else if item.contains("CARTESIAN_POINT(") {
                let values = item
                    .split_once("CARTESIAN_POINT(")
                    .and_then(|(_, tail)| tail.split_once(",(").map(|(_, coords)| coords))
                    .and_then(|coords| coords.split_once(')').map(|(values, _)| values))
                    .map(|coords| {
                        coords
                            .split(',')
                            .filter_map(|n| n.parse::<f64>().ok())
                            .collect::<Vec<_>>()
                    });
                (
                    GvpKind::Centroid,
                    values.filter(|v| v.len() == 3).map(|v| [v[0], v[1], v[2]]),
                )
            } else {
                continue;
            };
            if let Some(value) = value.filter(|value| value.iter().all(|n| n.is_finite())) {
                properties.push(Gvp { kind, value });
            }
        }
    }
    Ok(properties)
}

fn scanner_measure(item: &str, marker: &str) -> Option<f64> {
    item.split_once(marker)?
        .1
        .split([',', ')'])
        .next()?
        .parse()
        .ok()
}

/// Return the declared chordal deviation for an exported faceted mesh, if present.
pub fn faceted_deviation_mm(text: &str) -> Option<f64> {
    let exchange = ruststep::parser::parse(text).ok()?;
    let entities = &exchange.data.first()?.entities;
    for relation in entities {
        let Some(record) = entity_records(relation)
            .into_iter()
            .find(|r| r.name == "PROPERTY_DEFINITION_REPRESENTATION")
        else {
            continue;
        };
        let refs = referenced_entities(&record.parameter);
        let Some(property_id) = refs.first() else {
            continue;
        };
        let Some(property) = entities
            .iter()
            .find(|entity| entity_id(entity) == *property_id)
        else {
            continue;
        };
        if !entity_records(property).iter().any(|r| {
            r.name == "PROPERTY_DEFINITION"
                && string_parameter(&r.parameter, 0).as_deref() == Some("faceted approximation")
        }) {
            continue;
        }
        let Some(representation_id) = refs.get(1) else {
            continue;
        };
        let Some(rep) = entities
            .iter()
            .find(|entity| entity_id(entity) == *representation_id)
        else {
            continue;
        };
        let Some(repr) = entity_records(rep)
            .into_iter()
            .find(|r| r.name == "REPRESENTATION")
        else {
            continue;
        };
        let Some(item_id) = referenced_entities(&repr.parameter).first().copied() else {
            continue;
        };
        let Some(item) = entities.iter().find(|entity| entity_id(entity) == item_id) else {
            continue;
        };
        let Some(item_record) = entity_records(item).into_iter().next() else {
            continue;
        };
        let mut numbers = Vec::new();
        collect_numbers(&item_record.parameter, &mut numbers);
        return numbers
            .first()
            .copied()
            .filter(|v| v.is_finite() && *v > 0.0);
    }
    None
}

fn collect_numbers(parameter: &ruststep::ast::Parameter, numbers: &mut Vec<f64>) {
    match parameter {
        ruststep::ast::Parameter::Real(value) => numbers.push(*value),
        ruststep::ast::Parameter::Integer(value) => numbers.push(*value as f64),
        ruststep::ast::Parameter::List(values) => {
            for value in values {
                collect_numbers(value, numbers);
            }
        }
        ruststep::ast::Parameter::Typed { parameter, .. } => collect_numbers(parameter, numbers),
        _ => {}
    }
}

const IDENTITY_TRANSFORM: [[f64; 4]; 3] = [
    [1.0, 0.0, 0.0, 0.0],
    [0.0, 1.0, 0.0, 0.0],
    [0.0, 0.0, 1.0, 0.0],
];

fn record_parameter<'a>(
    data: &'a ruststep::ast::DataSection,
    id: u64,
    name: &str,
) -> Option<&'a ruststep::ast::Parameter> {
    let entity = data
        .entities
        .iter()
        .find(|entity| entity_id(entity) == id)?;
    entity_records(entity)
        .into_iter()
        .find(|record| record.name == name)
        .map(|record| &record.parameter)
}

fn parameter_list(parameter: &ruststep::ast::Parameter) -> Option<&[ruststep::ast::Parameter]> {
    match parameter {
        ruststep::ast::Parameter::List(parameters) => Some(parameters),
        _ => None,
    }
}

fn referenced_parameter(parameter: &ruststep::ast::Parameter) -> Option<u64> {
    match parameter {
        ruststep::ast::Parameter::Ref(ruststep::ast::Name::Entity(id)) => Some(*id),
        _ => None,
    }
}

fn string_parameter(parameter: &ruststep::ast::Parameter, index: usize) -> Option<String> {
    parameter_list(parameter)?
        .get(index)
        .and_then(|value| match value {
            ruststep::ast::Parameter::String(value) => Some(value.clone()),
            _ => None,
        })
}

fn product_for_representation(
    data: &ruststep::ast::DataSection,
    representation_id: u64,
) -> Option<(u64, String, String)> {
    let definition = data.entities.iter().find(|entity| {
        entity_records(entity).iter().any(|record| {
            record.name == "SHAPE_DEFINITION_REPRESENTATION"
                && referenced_entities(&record.parameter).contains(&representation_id)
        })
    })?;
    let definition_record = entity_records(definition)
        .into_iter()
        .find(|record| record.name == "SHAPE_DEFINITION_REPRESENTATION")?;
    let refs = referenced_entities(&definition_record.parameter);
    let shape_definition = *refs.first()?;
    let pds = data
        .entities
        .iter()
        .find(|entity| entity_id(entity) == shape_definition)?;
    let pd_id = referenced_entities(
        &entity_records(pds)
            .into_iter()
            .find(|record| record.name == "PRODUCT_DEFINITION_SHAPE")?
            .parameter,
    )
    .first()
    .copied()?;
    let pd = data
        .entities
        .iter()
        .find(|entity| entity_id(entity) == pd_id)?;
    let formation_id = entity_records(pd)
        .into_iter()
        .find(|record| record.name == "PRODUCT_DEFINITION")
        .and_then(|record| referenced_entities(&record.parameter).first().copied())?;
    let formation = data
        .entities
        .iter()
        .find(|entity| entity_id(entity) == formation_id)?;
    let product_id = entity_records(formation)
        .into_iter()
        .find(|record| record.name == "PRODUCT_DEFINITION_FORMATION")
        .and_then(|record| referenced_entities(&record.parameter).first().copied())?;
    let product = data
        .entities
        .iter()
        .find(|entity| entity_id(entity) == product_id)?;
    let name = entity_records(product)
        .into_iter()
        .find(|record| record.name == "PRODUCT")
        .and_then(|record| string_parameter(&record.parameter, 0))?;
    let instance_id = data
        .entities
        .iter()
        .find_map(|entity| {
            entity_records(entity)
                .into_iter()
                .find(|record| record.name == "NEXT_ASSEMBLY_USAGE_OCCURRENCE")
                .filter(|record| referenced_entities(&record.parameter).contains(&pd_id))
                .and_then(|record| string_parameter(&record.parameter, 0))
        })
        .unwrap_or_else(|| format!("#{pd_id}"));
    Some((product_id, name, instance_id))
}

fn xyz_parameter(parameter: &ruststep::ast::Parameter) -> Option<[f64; 3]> {
    let values = parameter_list(parameter)?;
    if values.len() != 3 {
        return None;
    }
    let mut xyz = [0.0; 3];
    for (index, value) in values.iter().enumerate() {
        xyz[index] = match value {
            ruststep::ast::Parameter::Real(value) => *value,
            ruststep::ast::Parameter::Integer(value) => *value as f64,
            _ => return None,
        };
    }
    xyz.iter().all(|value| value.is_finite()).then_some(xyz)
}

fn xyz_entity(data: &ruststep::ast::DataSection, id: u64, name: &str) -> Option<[f64; 3]> {
    let parameters = parameter_list(record_parameter(data, id, name)?)?;
    xyz_parameter(parameters.get(1)?)
}

fn normalized(vector: [f64; 3]) -> Option<[f64; 3]> {
    let length = vector.iter().map(|value| value * value).sum::<f64>().sqrt();
    (length.is_finite() && length > 1.0e-12).then(|| vector.map(|value| value / length))
}

fn dot(left: [f64; 3], right: [f64; 3]) -> f64 {
    (0..3).map(|axis| left[axis] * right[axis]).sum()
}

fn cross(left: [f64; 3], right: [f64; 3]) -> [f64; 3] {
    [
        left[1] * right[2] - left[2] * right[1],
        left[2] * right[0] - left[0] * right[2],
        left[0] * right[1] - left[1] * right[0],
    ]
}

fn axis_frame(data: &ruststep::ast::DataSection, id: u64) -> Option<[[f64; 4]; 3]> {
    let parameters = parameter_list(record_parameter(data, id, "AXIS2_PLACEMENT_3D")?)?;
    let origin_id = referenced_parameter(parameters.get(1)?)?;
    let z_id = referenced_parameter(parameters.get(2)?)?;
    let x_id = referenced_parameter(parameters.get(3)?)?;
    let origin = xyz_entity(data, origin_id, "CARTESIAN_POINT")?;
    let z = normalized(xyz_entity(data, z_id, "DIRECTION")?)?;
    let mut x0 = xyz_entity(data, x_id, "DIRECTION")?;
    let projection = dot(x0, z);
    for axis in 0..3 {
        x0[axis] -= projection * z[axis];
    }
    let x = normalized(x0)?;
    let y = normalized(cross(z, x))?;
    Some([
        [x[0], y[0], z[0], origin[0]],
        [x[1], y[1], z[1], origin[1]],
        [x[2], y[2], z[2], origin[2]],
    ])
}

fn placement_transform(
    data: &ruststep::ast::DataSection,
    transform_id: u64,
) -> Option<[[f64; 4]; 3]> {
    let parameters = parameter_list(record_parameter(
        data,
        transform_id,
        "ITEM_DEFINED_TRANSFORMATION",
    )?)?;
    let from = axis_frame(data, referenced_parameter(parameters.get(2)?)?)?;
    let to = axis_frame(data, referenced_parameter(parameters.get(3)?)?)?;
    // STEP maps the first coordinate frame into the second: T = to * inverse(from).
    let mut result = IDENTITY_TRANSFORM;
    for row in 0..3 {
        for column in 0..3 {
            result[row][column] = (0..3).map(|axis| to[row][axis] * from[column][axis]).sum();
        }
        result[row][3] = to[row][3]
            - (0..3)
                .map(|axis| result[row][axis] * from[axis][3])
                .sum::<f64>();
    }
    Some(result)
}

fn fail(message: impl Into<String>) -> Outcome {
    Outcome::new(Verdict::Fail, Vec::new()).with_stderr(vec![message.into()])
}

fn usage(message: impl Into<String>) -> Outcome {
    let message = message.into();
    Outcome::new(Verdict::Usage(message.clone()), Vec::new())
        .with_stderr(vec![format!("ERROR: {message}")])
}

fn entity_records(instance: &ruststep::ast::EntityInstance) -> Vec<&ruststep::ast::Record> {
    match instance {
        ruststep::ast::EntityInstance::Simple { record, .. } => vec![record],
        ruststep::ast::EntityInstance::Complex { subsuper, .. } => subsuper.0.iter().collect(),
    }
}

fn entity_id(instance: &ruststep::ast::EntityInstance) -> u64 {
    match instance {
        ruststep::ast::EntityInstance::Simple { id, .. }
        | ruststep::ast::EntityInstance::Complex { id, .. } => *id,
    }
}

fn referenced_entities(parameter: &ruststep::ast::Parameter) -> Vec<u64> {
    match parameter {
        ruststep::ast::Parameter::Ref(ruststep::ast::Name::Entity(id)) => vec![*id],
        ruststep::ast::Parameter::List(parameters) => {
            parameters.iter().flat_map(referenced_entities).collect()
        }
        ruststep::ast::Parameter::Typed { parameter, .. } => referenced_entities(parameter),
        _ => Vec::new(),
    }
}

fn geometric_length_units(data: &ruststep::ast::DataSection) -> Vec<(String, f64)> {
    let contexts = data
        .entities
        .iter()
        .filter_map(|entity| {
            let records = entity_records(entity);
            records
                .iter()
                .any(|record| record.name == "GEOMETRIC_REPRESENTATION_CONTEXT")
                .then_some((entity_id(entity), records))
        })
        .collect::<Vec<_>>();
    let used_contexts = data
        .entities
        .iter()
        .flat_map(|entity| entity_records(entity))
        .filter(|record| record.name.ends_with("REPRESENTATION"))
        .filter_map(|record| referenced_entities(&record.parameter).last().copied())
        .collect::<std::collections::HashSet<_>>();
    let mut units = Vec::new();
    for (context_id, records) in contexts {
        if !used_contexts.contains(&context_id) {
            continue;
        }
        let Some(unit_id) = records
            .iter()
            .find(|r| r.name == "GLOBAL_UNIT_ASSIGNED_CONTEXT")
            .and_then(|r| {
                referenced_entities(&r.parameter).into_iter().find(|id| {
                    data.entities
                        .iter()
                        .find(|e| entity_id(e) == *id)
                        .is_some_and(|e| entity_records(e).iter().any(|r| r.name == "LENGTH_UNIT"))
                })
            })
        else {
            continue;
        };
        let Some(unit) = data.entities.iter().find(|e| entity_id(e) == unit_id) else {
            continue;
        };
        let unit_records = entity_records(unit);
        let si = unit_records.iter().find(|record| record.name == "SI_UNIT");
        let unit_info = si.and_then(|record| {
            let ruststep::ast::Parameter::List(parameters) = &record.parameter else {
                return None;
            };
            let [
                ruststep::ast::Parameter::Enumeration(prefix),
                ruststep::ast::Parameter::Enumeration(name),
            ] = parameters.as_slice()
            else {
                return None;
            };
            let factor = match (prefix.as_str(), name.as_str()) {
                ("$", "METRE") => 1000.0,
                ("CENTI", "METRE") => 10.0,
                ("MILLI", "METRE") => 1.0,
                ("MICRO", "METRE") => 0.001,
                _ => return None,
            };
            Some((format!("{prefix}.{name}"), factor))
        });
        if let Some(info) = unit_info {
            units.push(info);
        } else {
            let name = unit_records
                .iter()
                .find(|r| r.name == "CONVERSION_BASED_UNIT")
                .and_then(|r| string_parameter(&r.parameter, 0))
                .unwrap_or_else(|| "unknown".to_owned());
            let factor = if name.eq_ignore_ascii_case("INCH") {
                25.4
            } else {
                f64::NAN
            };
            units.push((name, factor));
        }
    }
    units
}

fn length_units_are_millimetres(data: &ruststep::ast::DataSection) -> bool {
    let units = geometric_length_units(data);
    !units.is_empty()
        && units
            .iter()
            .all(|(_, scale)| scale.to_bits() == 1.0_f64.to_bits())
}

fn geometric_length_scale_mm(data: &ruststep::ast::DataSection) -> Result<f64, String> {
    let units = geometric_length_units(data);
    if units.is_empty() {
        return Err("geometric length unit is unavailable".to_owned());
    }
    let scale = units[0].1;
    if !scale.is_finite() {
        return Err(format!("unknown geometric length unit {}", units[0].0));
    }
    if units
        .iter()
        .any(|(_, candidate)| candidate.to_bits() != scale.to_bits())
    {
        return Err("geometric contexts use mixed length units".to_owned());
    }
    Ok(scale)
}

fn load_step_solids(source: &str) -> Result<(bool, Vec<ImportedSolid>), String> {
    let exchange =
        ruststep::parser::parse(source).map_err(|error| format!("STEP parse failed: {error}"))?;
    let data = exchange
        .data
        .first()
        .ok_or_else(|| "STEP has no DATA section".to_owned())?;
    let units_are_mm = length_units_are_millimetres(data);
    let table = Table::from_data_section(data);
    // AP214 assembly instances name both the relating and related product
    // definitions. Do not silently drop an occurrence whose product is absent.
    let entity_ids = data
        .entities
        .iter()
        .map(entity_id)
        .collect::<std::collections::HashSet<_>>();
    for entity in &data.entities {
        for record in entity_records(entity) {
            if record.name == "NEXT_ASSEMBLY_USAGE_OCCURRENCE" {
                let refs = referenced_entities(&record.parameter);
                if refs.len() < 2 || refs.iter().any(|id| !entity_ids.contains(id)) {
                    return Err(format!(
                        "STEP assembly occurrence #{} references a missing product definition",
                        entity_id(entity)
                    ));
                }
            }
        }
    }

    // A STEP file may contain unused shell/solid entities. Follow only the
    // solid roots listed by the authoritative B-rep shape representation.
    let representations = data
        .entities
        .iter()
        .flat_map(|entity| {
            entity_records(entity)
                .into_iter()
                .filter(|record| record.name == "ADVANCED_BREP_SHAPE_REPRESENTATION")
                .map(move |record| (entity_id(entity), record))
        })
        .collect::<Vec<_>>();
    if representations.is_empty()
        && table.shell.is_empty()
        && !data.entities.iter().any(|entity| {
            entity_records(entity)
                .iter()
                .any(|record| record.name == "MANIFOLD_SOLID_BREP")
        })
    {
        // Preserve the pinned dropped-face regression as a zero-solid/face
        // geometry failure instead of misreporting a parser error.
        return Ok((units_are_mm, Vec::new()));
    }
    let mut root_shells = HashMap::<u64, u64>::new();
    for entity in &data.entities {
        let id = entity_id(entity);
        for record in entity_records(entity) {
            if record.name == "MANIFOLD_SOLID_BREP" {
                let shell = match &record.parameter {
                    ruststep::ast::Parameter::List(parameters) => parameters
                        .get(1)
                        .and_then(|parameter| referenced_entities(parameter).first().copied()),
                    _ => None,
                }
                .ok_or_else(|| format!("STEP solid root #{id} has no outer shell reference"))?;
                root_shells.insert(id, shell);
            }
        }
    }

    let top_representations = data
        .entities
        .iter()
        .flat_map(|entity| {
            entity_records(entity)
                .into_iter()
                .filter(|record| record.name == "SHAPE_REPRESENTATION")
                .map(move |_| entity_id(entity))
        })
        .collect::<Vec<_>>();
    let has_assembly_relationship = representations.iter().any(|(child_id, _)| {
        data.entities.iter().any(|entity| {
            let records = entity_records(entity);
            let references = records
                .iter()
                .flat_map(|record| referenced_entities(&record.parameter))
                .collect::<Vec<_>>();
            records
                .iter()
                .any(|record| record.name == "REPRESENTATION_RELATIONSHIP")
                && records
                    .iter()
                    .any(|record| record.name == "REPRESENTATION_RELATIONSHIP_WITH_TRANSFORMATION")
                && references.contains(child_id)
                && top_representations
                    .iter()
                    .any(|parent| parent != child_id && references.contains(parent))
        })
    });
    let roots_with_transform: Vec<(u64, [[f64; 4]; 3])> = if representations.len() == 1
        && !has_assembly_relationship
    {
        let representation = representations[0].1;
        let roots = match &representation.parameter {
            ruststep::ast::Parameter::List(parameters) => parameters
                .get(1)
                .map(referenced_entities)
                .unwrap_or_default(),
            _ => Vec::new(),
        };
        roots
            .into_iter()
            .map(|root| (root, IDENTITY_TRANSFORM))
            .collect()
    } else {
        // Common CAD assembly encoding: one top-level SHAPE_REPRESENTATION
        // owns placement frames, while each component has its own advanced
        // B-rep representation connected through an explicit transformed
        // representation relationship.
        let mut components = Vec::new();
        let mut assembly_roots = std::collections::HashSet::new();
        for (child_id, child_record) in &representations {
            let mut relationship = None;
            for entity in &data.entities {
                let records = entity_records(entity);
                let references = records
                    .iter()
                    .flat_map(|record| referenced_entities(&record.parameter))
                    .collect::<Vec<_>>();
                let parent_id = top_representations
                    .iter()
                    .copied()
                    .find(|candidate| candidate != child_id && references.contains(candidate));
                if let Some(parent_id) = parent_id.filter(|_| {
                    records
                        .iter()
                        .any(|record| record.name == "REPRESENTATION_RELATIONSHIP")
                        && references.contains(child_id)
                }) {
                    assembly_roots.insert(parent_id);
                    let transform_id = records.iter()
                        .filter(|record| record.name == "REPRESENTATION_RELATIONSHIP_WITH_TRANSFORMATION")
                        .flat_map(|record| referenced_entities(&record.parameter))
                        .next()
                        .ok_or_else(|| format!("STEP assembly relationship for child #{child_id} has no explicit transform"))?;
                    if relationship.replace(transform_id).is_some() {
                        return Err(format!(
                            "STEP child representation #{child_id} has duplicate root relationships"
                        ));
                    }
                }
            }
            let transform_id = relationship.ok_or_else(|| {
                format!("STEP child representation #{child_id} is not linked to the assembly root")
            })?;
            let transform = placement_transform(data, transform_id).ok_or_else(|| {
                format!("STEP child representation #{child_id} has an invalid placement transform")
            })?;
            let items = match &child_record.parameter {
                ruststep::ast::Parameter::List(parameters) => parameters
                    .get(1)
                    .map(referenced_entities)
                    .unwrap_or_default(),
                _ => Vec::new(),
            };
            let child_roots = items
                .into_iter()
                .filter(|id| root_shells.contains_key(id))
                .collect::<Vec<_>>();
            if child_roots.len() != 1 {
                return Err(format!(
                    "STEP assembly child #{child_id} must reference exactly one manifold solid; found {}",
                    child_roots.len()
                ));
            }
            components.push((child_roots[0], transform));
        }
        if assembly_roots.len() != 1 {
            return Err(format!(
                "STEP assembly children resolve to {} top-level representations",
                assembly_roots.len()
            ));
        }
        components
    };
    if roots_with_transform.is_empty() {
        return Err("STEP B-rep representation contains no solid roots".to_owned());
    }

    let mut unique_roots = std::collections::HashSet::new();
    let mut solids = Vec::with_capacity(roots_with_transform.len());
    for (root_id, transform) in roots_with_transform {
        // STEP shape representations may also list the coordinate frame used
        // to position their solid. It is metadata, not another shape root.
        if !root_shells.contains_key(&root_id)
            && record_parameter(data, root_id, "AXIS2_PLACEMENT_3D").is_some()
        {
            if axis_frame(data, root_id).is_none() {
                return Err(format!(
                    "STEP representation has invalid placement #{root_id}"
                ));
            }
            continue;
        }
        if !unique_roots.insert(root_id) {
            return Err(format!("STEP representation repeats solid root #{root_id}"));
        }
        let shell_id = *root_shells.get(&root_id).ok_or_else(|| {
            format!("STEP representation item #{root_id} is not a supported manifold solid")
        })?;
        let shell_entity = data
            .entities
            .iter()
            .find(|entity| entity_id(entity) == shell_id)
            .ok_or_else(|| {
                format!("STEP solid root #{root_id} references missing shell #{shell_id}")
            })?;
        let shell_record = entity_records(shell_entity)
            .into_iter()
            .find(|record| record.name == "CLOSED_SHELL")
            .ok_or_else(|| {
                format!("STEP solid root #{root_id} does not reference a CLOSED_SHELL")
            })?;
        let declared_faces = match &shell_record.parameter {
            ruststep::ast::Parameter::List(parameters) => parameters
                .get(1)
                .map(|parameter| referenced_entities(parameter).len())
                .unwrap_or(0),
            _ => 0,
        };
        let step_shell = table
            .shell
            .get(&shell_id)
            .ok_or_else(|| format!("STEP shell #{shell_id} was not imported by Truck"))?;
        let shell = table
            .to_compressed_shell(step_shell)
            .map_err(|error| format!("STEP shell conversion failed: {error}"))?;
        // shortcut: one NAUO per product; a product placed twice is already rejected above
        // ("duplicate root relationships"), upgrade both together when multi-instance lands.
        let (product_id, product_name, instance_id) = data
            .entities
            .iter()
            .find_map(|entity| {
                entity_records(entity)
                    .into_iter()
                    .find(|record| record.name == "ADVANCED_BREP_SHAPE_REPRESENTATION")
                    .filter(|record| referenced_entities(&record.parameter).contains(&root_id))
                    .and_then(|_| product_for_representation(data, entity_id(entity)))
            })
            .unwrap_or_else(|| (root_id, format!("Solid {root_id}"), format!("#{root_id}")));
        solids.push(ImportedSolid {
            root_id,
            product_name,
            product_id,
            instance_id,
            shell,
            declared_faces,
            transform,
        });
    }
    Ok((units_are_mm, solids))
}

fn metrics_supported_shell(shell: &CompressedShell<Point3, Curve3D, StepSurface>) -> bool {
    // Restrict the metric check to native analytic geometry that Truck can
    // tessellate directly: lines/circular or elliptical conics and
    // planes/cylinders. The STEP volume/area metrics use the configured
    // 0.001 mm tessellation tolerance; splines and free-form surfaces remain
    // inconclusive because their approximation error is not bounded here.
    shell.edges.iter().all(|edge| match &edge.curve {
        Curve3D::Line(_) | Curve3D::Conic(Conic3D::Ellipse(_)) => true,
        Curve3D::PCurve(pcurve) => {
            let curve_is_analytic = matches!(
                pcurve.curve().as_ref(),
                Curve2D::Line(_) | Curve2D::Conic(Conic2D::Ellipse(_))
            );
            let surface_is_analytic = matches!(
                pcurve.surface().as_ref(),
                StepSurface::ElementarySurface(surface)
                    if matches!(surface.as_ref(),
                        ElementarySurface::Plane(_) | ElementarySurface::CylindricalSurface(_))
            );
            curve_is_analytic && surface_is_analytic
        }
        _ => false,
    }) && shell.faces.iter().all(|face| {
        matches!(&face.surface, StepSurface::ElementarySurface(surface)
                if matches!(surface.as_ref(),
                    ElementarySurface::Plane(_) | ElementarySurface::CylindricalSurface(_)))
    })
}

fn shell_has_curved_geometry(shell: &CompressedShell<Point3, Curve3D, StepSurface>) -> bool {
    shell.edges.iter().any(|edge| match &edge.curve {
        Curve3D::Conic(Conic3D::Ellipse(_)) => true,
        Curve3D::PCurve(pcurve) => {
            matches!(pcurve.curve().as_ref(), Curve2D::Conic(Conic2D::Ellipse(_)))
        }
        _ => false,
    }) || shell.faces.iter().any(|face| {
        matches!(&face.surface, StepSurface::ElementarySurface(surface)
            if matches!(surface.as_ref(), ElementarySurface::CylindricalSurface(_)))
    })
}

/// Validate the compressed Truck topology without relying on tessellation.
/// Each face boundary is an ordered, closed edge loop; every edge has exactly
/// two uses with opposite effective directions; and all faces belong to one
/// edge-connected component.
fn compressed_shell_is_closed(shell: &CompressedShell<Point3, Curve3D, StepSurface>) -> bool {
    if shell.vertices.is_empty() || shell.edges.is_empty() || shell.faces.is_empty() {
        return false;
    }
    if shell.edges.iter().any(|edge| {
        edge.vertices.0 >= shell.vertices.len()
            || edge.vertices.1 >= shell.vertices.len()
            || (edge.vertices.0 == edge.vertices.1
                && !matches!(
                    &edge.curve,
                    Curve3D::Conic(Conic3D::Ellipse(_)) | Curve3D::PCurve(_)
                ))
    }) {
        return false;
    }

    let mut uses = vec![Vec::<(usize, bool)>::new(); shell.edges.len()];
    for (face_index, face) in shell.faces.iter().enumerate() {
        if face.boundaries.is_empty() {
            return false;
        }
        for boundary in &face.boundaries {
            if boundary.is_empty() {
                return false;
            }
            let mut directed = Vec::with_capacity(boundary.len());
            for edge_ref in boundary {
                let Some(edge) = shell.edges.get(edge_ref.index) else {
                    return false;
                };
                // CompressedFace::create_face applies edge-use orientation to
                // the wire, then applies face orientation to the surface normal.
                // It does not reverse wire order for a face orientation change.
                let forward = edge_ref.orientation;
                let (start, end) = if forward {
                    edge.vertices
                } else {
                    (edge.vertices.1, edge.vertices.0)
                };
                directed.push((start, end));
                uses[edge_ref.index].push((face_index, forward));
            }
            if directed
                .iter()
                .enumerate()
                .any(|(index, (_, end))| *end != directed[(index + 1) % directed.len()].0)
            {
                return false;
            }
        }
    }

    let mut adjacent = vec![Vec::<usize>::new(); shell.faces.len()];
    for edge_uses in &uses {
        if edge_uses.len() != 2 || edge_uses[0].1 == edge_uses[1].1 {
            return false;
        }
        let (left, right) = (edge_uses[0].0, edge_uses[1].0);
        adjacent[left].push(right);
        adjacent[right].push(left);
    }

    let mut seen = vec![false; shell.faces.len()];
    let mut pending = vec![0usize];
    seen[0] = true;
    while let Some(face) = pending.pop() {
        for &neighbor in &adjacent[face] {
            if !seen[neighbor] {
                seen[neighbor] = true;
                pending.push(neighbor);
            }
        }
    }
    seen.into_iter().all(|value| value)
}

// Numeric values are bounded by the validated geometry and sampling limits in this routine.
#[allow(clippy::cast_possible_truncation)]
fn shell_mesh(
    shell: &CompressedShell<Point3, Curve3D, StepSurface>,
    tolerance_mm: f64,
) -> Result<scad_mesh::Mesh, String> {
    let meshed = shell.robust_triangulation(tolerance_mm);
    if meshed.faces.len() != shell.faces.len()
        || meshed.faces.iter().any(|face| {
            face.surface
                .as_ref()
                .is_none_or(|surface| surface.face_iter().next().is_none())
        })
    {
        return Err("Truck tessellation dropped one or more STEP faces".to_owned());
    }
    let polygon = meshed.to_polygon();
    let mut mesh = scad_mesh::Mesh::default();
    let mut indices = HashMap::<[i64; 3], u32>::new();
    let mut index_for = |point: Point3| -> Result<u32, String> {
        let coords: [f64; 3] = point.into();
        if !coords.iter().all(|value| value.is_finite()) {
            return Err("STEP tessellation contains a non-finite vertex".to_owned());
        }
        // The STEP polygon mesh duplicates shared face vertices. Weld at a
        // tighter tolerance than the tessellation deflection for topology and
        // signed-volume calculations.
        let key = coords.map(|value| (value * 1.0e9).round_ties_even() as i64);
        if let Some(index) = indices.get(&key) {
            return Ok(*index);
        }
        let index = u32::try_from(mesh.vertices.len())
            .map_err(|_| "STEP tessellation exceeds the vertex index limit".to_owned())?;
        indices.insert(key, index);
        mesh.vertices.push(coords);
        Ok(index)
    };
    for face in polygon.face_iter() {
        if face.len() != 3 {
            return Err("Truck returned a non-triangle after robust triangulation".to_owned());
        }
        let tri = [face[0], face[1], face[2]];
        mesh.faces.push([
            index_for(polygon.positions()[tri[0].pos])?,
            index_for(polygon.positions()[tri[1].pos])?,
            index_for(polygon.positions()[tri[2].pos])?,
        ]);
    }
    if mesh.faces.is_empty() {
        return Err("STEP shell produced no mesh faces".to_owned());
    }
    Ok(mesh)
}

fn shell_metrics_and_mesh(
    shell: &CompressedShell<Point3, Curve3D, StepSurface>,
) -> Result<(scad_mesh::Mesh, scad_mesh::Metrics, bool), String> {
    let coarse_mesh = shell_mesh(shell, IMPORT_TESSELLATION_TOLERANCE_MM)?;
    let coarse_metrics = coarse_mesh.metrics();
    if !shell_has_curved_geometry(shell) {
        return Ok((coarse_mesh, coarse_metrics, true));
    }
    let fine_mesh = shell_mesh(shell, REFINED_TESSELLATION_TOLERANCE_MM)?;
    let fine_metrics = fine_mesh.metrics();
    let area_scale = coarse_metrics.area.abs().max(fine_metrics.area.abs());
    let volume_delta = (coarse_metrics.volume.abs() - fine_metrics.volume.abs()).abs();
    let area_delta = (coarse_metrics.area.abs() - fine_metrics.area.abs()).abs();
    let converged = coarse_metrics.area.is_finite()
        && coarse_metrics.volume.is_finite()
        && fine_metrics.area.is_finite()
        && fine_metrics.volume.is_finite()
        && volume_delta <= area_scale * IMPORT_TESSELLATION_TOLERANCE_MM
        && (area_scale == 0.0 || area_delta / area_scale <= MAX_REFINED_AREA_RELATIVE_CHANGE);
    Ok((fine_mesh, fine_metrics, converged))
}

fn bounds_are_separated(left: [[f64; 3]; 2], right: [[f64; 3]; 2]) -> bool {
    (0..3).any(|axis| {
        left[1][axis] + STL_TOLERANCE_MM < right[0][axis]
            || right[1][axis] + STL_TOLERANCE_MM < left[0][axis]
    })
}

fn meshes_are_separated(meshes: &[scad_mesh::Mesh]) -> bool {
    let bounds = meshes
        .iter()
        .map(|mesh| mesh.metrics().bounds)
        .collect::<Option<Vec<_>>>();
    let Some(bounds) = bounds else {
        return false;
    };
    for left in 0..bounds.len() {
        for right in left + 1..bounds.len() {
            if !bounds_are_separated(bounds[left], bounds[right]) {
                return false;
            }
        }
    }
    true
}

fn combine_meshes(meshes: &[scad_mesh::Mesh]) -> Result<scad_mesh::Mesh, String> {
    let mut combined = scad_mesh::Mesh::default();
    for mesh in meshes {
        let offset = u32::try_from(combined.vertices.len())
            .map_err(|_| "compound STEP mesh exceeds the vertex index limit".to_owned())?;
        combined.vertices.extend_from_slice(&mesh.vertices);
        for face in &mesh.faces {
            combined.faces.push([
                face[0]
                    .checked_add(offset)
                    .ok_or_else(|| "compound STEP mesh vertex index overflow".to_owned())?,
                face[1]
                    .checked_add(offset)
                    .ok_or_else(|| "compound STEP mesh vertex index overflow".to_owned())?,
                face[2]
                    .checked_add(offset)
                    .ok_or_else(|| "compound STEP mesh vertex index overflow".to_owned())?,
            ]);
        }
    }
    if combined.faces.is_empty() {
        return Err("STEP contains no tessellated faces".to_owned());
    }
    Ok(combined)
}

fn apply_transform(mesh: &mut scad_mesh::Mesh, transform: [[f64; 4]; 3]) -> Result<(), String> {
    for point in &mut mesh.vertices {
        let source = *point;
        for row in 0..3 {
            point[row] = (0..3)
                .map(|column| transform[row][column] * source[column])
                .sum::<f64>()
                + transform[row][3];
        }
        if !point.iter().all(|coordinate| coordinate.is_finite()) {
            return Err("STEP placement produced a non-finite vertex".to_owned());
        }
    }
    Ok(())
}

fn looks_like_step_with_data(source: &str) -> bool {
    source.trim_start().starts_with("ISO-10303-21;") && source.contains("DATA;")
}

fn imported_step_mesh(
    path: &Path,
) -> Result<(usize, usize, bool, scad_mesh::Mesh, String), String> {
    let source = fs::read_to_string(path).map_err(|error| error.to_string())?;
    let (units_are_mm, solids) = match load_step_solids(&source) {
        Ok(imported) => imported,
        Err(error) => {
            if error.starts_with("STEP parse failed:") && looks_like_step_with_data(&source) {
                let reader_limit = if source.contains("COMPLEX_TRIANGULATED_SURFACE_SET") {
                    "ruststep cannot tokenize the large triangle-index aggregate in COMPLEX_TRIANGULATED_SURFACE_SET (first seen at NIST entity #341)"
                } else {
                    "ruststep cannot tokenize this ISO-10303-21 DATA syntax"
                };
                // Bisecting NIST AP242 DATA shows #340 is accepted, but #341's
                // COMPLEX_TRIANGULATED_SURFACE_SET with a large triangle-index
                // aggregate is not. This is a reader limitation,
                // so try the optional OCCT reader before returning NOT CHECKED.
                #[cfg(feature = "occt")]
                return import_occt_mesh(path).map_err(|occt_error| {
                    format!("STEP importer could not parse DATA syntax ({reader_limit}; {error}); OCCT fallback failed: {occt_error}")
                });
                #[cfg(not(feature = "occt"))]
                return Err(format!(
                    "STEP importer could not parse DATA syntax ({reader_limit}): {error}"
                ));
            }
            if error.contains("top-level representations") {
                return Err(format!(
                    "STEP importer could not resolve representations: {error}"
                ));
            }
            #[cfg(feature = "occt")]
            if error.to_ascii_lowercase().contains("unsupported")
                || error.to_ascii_lowercase().contains("surface")
                || error.to_ascii_lowercase().contains("entity")
            {
                return import_occt_mesh(path);
            }
            #[cfg(not(feature = "occt"))]
            if error.to_ascii_lowercase().contains("unsupported")
                || error.to_ascii_lowercase().contains("surface")
                || error.to_ascii_lowercase().contains("entity")
            {
                return Err(format!(
                    "{error}; rebuild scad-check with --features occt to read this STEP"
                ));
            }
            return Err(error);
        }
    };
    if solids.is_empty() {
        return Ok((
            0,
            0,
            false,
            scad_mesh::Mesh::default(),
            "no imported solids".to_owned(),
        ));
    }

    let solid_count = solids.len();
    let mut declared_faces_match = true;
    let length_scale_mm = ruststep::parser::parse(&source)
        .ok()
        .and_then(|exchange| exchange.data.first().cloned())
        .and_then(|data| geometric_length_scale_mm(&data).ok());
    let mut supported_analytic_geometry = length_scale_mm.is_some();
    let mut valid_topology = true;
    let mut refined_metrics_converged = true;
    let mut meshes = Vec::with_capacity(solid_count);
    let mut faces = 0usize;
    for imported in &solids {
        let _root_id = imported.root_id;
        faces += imported.shell.faces.len();
        declared_faces_match &=
            imported.declared_faces == imported.shell.faces.len() && imported.declared_faces > 0;
        supported_analytic_geometry &= metrics_supported_shell(&imported.shell);
        if units_are_mm && !metrics_supported_shell(&imported.shell) {
            #[cfg(feature = "occt")]
            return import_occt_mesh(path);
            #[cfg(not(feature = "occt"))]
            return Err("STEP uses an unsupported surface/entity; rebuild scad-check with --features occt to read this STEP".to_owned());
        }
        valid_topology &= compressed_shell_is_closed(&imported.shell);
        let (mut mesh, metrics, converged) =
            shell_metrics_and_mesh(&imported.shell).map_err(|error| {
                if error.contains("tessellation dropped one or more STEP faces") {
                    format!("STEP importer could not preserve faces: {error}")
                } else {
                    error
                }
            })?;
        apply_transform(&mut mesh, imported.transform)?;
        if let Some(scale) = length_scale_mm {
            for point in &mut mesh.vertices {
                for coordinate in point {
                    *coordinate *= scale;
                }
            }
        }
        valid_topology &= mesh.topology().is_volume;
        valid_topology &= metrics.volume.is_finite() && metrics.volume > 0.0;
        refined_metrics_converged &= converged;
        meshes.push(mesh);
    }
    if !meshes_are_separated(&meshes) {
        return Err(
            "STEP solid AABBs overlap or are within 0.01 mm; compound layout is ambiguous"
                .to_owned(),
        );
    }
    let combined = combine_meshes(&meshes)?;
    let topology = combined.topology();
    valid_topology &= topology.is_volume
        && topology.body_count == solid_count
        && topology.split_count == solid_count;
    let metrics = combined.metrics();
    valid_topology &= metrics.area.is_finite()
        && metrics.volume.is_finite()
        && metrics.volume > 0.0
        && metrics.center_mass.is_some()
        && metrics.bounds.is_some();
    let proven = valid_topology
        && declared_faces_match
        && supported_analytic_geometry
        && refined_metrics_converged;
    let details = format!(
        "units_mm={units_are_mm}, closed_valid_mesh={valid_topology}, declared_faces_match={declared_faces_match}, supported_analytic_geometry={supported_analytic_geometry}, curved_metrics_converged={refined_metrics_converged}"
    );
    Ok((solid_count, faces, proven, combined, details))
}

#[cfg(feature = "occt")]
// OCCT coordinates are quantized to 10 µm keys for boundary-vertex welding.
#[cfg_attr(feature = "occt", allow(clippy::cast_possible_truncation))]
fn occt_tessellate(
    shape: &opencascade::primitives::Shape,
    deflection: f64,
) -> Result<scad_mesh::Mesh, String> {
    let triangles = shape
        .mesh_with_tolerance(deflection)
        .map_err(|error| format!("OpenCASCADE STEP triangulation failed: {error}"))?;
    // OCCT stores a separate triangulation per face. Weld matching boundary
    // vertices so the closed-shell check sees shared edges across faces.
    let mut vertex_ids = HashMap::<[i64; 3], u32>::new();
    let mut vertices = Vec::new();
    let mut faces_indexed = Vec::with_capacity(triangles.indices.len() / 3);
    for triangle in triangles.indices.as_chunks::<3>().0 {
        let mut face = [0; 3];
        for (slot, &index) in triangle.iter().enumerate() {
            let point = triangles.vertices[index];
            let key = [point.x, point.y, point.z].map(|value| (value * 100_000.0).round() as i64);
            let next_id = u32::try_from(vertices.len())
                .map_err(|_| "OpenCASCADE mesh exceeds the vertex index limit".to_owned())?;
            let id = *vertex_ids.entry(key).or_insert_with(|| {
                vertices.push([point.x, point.y, point.z]);
                next_id
            });
            face[slot] = id;
        }
        if face[0] != face[1] && face[1] != face[2] && face[2] != face[0] {
            faces_indexed.push(face);
        }
    }
    let mesh = scad_mesh::Mesh {
        vertices,
        faces: faces_indexed,
    };
    Ok(mesh)
}

#[cfg(feature = "occt")]
fn occt_brep_volume(path: &Path) -> Result<f64, String> {
    use opencascade_sys::{
        b_rep_g_prop::BRepGProp,
        g_prop::GProps_new,
        if_select::IFSelect_ReturnStatus,
        message::Message_ProgressRange_new,
        step_control::{STEPControl_Reader_new, one_shape_step, read_step},
    };

    let mut reader = STEPControl_Reader_new();
    let status = read_step(reader.pin_mut(), path.to_string_lossy().into_owned());
    if status != IFSelect_ReturnStatus::IFSelect_RetDone {
        return Err("OpenCASCADE STEP volume reader rejected the file".to_owned());
    }
    reader.pin_mut().TransferRoots(&Message_ProgressRange_new());
    let shape = one_shape_step(&reader);
    if shape.IsNull() {
        return Err("OpenCASCADE STEP contains no shape".to_owned());
    }
    let mut properties = GProps_new();
    BRepGProp::VolumeProperties(&shape, properties.pin_mut(), true, false, false);
    let volume = properties.Mass().abs();
    if !volume.is_finite() || volume <= 0.0 {
        return Err("OpenCASCADE STEP contains no closed solid volume".to_owned());
    }
    Ok(volume)
}

#[cfg(feature = "occt")]
fn occt_max_normal_deviation(
    shape: &opencascade::primitives::Shape,
    deflection: f64,
) -> Result<f64, String> {
    let mut maximum = 0.0_f64;
    for face in shape.faces() {
        let face_shape = opencascade::primitives::Shape::from(&face);
        let mesh = face_shape
            .mesh_with_tolerance(deflection)
            .map_err(|error| format!("OpenCASCADE angular check failed: {error}"))?;
        for triangle in mesh.indices.as_chunks::<3>().0 {
            let [a, b, c] = triangle.map(|index| mesh.vertices[index]);
            let facet_normal = (b - a).cross(c - a);
            if facet_normal.length_squared() <= f64::EPSILON {
                continue;
            }
            let facet_normal = facet_normal.normalize();
            // Vertices on singularities (for example a cone apex) do not have
            // a unique surface normal; sample several interior points instead.
            for point in [
                (a + b + c) / 3.0,
                a * 0.6 + b * 0.2 + c * 0.2,
                a * 0.2 + b * 0.6 + c * 0.2,
                a * 0.2 + b * 0.2 + c * 0.6,
            ] {
                let surface_normal = face.normal_at(point).normalize();
                let dot = surface_normal.dot(facet_normal).abs().clamp(0.0, 1.0);
                maximum = maximum.max(dot.acos());
            }
        }
    }
    Ok(maximum)
}

#[cfg(feature = "occt")]
fn occt_timeout_error(path: &Path, timeout: std::time::Duration) -> String {
    if timeout.is_zero() {
        format!(
            "INCONCLUSIVE: OpenCASCADE import of {} timed out after 0 seconds",
            path.display()
        )
    } else {
        format!(
            "STEP importer could not read {} before the OpenCASCADE timeout ({} seconds)",
            path.display(),
            timeout.as_secs()
        )
    }
}

#[cfg(feature = "occt")]
fn import_occt_mesh(path: &Path) -> Result<(usize, usize, bool, scad_mesh::Mesh, String), String> {
    #[cfg(test)]
    #[allow(clippy::needless_return)] // the cfg(not(test)) block below is the real tail
    {
        let (solids, faces, brep_volume, mesh) = occt_import_local(path)?;
        return Ok((
            solids,
            faces,
            true,
            mesh,
            format!("OpenCASCADE triangulated STEP solid;volume={brep_volume:.17}"),
        ));
    }
    #[cfg(not(test))]
    {
        let output_path = std::env::temp_dir().join(format!(
            "scad-occt-{}-{}.stl",
            std::process::id(),
            STAGING_SEQUENCE.fetch_add(1, Ordering::Relaxed)
        ));
        let timeout = crate::process::occt_timeout();
        let mut command = Command::new(std::env::current_exe().map_err(|error| error.to_string())?);
        command.arg("__occt-tessellate").arg(path).arg(&output_path);
        let result = crate::process::run_with_timeout(&mut command, timeout);
        let result = match result {
            Err(crate::process::RunError::TimedOut) => {
                return Err(occt_timeout_error(path, timeout));
            }
            Err(crate::process::RunError::Io(error)) => {
                return Err(format!("OpenCASCADE child failed: {error}"));
            }
            Ok(result) if occt_output_truncated(&result) => {
                return Err(format!(
                    "INCONCLUSIVE: OpenCASCADE child output exceeded the {} byte capture limit",
                    crate::process::MAX_PROCESS_OUTPUT
                ));
            }
            Ok(result) if !result.status.success() => {
                return Err(format!(
                    "INCONCLUSIVE: OpenCASCADE child for {} exited with {}",
                    path.display(),
                    result.status
                ));
            }
            Ok(result) => result,
        };
        let metadata = String::from_utf8_lossy(&result.stdout);
        let mut fields = metadata.split_whitespace();
        let solids = fields
            .next()
            .and_then(|value| value.parse::<usize>().ok())
            .ok_or_else(|| "OpenCASCADE child returned invalid metadata".to_owned())?;
        let faces = fields
            .next()
            .and_then(|value| value.parse::<usize>().ok())
            .ok_or_else(|| "OpenCASCADE child returned invalid metadata".to_owned())?;
        let brep_volume = fields
            .next()
            .and_then(|value| value.parse::<f64>().ok())
            .ok_or_else(|| "OpenCASCADE child returned invalid metadata".to_owned())?;
        let mesh_result = scad_mesh::load(&output_path).map_err(|error| error.to_string());
        let _ = fs::remove_file(&output_path);
        let mesh = mesh_result?;
        Ok((
            solids,
            faces,
            true,
            mesh,
            format!("OpenCASCADE triangulated STEP solid;volume={brep_volume:.17}"),
        ))
    }
}

#[cfg(any(feature = "occt", all(test, unix)))]
fn occt_output_truncated(output: &crate::process::RunOutput) -> bool {
    output.truncated
}

#[cfg(feature = "occt")]
fn occt_import_local(input: &Path) -> Result<(usize, usize, f64, scad_mesh::Mesh), String> {
    let shape = opencascade::primitives::Shape::read_step(input)
        .map_err(|error| format!("OpenCASCADE STEP import failed: {error}"))?;
    let faces = shape.faces().count();
    if faces == 0 {
        return Err("OpenCASCADE STEP shape contains no faces".to_owned());
    }
    let brep_volume = occt_brep_volume(input)?;
    let mut mesh = occt_tessellate(&shape, 0.01)?;
    let mut converged = false;
    let mut last_volume_error = f64::INFINITY;
    let mut last_angle_error = f64::INFINITY;
    // Refine until tessellated volume agrees with exact GProp B-rep volume.
    for deflection in [0.003, 0.001, 0.0003, 0.0001] {
        let refined = occt_tessellate(&shape, deflection)?;
        let volume = refined.metrics().volume;
        last_volume_error = (volume - brep_volume).abs() / brep_volume;
        last_angle_error = occt_max_normal_deviation(&shape, deflection)?;
        if volume.is_finite()
            && volume > 0.0
            && last_volume_error <= 0.005
            && last_angle_error <= 0.1
        {
            mesh = refined;
            converged = true;
            break;
        }
        mesh = refined;
    }
    if !converged {
        return Err(format!(
            "OpenCASCADE triangulation did not meet 0.5% B-rep volume and 0.1 rad surface-normal bounds (volume error {last_volume_error:.5}, normal error {last_angle_error:.5} rad)"
        ));
    }
    let topology = mesh.topology();
    let metrics = mesh.metrics();
    if !topology.is_volume || !metrics.volume.is_finite() || metrics.volume <= 0.0 {
        return Err(format!(
            "OpenCASCADE STEP shape is not a closed solid (watertight={}, winding={}, volume={})",
            topology.is_watertight, topology.is_winding_consistent, metrics.volume
        ));
    }
    Ok((topology.body_count, faces, brep_volume, mesh))
}

#[cfg(feature = "occt")]
pub fn occt_tessellate_child(input: &Path, output: &Path) -> Result<(), String> {
    let (solids, faces, volume, mesh) = occt_import_local(input)?;
    let mut file = fs::File::create(output).map_err(|error| error.to_string())?;
    scad_mesh::write_stl(&mut file, &mesh).map_err(|error| error.to_string())?;
    println!("{solids} {faces} {volume:.17}");
    Ok(())
}

/// Import a STEP B-rep with OpenCASCADE and write the same analytic shape back out.
/// Prints the solid count, exact volume, and exact volume centroid for the parent.
#[cfg(feature = "occt")]
pub fn occt_write_step_child(input: &Path, output: &Path) -> Result<(), String> {
    use opencascade_sys::{
        b_rep_g_prop::BRepGProp,
        g_prop::{GProp_GProps_CentreOfMass, GProps_new},
        if_select::IFSelect_ReturnStatus,
        message::Message_ProgressRange_new,
        step_control::{STEPControl_Reader_new, read_step},
        top_abs::TopAbs_ShapeEnum,
        top_exp::TopExp_Explorer_new,
    };

    let mut reader = STEPControl_Reader_new();
    let status = read_step(reader.pin_mut(), input.to_string_lossy().into_owned());
    if status != IFSelect_ReturnStatus::IFSelect_RetDone {
        return Err("OpenCASCADE STEP reader rejected the input".to_owned());
    }
    reader.pin_mut().TransferRoots(&Message_ProgressRange_new());
    let shape = opencascade_sys::step_control::one_shape_step(&reader);
    if shape.IsNull() {
        return Err("OpenCASCADE STEP input contains no shape".to_owned());
    }
    let mut solids = TopExp_Explorer_new(&shape, TopAbs_ShapeEnum::TopAbs_SOLID);
    let mut solid_count = 0usize;
    while solids.More() {
        solid_count += 1;
        solids.pin_mut().Next();
    }
    if solid_count == 0 {
        return Err("OpenCASCADE STEP input contains no solid B-rep".to_owned());
    }
    let mut properties = GProps_new();
    BRepGProp::VolumeProperties(&shape, properties.pin_mut(), true, false, false);
    let volume = properties.Mass().abs();
    if !volume.is_finite() || volume <= 0.0 {
        return Err("OpenCASCADE STEP input contains no closed solid volume".to_owned());
    }
    let center = GProp_GProps_CentreOfMass(&properties);
    let centroid = [center.X(), center.Y(), center.Z()];
    if !centroid.iter().all(|coordinate| coordinate.is_finite()) {
        return Err("OpenCASCADE STEP input has no finite volume centroid".to_owned());
    }

    let imported = opencascade::primitives::Shape::read_step(input)
        .map_err(|error| format!("OpenCASCADE STEP import failed: {error}"))?;
    if imported.faces().count() == 0 {
        return Err("OpenCASCADE STEP input contains no B-rep faces".to_owned());
    }
    imported
        .write_step(output)
        .map_err(|error| format!("OpenCASCADE STEP export failed: {error}"))?;
    println!(
        "{solid_count} {volume:.17} {:.17} {:.17} {:.17}",
        centroid[0], centroid[1], centroid[2]
    );
    Ok(())
}

/// Round-trip a native B-rep through the OCCT child process, then atomically publish it.
#[cfg(feature = "occt")]
pub fn export_brep_step(input: &Path, output: &Path) -> io::Result<()> {
    if !input.is_file() {
        return Err(io::Error::new(
            io::ErrorKind::NotFound,
            format!("no STEP file {}", input.display()),
        ));
    }
    let parent = output
        .parent()
        .filter(|path| !path.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    fs::create_dir_all(parent)?;
    let staged = parent.join(format!(
        ".scad-step-{}-{}.tmp",
        std::process::id(),
        STAGING_SEQUENCE.fetch_add(1, Ordering::Relaxed)
    ));
    let result = (|| {
        let timeout = crate::process::occt_timeout();
        let mut command = Command::new(std::env::current_exe()?);
        command.arg("__occt-write-step").arg(input).arg(&staged);
        let result =
            crate::process::run_with_timeout(&mut command, timeout).map_err(
                |error| match error {
                    crate::process::RunError::TimedOut => io::Error::new(
                        io::ErrorKind::InvalidData,
                        format!(
                            "INCONCLUSIVE: OpenCASCADE STEP export timed out after {} seconds",
                            timeout.as_secs()
                        ),
                    ),
                    crate::process::RunError::Io(error) => error,
                },
            )?;
        if occt_output_truncated(&result) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!(
                    "INCONCLUSIVE: OpenCASCADE STEP export output exceeded the {} byte capture limit",
                    crate::process::MAX_PROCESS_OUTPUT
                ),
            ));
        }
        if !result.status.success() {
            let message = String::from_utf8_lossy(&result.stderr).trim().to_owned();
            return Err(io::Error::new(io::ErrorKind::InvalidData, message));
        }
        let metadata = String::from_utf8_lossy(&result.stdout);
        let mut fields = metadata
            .lines()
            .rev()
            .map(str::split_whitespace)
            .find(|fields| {
                let values = fields.clone().collect::<Vec<_>>();
                values.len() == 5
                    && values[0].parse::<usize>().is_ok()
                    && values[1..].iter().all(|value| value.parse::<f64>().is_ok())
            })
            .ok_or_else(|| {
                io::Error::new(
                    io::ErrorKind::InvalidData,
                    "OpenCASCADE STEP writer returned invalid metadata",
                )
            })?
            .map(str::to_owned)
            .collect::<Vec<_>>();
        let solid_count = fields
            .remove(0)
            .parse::<usize>()
            .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "invalid OCCT solid count"))?;
        if solid_count == 0 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "OpenCASCADE STEP writer reported no solids",
            ));
        }
        let volume = fields[0]
            .parse::<f64>()
            .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "invalid OCCT volume"))?;
        let centroid = [
            fields[1].parse::<f64>(),
            fields[2].parse::<f64>(),
            fields[3].parse::<f64>(),
        ]
        .map(|value| {
            value.map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "invalid OCCT centroid"))
        })
        .into_iter()
        .collect::<io::Result<Vec<_>>>()?;
        let source = fs::read_to_string(&staged)?;
        let mut step = source;
        append_brep_properties(&mut step, volume, [centroid[0], centroid[1], centroid[2]])?;
        fs::write(&staged, step)?;
        fs::rename(&staged, output)
    })();
    if result.is_err() {
        let _ = fs::remove_file(&staged);
    }
    result
}

#[cfg(all(test, unix))]
mod truncation_tests {
    use super::*;
    use std::{process::Command, time::Duration};

    #[test]
    fn truncated_occt_child_output_is_rejected() {
        let output = crate::process::run_with_timeout_test_cap(
            Command::new("sh").args(["-c", "printf 123456789"]),
            Duration::from_secs(5),
            4,
        )
        .unwrap();
        assert!(occt_output_truncated(&output));
    }
}

/// Builds provide no OCCT proof or B-rep writer, so this mode is explicitly not checked.
#[cfg(not(feature = "occt"))]
pub fn export_brep_step(_input: &Path, _output: &Path) -> io::Result<()> {
    Err(io::Error::other(
        "NOT CHECKED: B-rep STEP export requires a build with the occt feature",
    ))
}

fn inspect_step(
    path: &Path,
) -> Result<(usize, usize, bool, Metrics, scad_mesh::Topology, String), String> {
    let (solids, faces, proven, mesh, details) = imported_step_mesh(path)?;
    let metrics = mesh.metrics();
    let topology = mesh.topology();
    #[cfg(feature = "occt")]
    let metrics = if details.starts_with("OpenCASCADE triangulated STEP solid;volume=") {
        let mut metrics = metrics;
        metrics.volume = details
            .split_once(";volume=")
            .and_then(|(_, value)| value.parse().ok())
            .ok_or_else(|| "OpenCASCADE child returned invalid volume".to_owned())?;
        metrics
    } else {
        metrics
    };
    Ok((solids, faces, proven, metrics, topology, details))
}

/// Re-import a STEP file, compare its geometry with the corresponding STL,
/// and conservatively report inconclusive when analytic B-rep proof is absent.
pub fn run(step: &Path, stl: &Path) -> Outcome {
    if !step.is_file() {
        return usage(format!("ERROR: no file {}", step.display()));
    }
    if !stl.is_file() {
        return usage(format!("ERROR: no file {}", stl.display()));
    }
    let name = step
        .file_name()
        .and_then(|value| value.to_str())
        .unwrap_or("<step>");
    let (solids, faces, proven, brep_metrics, step_topology, proof_details) = match inspect_step(
        step,
    ) {
        Ok(metrics) => metrics,
        Err(error) => {
            if error.starts_with("INCONCLUSIVE:") {
                return Outcome::new(
                    Verdict::Inconclusive("step-occt-failure".to_owned()),
                    Vec::new(),
                )
                .with_stderr(vec![error]);
            }
            return fail(format!(
                "FAIL step {name}: the STEP does not re-import -- {} -- Hint: rebuild the part; only native Truck STEP geometry is supported",
                truncate(&error, 400)
            ));
        }
    };
    if solids < 1 || faces < 1 {
        return fail(format!(
            "FAIL step {name}: re-imported STEP has {solids} solid(s) and {faces} face(s) -- Hint: the exported shape is not a supported solid"
        ));
    }
    let stl_mesh = match scad_mesh::load(stl) {
        Ok(mesh) => mesh,
        Err(error) => return fail(format!("ERROR: cannot read {}: {error}", stl.display())),
    };
    let stl_is_volume = stl_mesh.topology().is_volume;
    let stl_metrics = stl_mesh.metrics();
    let stl_topology = stl_mesh.topology();
    let bound = brep_metrics.area * STL_TOLERANCE_MM + 1.0e-6 * brep_metrics.volume.abs();
    let diff = (brep_metrics.volume - stl_metrics.volume).abs();
    let bounds_error = match (brep_metrics.bounds, stl_metrics.bounds) {
        (Some(left), Some(right)) => (0..2)
            .flat_map(|side| (0..3).map(move |axis| (left[side][axis] - right[side][axis]).abs()))
            .fold(0.0_f64, f64::max),
        _ => f64::INFINITY,
    };
    let centroid_error = match (brep_metrics.center_mass, stl_metrics.center_mass) {
        (Some(left), Some(right)) => (0..3)
            .map(|axis| (left[axis] - right[axis]).abs())
            .fold(0.0_f64, f64::max),
        _ => f64::INFINITY,
    };
    let area_relative_error = (brep_metrics.area - stl_metrics.area).abs()
        / brep_metrics.area.abs().max(stl_metrics.area.abs());
    let mut judged = 0usize;
    if !brep_metrics.volume.is_finite()
        || !stl_metrics.volume.is_finite()
        || brep_metrics.volume <= 0.0
        || stl_metrics.volume <= 0.0
        || !brep_metrics.area.is_finite()
        || brep_metrics.area <= 0.0
    {
        return fail(format!(
            "FAIL step {}: STEP or STL has non-finite or non-positive solid metrics",
            step.file_name()
                .and_then(|value| value.to_str())
                .unwrap_or("<step>")
        ));
    }
    let head = format!(
        "step {name}: {solids} solid(s), {faces} faces, imported surface volume {:.3} mm^3, STL volume {:.3} mm^3 (|diff| {:.3}, bound {:.3}), AABB error {:.4} mm, centroid error {:.4} mm",
        brep_metrics.volume, stl_metrics.volume, diff, bound, bounds_error, centroid_error
    );
    if diff > bound {
        return fail(format!(
            "FAIL {head} -- Hint: the STEP and the STL are not the same shape (a stale file, or two different objects exported); rebuild both from the part script"
        ));
    }
    judged += 1;
    if bounds_error > STL_TOLERANCE_MM || centroid_error > STL_TOLERANCE_MM {
        return fail(format!(
            "FAIL {head} -- Hint: the STEP and STL bounds or volume centroid differ by more than {STL_TOLERANCE_MM:.2} mm"
        ));
    }
    judged += 2;
    if !area_relative_error.is_finite() || area_relative_error > MAX_STEP_STL_AREA_RELATIVE_CHANGE {
        return fail(format!(
            "FAIL {head}, surface area relative error {:.3}% -- Hint: the STEP and STL surface areas differ by more than {:.1}%",
            area_relative_error * 100.0,
            MAX_STEP_STL_AREA_RELATIVE_CHANGE * 100.0
        ));
    }
    judged += 1;
    if stl_topology.body_count != solids || stl_topology.split_count != solids {
        return fail(format!(
            "FAIL {head} -- Hint: STEP has {solids} disjoint solid(s), but STL has {} body component(s) and {} face component(s)",
            stl_topology.body_count, stl_topology.split_count
        ));
    }
    judged += 2;
    if !proven || !stl_is_volume {
        return Outcome::new(
            Verdict::Inconclusive("step-inconclusive".to_owned()),
            vec![format!(
                "INCONCLUSIVE {head} -- STEP proof: {proof_details}; the STL must also be a closed oriented volume"
            )],
        );
    }
    let step_genus =
        (2 * step_topology.split_count as i64 - step_topology.euler_number).div_euclid(2);
    let stl_genus = (2 * stl_topology.split_count as i64 - stl_topology.euler_number).div_euclid(2);
    if step_topology.is_volume && stl_is_volume && step_genus != stl_genus {
        return fail(format!(
            "FAIL {head} -- through-hole count differs: STEP {step_genus}, STL {stl_genus}"
        ));
    }
    if step_topology.is_volume && stl_is_volume {
        judged += 1;
    }
    match check_geometric_validation_properties(step) {
        Ok(GvpCheck::DeclaredButNotCompared { reason }) => {
            return Outcome::new(
                Verdict::Inconclusive("step-gvp-inconclusive".to_owned()),
                vec![
                    format!("NOT CHECKED {head}"),
                    format!("NOT CHECKED gvp: {reason}"),
                ],
            );
        }
        Ok(GvpCheck::Compared { count, .. }) => judged += count,
        Ok(GvpCheck::NoneDeclared) => {}
        Err(error) if error.starts_with("FAIL gvp ") => return fail(error),
        Err(error) => {
            return Outcome::new(
                Verdict::Inconclusive("step-inconclusive".to_owned()),
                vec![format!("NOT CHECKED gvp: {error}")],
            );
        }
    }
    Outcome::new(
        Verdict::Pass(
            Checked::new(judged).unwrap_or_else(|| unreachable!("STEP comparisons were judged")),
        ),
        vec![format!("OK   {head}")],
    )
}

/// Import validated, disjoint millimetre STEP solids as a compound triangle mesh.
/// Unsupported units, topology, or analytic geometry are rejected before a
/// mesh is returned; the tessellator must also preserve every STEP face.
pub fn import_mesh(input: &Path) -> Result<scad_mesh::Mesh, String> {
    let (solids, faces, proven, mesh, details) = imported_step_mesh(input)?;
    if solids == 0 || faces == 0 {
        return Err("STEP contains no supported solid faces".to_owned());
    }
    if !proven {
        return Err(format!("STEP failed proof: {details}"));
    }
    Ok(mesh)
}

/// Result of checking STEP geometric validation property declarations.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GvpCheck {
    NoneDeclared,
    Compared { count: usize, lines: Vec<String> },
    DeclaredButNotCompared { reason: String },
}

/// Compare single-solid, millimetre GVP declarations with the imported mesh.
pub fn check_geometric_validation_properties(input: &Path) -> Result<GvpCheck, String> {
    let source = fs::read_to_string(input).map_err(|error| error.to_string())?;
    let properties = match geometric_validation_properties(&source) {
        Ok(properties) => properties,
        Err(reason)
            if source
                .to_ascii_uppercase()
                .contains("GEOMETRIC VALIDATION PROPERTY") =>
        {
            return Ok(GvpCheck::DeclaredButNotCompared {
                reason: format!("declared GVP could not be read: {reason}"),
            });
        }
        Err(error) => return Err(error),
    };
    if properties.is_empty() {
        return Ok(GvpCheck::NoneDeclared);
    }
    // AP242 files can contain valid complex entities that ruststep does not
    // understand. The independent entity scanner can still provide units and
    // product structure, so use it when it has enough information to compare.
    let parsed = ruststep::parser::parse(&source).ok();
    let scale = if let Some(data) = parsed.as_ref().and_then(|exchange| exchange.data.first()) {
        match geometric_length_scale_mm(data) {
            Ok(scale) => scale,
            Err(reason) => return Ok(GvpCheck::DeclaredButNotCompared { reason }),
        }
    } else {
        match scanner_gvp_length_scale_mm(&source) {
            Some(scale) => scale,
            None => {
                let reason = if parsed.is_none() {
                    "ruststep cannot parse this file, declared GVP were not read"
                } else {
                    "geometric length unit is unavailable"
                };
                return Ok(GvpCheck::DeclaredButNotCompared {
                    reason: reason.to_owned(),
                });
            }
        }
    };
    let product_shapes =
        if let Some(data) = parsed.as_ref().and_then(|exchange| exchange.data.first()) {
            data.entities
                .iter()
                .filter(|entity| {
                    entity_records(entity)
                        .iter()
                        .any(|r| r.name == "PRODUCT_DEFINITION_SHAPE")
                })
                .count()
        } else {
            source
                .split(';')
                .filter(|chunk| {
                    chunk
                        .split_whitespace()
                        .collect::<String>()
                        .contains("=PRODUCT_DEFINITION_SHAPE(")
                })
                .count()
        };
    if product_shapes != 1 {
        return Ok(GvpCheck::DeclaredButNotCompared {
            reason: "multi-product file".to_owned(),
        });
    }
    let (_, _, _, mesh, _) = match imported_step_mesh(input) {
        Ok(imported) => imported,
        Err(reason) => {
            return Ok(GvpCheck::DeclaredButNotCompared {
                reason: format!("STEP mesh unavailable: {reason}"),
            });
        }
    };
    let metrics = mesh.metrics();
    let center = metrics
        .center_mass
        .ok_or_else(|| "GVP mesh centroid is unavailable".to_owned())?;
    let mut lines = Vec::new();
    for property in properties {
        let label = match property.kind {
            GvpKind::Volume => "volume",
            GvpKind::Area => "area",
            GvpKind::Centroid => "centroid",
        };
        let (declared, computed, within) = match property.kind {
            GvpKind::Volume => {
                let declared = property.value[0] * scale.powi(3);
                let bound = metrics.area * STL_TOLERANCE_MM + 1.0e-6 * metrics.volume.abs();
                (
                    format!("{declared:.6} mm^3"),
                    format!("{:.6} mm^3", metrics.volume),
                    (declared - metrics.volume).abs() <= bound,
                )
            }
            GvpKind::Area => {
                let declared = property.value[0] * scale.powi(2);
                // 0.1% is the existing refined-tessellation area convergence criterion.
                (
                    format!("{declared:.6} mm^2"),
                    format!("{:.6} mm^2", metrics.area),
                    (declared - metrics.area).abs()
                        <= metrics.area.abs() * MAX_REFINED_AREA_RELATIVE_CHANGE,
                )
            }
            GvpKind::Centroid => {
                let declared = property.value.map(|value| value * scale);
                let error = (0..3)
                    .map(|axis| (declared[axis] - center[axis]).abs())
                    .fold(0.0_f64, f64::max);
                (
                    format!(
                        "[{:.6}, {:.6}, {:.6}] mm",
                        declared[0], declared[1], declared[2]
                    ),
                    format!("[{:.6}, {:.6}, {:.6}] mm", center[0], center[1], center[2]),
                    error <= STL_TOLERANCE_MM,
                )
            }
        };
        if within {
            lines.push(format!(
                "PASS gvp {label}: declared {declared}, computed {computed}"
            ));
        } else {
            return Err(format!(
                "FAIL gvp {label}: declared {declared}, computed {computed}"
            ));
        }
    }
    Ok(GvpCheck::Compared {
        count: lines.len(),
        lines,
    })
}

fn scanner_gvp_length_scale_mm(text: &str) -> Option<f64> {
    let entities = scan_entities(text);
    let refs = |s: &str| -> Vec<u64> {
        s.split('#')
            .skip(1)
            .filter_map(|v| v.split(|c: char| !c.is_ascii_digit()).next()?.parse().ok())
            .collect()
    };
    let context_id = entities.iter().find_map(|(_, relation)| {
        if !relation.starts_with("PROPERTY_DEFINITION_REPRESENTATION(") {
            return None;
        }
        let r = refs(relation);
        let property = entities.get(r.first()?)?;
        if !property.starts_with("PROPERTY_DEFINITION(")
            || !quoted(property)
                .first()
                .is_some_and(|kind| kind.eq_ignore_ascii_case("geometric validation property"))
        {
            return None;
        }
        let rep = entities.get(r.get(1)?)?;
        rep.starts_with("REPRESENTATION(")
            .then(|| refs(rep).last().copied())
            .flatten()
    })?;
    let context = entities.get(&context_id)?;
    if !context.contains("GEOMETRIC_REPRESENTATION_CONTEXT") {
        return None;
    }
    let units = refs(context);
    let mut scales: Vec<f64> = Vec::new();
    for id in units {
        let unit = entities.get(&id)?;
        if !unit.contains("LENGTH_UNIT") {
            continue;
        }
        let scale = if unit.contains("CONVERSION_BASED_UNIT('MILLIMETRE'") {
            1.0
        } else if unit.contains("CONVERSION_BASED_UNIT('CENTIMETRE'") {
            10.0
        } else if unit.contains("CONVERSION_BASED_UNIT('DECIMETRE'") {
            100.0
        } else if unit.contains("CONVERSION_BASED_UNIT('METRE'") {
            1000.0
        } else if unit.contains("CONVERSION_BASED_UNIT('INCH'") {
            25.4
        } else if unit.contains(".MILLI.,.METRE.") {
            1.0
        } else if unit.contains(".CENTI.,.METRE.") {
            10.0
        } else if unit.contains(".DECI.,.METRE.") {
            100.0
        } else if unit.contains("SI_UNIT($,.METRE.)") {
            1000.0
        } else {
            return None;
        };
        scales.push(scale);
    }
    let first = *scales.first()?;
    scales
        .iter()
        .all(|s| s.to_bits() == first.to_bits())
        .then_some(first)
}

/// Return measured part occurrence metadata in assembly coordinates.
pub fn import_step_parts(input: &Path) -> Result<Vec<StepPart>, String> {
    let source = fs::read_to_string(input).map_err(|error| error.to_string())?;
    let (units_are_mm, solids) = load_step_solids(&source)?;
    if !units_are_mm || solids.is_empty() {
        return Err("STEP part metadata requires millimetre solids".to_owned());
    }
    let mut parts = Vec::with_capacity(solids.len());
    for imported in solids {
        if !compressed_shell_is_closed(&imported.shell) || !metrics_supported_shell(&imported.shell)
        {
            return Err("STEP part metadata is not proven for this shell".to_owned());
        }
        let (mut mesh, _, converged) = shell_metrics_and_mesh(&imported.shell)?;
        if !converged {
            return Err("STEP part metrics did not converge".to_owned());
        }
        apply_transform(&mut mesh, imported.transform)?;
        let metrics = mesh.metrics();
        let bbox = metrics
            .bounds
            .ok_or_else(|| "STEP part has no measured bounds".to_owned())?;
        if !metrics.volume.is_finite() || metrics.volume <= 0.0 {
            return Err("STEP part has no measured positive volume".to_owned());
        }
        parts.push(StepPart {
            product_name: imported.product_name,
            product_id: imported.product_id,
            instance_id: imported.instance_id,
            transform: imported.transform,
            volume: metrics.volume,
            bbox,
        });
    }
    Ok(parts)
}

/// Import a STEP solid and atomically write its triangle mesh as STL.
/// The destination is only replaced after full validation and serialization.
pub fn import_step_stl(input: &Path, output: &Path) -> io::Result<()> {
    let input = input.canonicalize()?;
    if !input.is_file() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "STEP input is not a file",
        ));
    }
    if output.canonicalize().is_ok_and(|path| path == input) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "STEP input and STL output paths must differ",
        ));
    }
    let mesh =
        import_mesh(&input).map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
    let output_name = output.file_name().ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            "STL output path has no file name",
        )
    })?;
    let mut staging_path = None;
    let mut staging_file = None;
    for _ in 0..100 {
        let sequence = STAGING_SEQUENCE.fetch_add(1, Ordering::Relaxed);
        let mut staging_name = std::ffi::OsString::from(".");
        staging_name.push(output_name);
        staging_name.push(format!(".{}.{}.tmp", std::process::id(), sequence));
        let candidate = output.with_file_name(staging_name);
        match fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&candidate)
        {
            Ok(file) => {
                staging_path = Some(candidate);
                staging_file = Some(file);
                break;
            }
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(error),
        }
    }
    let staging_path = staging_path.ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::AlreadyExists,
            "cannot reserve an STL staging file",
        )
    })?;
    let result = (|| {
        let Some(mut file) = staging_file.take() else {
            return Err(io::Error::other("reserved STL staging file disappeared"));
        };
        scad_mesh::write_stl(&mut file, &mesh)?;
        file.flush()?;
        file.sync_all()?;
        drop(file);
        fs::rename(&staging_path, output)
    })();
    if result.is_err() {
        let _ = fs::remove_file(&staging_path);
    }
    result
}

fn truncate(message: &str, max_chars: usize) -> String {
    let chars = message.chars().collect::<Vec<_>>();
    if chars.len() <= max_chars {
        message.to_owned()
    } else {
        chars[chars.len() - max_chars..].iter().collect()
    }
}

fn write_solid_step(path: &Path, solid: &Solid) -> io::Result<()> {
    write_solids_step(path, std::slice::from_ref(solid))
}

fn write_solids_step(path: &Path, solids: &[Solid]) -> io::Result<()> {
    write_solids_step_with_mesh_properties(path, solids, None)
}

fn write_solids_step_with_mesh_properties(
    path: &Path,
    solids: &[Solid],
    mesh_properties: Option<(Metrics, f64)>,
) -> io::Result<()> {
    if solids.is_empty() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "at least one STEP solid is required",
        ));
    }
    if solids.iter().any(|solid| !solid.is_geometric_consistent()) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "Truck solid is not geometrically consistent",
        ));
    }
    let compressed = solids.iter().map(Solid::compress).collect::<Vec<_>>();
    let mut models = StepModels::default();
    for solid in &compressed {
        models.push_solid(solid);
    }
    let mut step = CompleteStepDisplay::new(
        models,
        StepHeaderDescriptor {
            file_name: path
                .file_name()
                .and_then(|name| name.to_str())
                .unwrap_or("model.step")
                .to_owned(),
            organization_system: "scad-check step export".to_owned(),
            ..Default::default()
        },
    )
    .to_string();
    if let Some((metrics, deviation)) = mesh_properties {
        append_mesh_properties(&mut step, metrics, deviation)?;
    }
    ruststep::parser::parse(&step).map_err(|error| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            format!("Truck emitted invalid STEP: {error}"),
        )
    })?;
    fs::write(path, step)
}

/// Export an axis-aligned box as a real native STEP solid using Truck.
pub fn export_box_step(path: &Path, size_mm: [f64; 3]) -> io::Result<()> {
    if !size_mm
        .iter()
        .all(|dimension| dimension.is_finite() && *dimension > 0.0)
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "box dimensions must be finite and greater than zero",
        ));
    }
    let vertex = builder::vertex(Point3::new(0.0, 0.0, 0.0));
    let edge = builder::tsweep(&vertex, Vector3::unit_x() * size_mm[0]);
    let face = builder::tsweep(&edge, Vector3::unit_y() * size_mm[1]);
    let solid = builder::tsweep(&face, Vector3::unit_z() * size_mm[2]);
    write_solid_step(path, &solid)
}

/// Convert each closed, consistently oriented planar-faceted STL component
/// into a Truck solid and export all disjoint components as a STEP compound.
pub fn export_stl_step(input: &Path, output: &Path, deviation_mm: f64) -> io::Result<()> {
    if !deviation_mm.is_finite() || deviation_mm <= 0.0 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "deviation must be finite and greater than zero",
        ));
    }
    let mesh = scad_mesh::load(input)?;
    let topology = mesh.topology();
    let components = mesh.split();
    if components.is_empty()
        || !topology.is_volume
        || topology.body_count != components.len()
        || topology.split_count != components.len()
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "STL must contain closed, consistently oriented edge-connected volume components",
        ));
    }
    if !meshes_are_separated(&components) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "STL solid component AABBs overlap or are within 0.01 mm; compound layout is ambiguous",
        ));
    }
    let solids = components
        .iter()
        .map(mesh_to_solid)
        .collect::<io::Result<Vec<_>>>()?;
    write_solids_step_with_mesh_properties(output, &solids, Some((mesh.metrics(), deviation_mm)))
}

fn append_mesh_properties(step: &mut String, metrics: Metrics, deviation: f64) -> io::Result<()> {
    let center = metrics.center_mass.ok_or_else(|| {
        io::Error::new(io::ErrorKind::InvalidData, "mesh centroid is unavailable")
    })?;
    let end = step.rfind("ENDSEC;").ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            "Truck STEP DATA section is missing",
        )
    })?;
    // Id of the one entity whose text contains `marker` (the last `#N` before it).
    let only_id = |marker: &str| -> io::Result<u64> {
        let mut hits = step.match_indices(marker);
        match (hits.next(), hits.next()) {
            (Some((at, _)), None) => step[..at]
                .rfind('#')
                .and_then(|hash| {
                    step[hash + 1..]
                        .split(|c: char| !c.is_ascii_digit())
                        .next()?
                        .parse()
                        .ok()
                })
                .ok_or_else(|| io::Error::other(format!("no entity id before {marker}"))),
            _ => Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!("Truck STEP must contain exactly one {marker}"),
            )),
        }
    };
    let shape = only_id("PRODUCT_DEFINITION_SHAPE(")?;
    let context = only_id("GEOMETRIC_REPRESENTATION_CONTEXT")?;
    let mm = only_id("LENGTH_UNIT()")?;
    let max_id = step
        .lines()
        .filter_map(|line| line.trim_start().strip_prefix('#'))
        .filter_map(|line| line.split('=').next())
        .map(str::trim)
        .filter_map(|id| id.parse::<u64>().ok())
        .max()
        .unwrap_or(0);
    let n = max_id + 1;
    // Same chain as CAx-IF GVP files (NIST CTC): PROPERTY_DEFINITION -> PRODUCT_DEFINITION_SHAPE,
    // REPRESENTATION in the shape's geometric context, measures with mm-based DERIVED_UNITs.
    let [x, y, z] = center;
    let (volume, area) = (metrics.volume, metrics.area);
    let defs = [
        format!("#{}=DERIVED_UNIT_ELEMENT(#{mm},3.);", n),
        format!("#{}=DERIVED_UNIT((#{}));", n + 1, n),
        format!("#{}=DERIVED_UNIT_ELEMENT(#{mm},2.);", n + 2),
        format!("#{}=DERIVED_UNIT((#{}));", n + 3, n + 2),
        format!(
            "#{}=PROPERTY_DEFINITION('geometric validation property','volume',#{shape});",
            n + 4
        ),
        format!(
            "#{}=PROPERTY_DEFINITION_REPRESENTATION(#{},#{});",
            n + 5,
            n + 4,
            n + 6
        ),
        format!(
            "#{}=REPRESENTATION('volume',(#{}),#{context});",
            n + 6,
            n + 7
        ),
        format!(
            "#{}=MEASURE_REPRESENTATION_ITEM('volume measure',VOLUME_MEASURE({volume:.12}),#{});",
            n + 7,
            n + 1
        ),
        format!(
            "#{}=PROPERTY_DEFINITION('geometric validation property','surface area',#{shape});",
            n + 8
        ),
        format!(
            "#{}=PROPERTY_DEFINITION_REPRESENTATION(#{},#{});",
            n + 9,
            n + 8,
            n + 10
        ),
        format!(
            "#{}=REPRESENTATION('surface area',(#{}),#{context});",
            n + 10,
            n + 11
        ),
        format!(
            "#{}=MEASURE_REPRESENTATION_ITEM('surface area measure',AREA_MEASURE({area:.12}),#{});",
            n + 11,
            n + 3
        ),
        format!(
            "#{}=PROPERTY_DEFINITION('geometric validation property','centroid',#{shape});",
            n + 12
        ),
        format!(
            "#{}=PROPERTY_DEFINITION_REPRESENTATION(#{},#{});",
            n + 13,
            n + 12,
            n + 14
        ),
        format!(
            "#{}=REPRESENTATION('centroid',(#{}),#{context});",
            n + 14,
            n + 15
        ),
        format!(
            "#{}=CARTESIAN_POINT('centre point',({x:.12},{y:.12},{z:.12}));",
            n + 15
        ),
        format!(
            "#{}=PROPERTY_DEFINITION('faceted approximation','declared chordal deviation of the source mesh',#{shape});",
            n + 16
        ),
        format!(
            "#{}=PROPERTY_DEFINITION_REPRESENTATION(#{},#{});",
            n + 17,
            n + 16,
            n + 18
        ),
        format!(
            "#{}=REPRESENTATION('declared chordal deviation',(#{},#{}),#{context});",
            n + 18,
            n + 19,
            n + 20
        ),
        format!(
            "#{}=MEASURE_REPRESENTATION_ITEM('deviation',LENGTH_MEASURE({deviation:.12}),#{mm});",
            n + 19
        ),
        format!(
            "#{}=DESCRIPTIVE_REPRESENTATION_ITEM('faceted label','faceted from mesh; not exact');",
            n + 20
        ),
    ];
    step.insert_str(end, &(defs.join("\n") + "\n"));
    Ok(())
}

#[cfg(feature = "occt")]
fn append_brep_properties(step: &mut String, volume: f64, center: [f64; 3]) -> io::Result<()> {
    let end = step.rfind("ENDSEC;").ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            "OCCT STEP DATA section is missing",
        )
    })?;
    let first_id = |marker: &str| -> io::Result<u64> {
        step.match_indices(marker)
            .next()
            .and_then(|(at, _)| {
                step[..at].rfind('#').and_then(|hash| {
                    step[hash + 1..]
                        .split(|c: char| !c.is_ascii_digit())
                        .next()?
                        .parse()
                        .ok()
                })
            })
            .ok_or_else(|| io::Error::other(format!("no entity id before {marker}")))
    };
    let only_id = |marker: &str| -> io::Result<u64> {
        step.match_indices(marker)
            .next()
            .and_then(|(at, _)| {
                step[..at].rfind('#').and_then(|hash| {
                    step[hash + 1..]
                        .split(|c: char| !c.is_ascii_digit())
                        .next()?
                        .parse()
                        .ok()
                })
            })
            .ok_or_else(|| io::Error::other(format!("no entity id before {marker}")))
    };
    let shape = first_id("PRODUCT_DEFINITION_SHAPE(")?;
    let context = only_id("GEOMETRIC_REPRESENTATION_CONTEXT")?;
    let mm = only_id("LENGTH_UNIT()")?;
    let max_id = step
        .lines()
        .filter_map(|line| line.trim_start().strip_prefix('#'))
        .filter_map(|line| line.split('=').next())
        .map(str::trim)
        .filter_map(|id| id.parse::<u64>().ok())
        .max()
        .unwrap_or(0);
    let n = max_id + 1;
    let [x, y, z] = center;
    let defs = [
        format!("#{}=DERIVED_UNIT_ELEMENT(#{mm},3.);", n),
        format!("#{}=DERIVED_UNIT((#{}));", n + 1, n),
        format!(
            "#{}=PROPERTY_DEFINITION('geometric validation property','volume',#{shape});",
            n + 2
        ),
        format!(
            "#{}=PROPERTY_DEFINITION_REPRESENTATION(#{},#{});",
            n + 3,
            n + 2,
            n + 4
        ),
        format!(
            "#{}=REPRESENTATION('volume',(#{}),#{context});",
            n + 4,
            n + 5
        ),
        format!(
            "#{}=MEASURE_REPRESENTATION_ITEM('volume measure',VOLUME_MEASURE({volume:.12}),#{});",
            n + 5,
            n + 1
        ),
        format!(
            "#{}=PROPERTY_DEFINITION('geometric validation property','centroid',#{shape});",
            n + 6
        ),
        format!(
            "#{}=PROPERTY_DEFINITION_REPRESENTATION(#{},#{});",
            n + 7,
            n + 6,
            n + 8
        ),
        format!(
            "#{}=REPRESENTATION('centroid',(#{}),#{context});",
            n + 8,
            n + 9
        ),
        format!(
            "#{}=CARTESIAN_POINT('centre point',({x:.12},{y:.12},{z:.12}));",
            n + 9
        ),
    ];
    step.insert_str(end, &(defs.join("\n") + "\n"));
    Ok(())
}

fn mesh_to_solid(mesh: &scad_mesh::Mesh) -> io::Result<Solid> {
    if mesh.faces.is_empty() || !mesh.topology().is_volume {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "STL component is not a closed oriented volume",
        ));
    }
    let vertices = mesh
        .vertices
        .iter()
        .map(|point| builder::vertex(Point3::new(point[0], point[1], point[2])))
        .collect::<Vec<Vertex>>();
    let mut edges = HashMap::<(u32, u32), Edge>::new();
    let mut faces = Vec::with_capacity(mesh.faces.len());
    for triangle in &mesh.faces {
        let directed = [
            (triangle[0], triangle[1]),
            (triangle[1], triangle[2]),
            (triangle[2], triangle[0]),
        ];
        let mut boundary = Vec::with_capacity(3);
        for (start, end) in directed {
            if start == end {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "STL contains a degenerate edge",
                ));
            }
            let key = (start.min(end), start.max(end));
            let edge = edges.entry(key).or_insert_with(|| {
                builder::line(&vertices[key.0 as usize], &vertices[key.1 as usize])
            });
            boundary.push(if start < end {
                edge.clone()
            } else {
                edge.inverse()
            });
        }
        let wire: Wire = boundary.into();
        let face = builder::try_attach_plane(&[wire]).map_err(|error| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                format!("STL triangle could not form a planar Truck face: {error}"),
            )
        })?;
        faces.push(face);
    }
    let shell: truck_modeling::Shell = faces.into_iter().collect();
    Ok(Solid::new(vec![shell]))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn step_usage_error_prints_its_reason() {
        let outcome = usage("STEP file is malformed");
        assert!(matches!(outcome.verdict, Verdict::Usage(_)));
        assert_eq!(outcome.stderr_lines, ["ERROR: STEP file is malformed"]);
    }

    #[test]
    fn scanner_reads_gvp_even_when_unrelated_step_syntax_is_unparsable() {
        let gvp = "ISO-10303-21;\nHEADER;\nFILE_DESCRIPTION((''),'2;1');\nFILE_NAME('a','',(''),(''),'','','');\nFILE_SCHEMA(('AP214'));\nENDSEC;\nDATA;\n#1=PROPERTY_DEFINITION('geometric validation property','volume',$);\n#2=PROPERTY_DEFINITION_REPRESENTATION(#1,#3);\n#3=REPRESENTATION('volume',(#4),$);\n#4=MEASURE_REPRESENTATION_ITEM('volume',VOLUME_MEASURE(1000.),$);\nENDSEC;\nEND-ISO-10303-21;\n";
        let read = geometric_validation_properties(gvp).unwrap();
        assert_eq!(read.len(), 1);
        assert_eq!(read[0].kind, GvpKind::Volume);
        // The same declarations next to an entity ruststep cannot parse remain readable.
        let broken = gvp.replace(
            "#4=MEASURE_REPRESENTATION_ITEM('volume',VOLUME_MEASURE(1000.),$);",
            "#4=MEASURE_REPRESENTATION_ITEM('volume',VOLUME_MEASURE(1000.),$);\n#9=(;",
        );
        assert_eq!(geometric_validation_properties(&broken).unwrap().len(), 1);
    }

    #[test]
    fn declared_gvp_with_unparseable_step_has_a_typed_not_compared_reason() {
        let input = "ISO-10303-21;\nHEADER;\nFILE_DESCRIPTION((''),'2;1');\nENDSEC;\nDATA;\n#1=PROPERTY_DEFINITION('geometric validation property','volume',$);\n#2=PROPERTY_DEFINITION_REPRESENTATION(#1,#3);\n#3=REPRESENTATION('volume',(#4),$);\n#4=MEASURE_REPRESENTATION_ITEM('volume',VOLUME_MEASURE(1.),$);\n#9=(;\nENDSEC;\nEND-ISO-10303-21;\n";
        let path =
            std::env::temp_dir().join(format!("step-gvp-{}.step", scad_core::unique_suffix()));
        std::fs::write(&path, input).unwrap();
        let checked = check_geometric_validation_properties(&path).unwrap();
        let _ = std::fs::remove_file(path);
        assert_eq!(
            checked,
            GvpCheck::DeclaredButNotCompared {
                reason: "ruststep cannot parse this file, declared GVP were not read".to_owned()
            }
        );
    }

    #[test]
    fn unreadable_step_is_error_with_no_gvp_and_not_compared_when_gvp_is_declared() {
        let missing = std::env::temp_dir().join(format!(
            "step-gvp-missing-{}.step",
            scad_core::unique_suffix()
        ));
        assert!(check_geometric_validation_properties(&missing).is_err());

        let declared = std::env::temp_dir().join(format!(
            "step-gvp-declared-{}.step",
            scad_core::unique_suffix()
        ));
        std::fs::write(
            &declared,
            "ISO-10303-21;\nHEADER;\nFILE_DESCRIPTION((''),'2;1');\nENDSEC;\nDATA;\n#1=PROPERTY_DEFINITION('geometric validation property','volume',$);\n#2=PROPERTY_DEFINITION_REPRESENTATION(#1,#3);\n#3=REPRESENTATION('volume',(#4),$);\n#4=MEASURE_REPRESENTATION_ITEM('volume',VOLUME_MEASURE(1.),$);\n#9=(;\nENDSEC;\nEND-ISO-10303-21;\n",
        )
        .unwrap();
        assert!(matches!(
            check_geometric_validation_properties(&declared),
            Ok(GvpCheck::DeclaredButNotCompared { .. })
        ));
        let _ = std::fs::remove_file(declared);
    }

    #[test]
    fn scanner_reads_nist_ap242_gvp_by_measure_item_type() {
        let text = "#4335=PROPERTY_DEFINITION('geometric validation property','volume of NIST Complex Test Case 1',#4269);#4305=PROPERTY_DEFINITION_REPRESENTATION(#4335,#4320);#4320=REPRESENTATION('',(#635,#636,#3942),#4351);#635=MEASURE_REPRESENTATION_ITEM('volume measure',VOLUME_MEASURE(14644822.6361138),#639);#636=MEASURE_REPRESENTATION_ITEM('wetted area measure',AREA_MEASURE(807080.802199914),#640);#3942=CARTESIAN_POINT('centre point',(-2.29264395139875,-1.36345168588643,-32.2974419857648));";
        let values = geometric_validation_properties(text).unwrap();
        eprintln!(
            "values {values:?} item {:?}",
            text.split(';').find(|x| x.contains("#3942="))
        );
        assert_eq!(
            values,
            vec![
                Gvp {
                    kind: GvpKind::Volume,
                    value: [14644822.6361138, 0., 0.]
                },
                Gvp {
                    kind: GvpKind::Area,
                    value: [807080.802199914, 0., 0.]
                },
                Gvp {
                    kind: GvpKind::Centroid,
                    value: [-2.29264395139875, -1.36345168588643, -32.2974419857648]
                }
            ]
        );
    }

    #[test]
    fn scanner_returns_empty_when_no_geometric_validation_property_exists() {
        assert!(
            geometric_validation_properties("#1=PROPERTY_DEFINITION('Volume','',#2);")
                .unwrap()
                .is_empty()
        );
    }

    #[test]
    fn scanner_reads_gvp_from_nist_fixture_and_finds_context_units() {
        let text =
            include_str!("../../scad-check/tests/fixtures/pmi/nist_ctc_01_asme1_ap242-e1.stp");
        let values = geometric_validation_properties(text).unwrap();
        assert_eq!(values.len(), 3);
        assert_eq!(values[0].kind, GvpKind::Volume);
        assert_eq!(values[0].value[0], 14644822.6361138);
        assert_eq!(values[1].kind, GvpKind::Area);
        assert_eq!(values[1].value[0], 807080.802199914);
        assert_eq!(values[2].kind, GvpKind::Centroid);
        assert_eq!(
            values[2].value,
            [-2.29264395139875, -1.36345168588643, -32.2974419857648]
        );
        assert_eq!(scanner_gvp_length_scale_mm(text), Some(1.0));
    }

    #[cfg(feature = "occt")]
    #[test]
    fn positive_occt_reader_timeout_is_not_checked_but_zero_timeout_stays_inconclusive() {
        let path = Path::new("unsupported.step");
        assert!(
            occt_timeout_error(path, std::time::Duration::from_secs(1))
                .starts_with("STEP importer could not read")
        );
        assert!(occt_timeout_error(path, std::time::Duration::ZERO).starts_with("INCONCLUSIVE:"));
    }

    fn box_solid(origin: [f64; 3], size: [f64; 3]) -> Solid {
        let vertex = builder::vertex(Point3::new(origin[0], origin[1], origin[2]));
        let edge = builder::tsweep(&vertex, Vector3::unit_x() * size[0]);
        let face = builder::tsweep(&edge, Vector3::unit_y() * size[1]);
        builder::tsweep(&face, Vector3::unit_z() * size[2])
    }

    #[test]
    fn exports_a_native_step_box() -> io::Result<()> {
        let path = std::env::temp_dir().join(format!("scad-step-box-{}.step", std::process::id()));
        export_box_step(&path, [10.0, 10.0, 10.0])?;
        let (solids, faces, proven, metrics, _, _proof_details) =
            inspect_step(&path).map_err(|error| io::Error::other(error.to_string()))?;
        assert_eq!(solids, 1);
        assert_eq!(faces, 6);
        assert!(proven);
        let source = fs::read_to_string(&path)?;
        let filename = path.file_name().unwrap().to_str().unwrap();
        let header = source.split_once("ENDSEC;").unwrap().0;
        assert!(header.contains(&format!("'{filename}'")), "{header}");
        assert!(header.contains("'scad-check step export'"), "{header}");
        let exchange = ruststep::parser::parse(&source)
            .map_err(|error| io::Error::other(error.to_string()))?;
        let data = exchange.data.first().ok_or_else(|| {
            io::Error::new(io::ErrorKind::InvalidData, "STEP has no DATA section")
        })?;
        let table = Table::from_data_section(data);
        let step_shell = table
            .shell
            .values()
            .next()
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "STEP has no shell"))?;
        let compressed = table
            .to_compressed_shell(step_shell)
            .map_err(|error| io::Error::other(error.to_string()))?;
        assert!(compressed_shell_is_closed(&compressed));
        assert!((metrics.area - 600.0).abs() < 1.0e-8);
        assert!((metrics.volume - 1000.0).abs() < 1.0e-8);
        let _ = fs::remove_file(path);
        Ok(())
    }

    #[test]
    fn geometric_units_ignore_a_metre_used_only_by_density() -> io::Result<()> {
        let path = std::env::temp_dir().join(format!(
            "scad-step-density-unit-{}.step",
            std::process::id()
        ));
        export_box_step(&path, [1.0, 1.0, 1.0])?;
        let source = fs::read_to_string(&path)?;
        let end = source
            .rfind("ENDSEC;")
            .ok_or_else(|| io::Error::other("missing DATA end"))?;
        let source = format!(
            "{}\n#900001=(LENGTH_UNIT()NAMED_UNIT(*)SI_UNIT($,.METRE.));\n#900002=DERIVED_UNIT_ELEMENT(#900001,-3.);\n{}",
            &source[..end],
            &source[end..]
        );
        let exchange = ruststep::parser::parse(&source)
            .map_err(|error| io::Error::other(error.to_string()))?;
        let data = exchange
            .data
            .first()
            .ok_or_else(|| io::Error::other("missing DATA"))?;
        assert!(length_units_are_millimetres(data));
        assert_eq!(geometric_length_scale_mm(data).unwrap(), 1.0);
        let _ = fs::remove_file(path);
        Ok(())
    }

    #[test]
    fn assembly_unit_contexts_must_all_declare_millimetres() -> io::Result<()> {
        let path =
            std::env::temp_dir().join(format!("scad-step-units-{}.step", std::process::id()));
        export_box_step(&path, [1.0, 1.0, 1.0])?;
        let source = fs::read_to_string(&path)?;
        let unit_line = source
            .lines()
            .find(|line| line.contains("LENGTH_UNIT()") && line.contains(".MILLI."))
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "STEP has no mm unit"))?;
        let max_id = source
            .lines()
            .filter_map(|line| line.trim_start().strip_prefix('#'))
            .filter_map(|line| line.split_once('=').map(|(id, _)| id.trim()))
            .filter_map(|id| id.parse::<u64>().ok())
            .max()
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "STEP has no entities"))?;
        let unit_entity = unit_line
            .split_once('=')
            .map(|(_, record)| record.trim())
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "malformed unit entity"))?;
        let duplicate_mm = format!("#{} = {unit_entity}", max_id + 1);
        let data_end = source
            .rfind("ENDSEC;")
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "STEP has no DATA end"))?;
        let repeated_mm = format!(
            "{}\n{}\n{}",
            &source[..data_end],
            duplicate_mm,
            &source[data_end..]
        );
        let exchange = ruststep::parser::parse(&repeated_mm)
            .map_err(|error| io::Error::other(error.to_string()))?;
        assert!(length_units_are_millimetres(
            exchange.data.first().ok_or_else(|| {
                io::Error::new(io::ErrorKind::InvalidData, "STEP has no DATA section")
            })?
        ));

        let mixed = source.replacen(unit_entity, &unit_entity.replace(".MILLI.", "$"), 1);
        let exchange =
            ruststep::parser::parse(&mixed).map_err(|error| io::Error::other(error.to_string()))?;
        assert!(!length_units_are_millimetres(
            exchange.data.first().ok_or_else(|| {
                io::Error::new(io::ErrorKind::InvalidData, "STEP has no DATA section")
            })?
        ));
        let _ = fs::remove_file(path);
        Ok(())
    }

    #[test]
    fn open_compressed_shell_is_not_proven_closed() -> io::Result<()> {
        let path = std::env::temp_dir().join(format!("scad-step-open-{}.step", std::process::id()));
        export_box_step(&path, [10.0, 10.0, 10.0])?;
        let source = fs::read_to_string(&path)?;
        let _ = fs::remove_file(path);
        let exchange = ruststep::parser::parse(&source)
            .map_err(|error| io::Error::other(error.to_string()))?;
        let data = exchange.data.first().ok_or_else(|| {
            io::Error::new(io::ErrorKind::InvalidData, "STEP has no DATA section")
        })?;
        let table = Table::from_data_section(data);
        let step_shell = table
            .shell
            .values()
            .next()
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "STEP has no shell"))?;
        let mut compressed = table
            .to_compressed_shell(step_shell)
            .map_err(|error| io::Error::other(error.to_string()))?;
        assert!(compressed_shell_is_closed(&compressed));
        compressed.faces[0].boundaries[0].pop();
        assert!(!compressed_shell_is_closed(&compressed));
        Ok(())
    }

    #[test]
    fn imports_exports_and_checks_disjoint_step_solids() -> io::Result<()> {
        let suffix = format!("{}-compound", std::process::id());
        let source = std::env::temp_dir().join(format!("scad-step-{suffix}.step"));
        let stl = std::env::temp_dir().join(format!("scad-step-{suffix}.stl"));
        let roundtrip = std::env::temp_dir().join(format!("scad-step-{suffix}-roundtrip.step"));
        let solids = [
            box_solid([0.0, 0.0, 0.0], [2.0, 2.0, 2.0]),
            box_solid([20.0, 0.0, 0.0], [2.0, 2.0, 2.0]),
        ];
        write_solids_step(&source, &solids)?;

        let (solid_count, face_count, proven, metrics, _, _proof_details) =
            inspect_step(&source).map_err(|error| io::Error::other(error.to_string()))?;
        assert_eq!(solid_count, 2);
        assert_eq!(face_count, 12);
        assert!(proven);
        assert!((metrics.volume - 16.0).abs() < 1.0e-8);
        assert_eq!(metrics.bounds, Some([[0.0, 0.0, 0.0], [22.0, 2.0, 2.0]]));
        assert_eq!(metrics.center_mass, Some([11.0, 1.0, 1.0]));

        let mesh = import_mesh(&source).map_err(|error| io::Error::other(error.to_string()))?;
        assert_eq!(mesh.topology().body_count, 2);
        assert_eq!(mesh.topology().split_count, 2);
        import_step_stl(&source, &stl)?;
        let stl_mesh = scad_mesh::load(&stl)?;
        assert_eq!(stl_mesh.topology().body_count, 2);
        export_stl_step(&stl, &roundtrip, 0.01)?;
        let (roundtrip_solids, _, roundtrip_proven, _, _, _proof_details) =
            inspect_step(&roundtrip).map_err(|error| io::Error::other(error.to_string()))?;
        assert_eq!(roundtrip_solids, 2);
        assert!(roundtrip_proven);

        let _ = fs::remove_file(source);
        let _ = fs::remove_file(stl);
        let _ = fs::remove_file(roundtrip);
        Ok(())
    }

    #[test]
    fn imports_external_step_assembly_with_child_placements() -> io::Result<()> {
        let suffix = format!("{}-external-assembly", std::process::id());
        let source = std::env::temp_dir().join(format!("scad-step-{suffix}.step"));
        let stl = std::env::temp_dir().join(format!("scad-step-{suffix}.stl"));
        let roundtrip = std::env::temp_dir().join(format!("scad-step-{suffix}-roundtrip.step"));
        let translated = std::env::temp_dir().join(format!("scad-step-{suffix}-translated.step"));
        let rotated = std::env::temp_dir().join(format!("scad-step-{suffix}-rotated.step"));
        fs::write(
            &source,
            include_str!("../tests/fixtures/step/analytic-compound.step"),
        )?;
        let (solids, faces, proven, metrics, _, proof_details) =
            inspect_step(&source).map_err(|error| io::Error::other(error.to_string()))?;
        assert_eq!(solids, 2);
        assert_eq!(faces, 9);
        assert!(proven, "{proof_details}");
        assert!(metrics.volume.is_finite() && metrics.volume > 0.0);
        assert!(metrics.center_mass.is_some());
        let imported = import_mesh(&source).map_err(io::Error::other)?;
        assert_eq!(imported.topology().body_count, 2);
        assert_eq!(imported.topology().split_count, 2);
        import_step_stl(&source, &stl)?;
        assert!(scad_mesh::load(&stl)?.topology().is_volume);
        let fixture = include_str!("../tests/fixtures/step/analytic-compound.step");
        let translated_source = fixture.replace(
            "#16 = CARTESIAN_POINT('',(0.,0.,0.));",
            "#16 = CARTESIAN_POINT('',(100.,0.,0.));",
        );
        assert_ne!(
            translated_source, fixture,
            "fixture placement anchor changed"
        );
        fs::write(&translated, translated_source)?;
        let (translated_solids, _, translated_proven, translated_metrics, _, details) =
            inspect_step(&translated).map_err(|error| io::Error::other(error.to_string()))?;
        assert_eq!(translated_solids, 2);
        assert!(translated_proven, "{details}");
        let translated_bounds = translated_metrics.bounds.unwrap();
        assert!((translated_bounds[1][0] - 110.0).abs() < 1.0e-6);
        assert_eq!(run(&translated, &stl).verdict, Verdict::Fail);
        let rotated_source = fixture.replace(
            "#18 = DIRECTION('',(1.,0.,-0.));",
            "#18 = DIRECTION('',(0.,1.,0.));",
        );
        assert_ne!(
            rotated_source, fixture,
            "fixture placement direction changed"
        );
        fs::write(&rotated, rotated_source)?;
        let (rotated_solids, _, rotated_proven, rotated_metrics, _, details) =
            inspect_step(&rotated).map_err(|error| io::Error::other(error.to_string()))?;
        assert_eq!(rotated_solids, 2);
        assert!(rotated_proven, "{details}");
        let rotated_bounds = rotated_metrics.bounds.unwrap();
        assert!((rotated_bounds[0][0] + 8.0).abs() < 1.0e-6);
        assert_eq!(run(&rotated, &stl).verdict, Verdict::Fail);
        export_stl_step(&stl, &roundtrip, 0.01)?;
        let (roundtrip_solids, _, roundtrip_proven, _, _, roundtrip_details) =
            inspect_step(&roundtrip).map_err(|error| io::Error::other(error.to_string()))?;
        assert_eq!(roundtrip_solids, 2);
        assert!(roundtrip_proven, "{roundtrip_details}");
        let _ = fs::remove_file(source);
        let _ = fs::remove_file(stl);
        let _ = fs::remove_file(roundtrip);
        let _ = fs::remove_file(translated);
        let _ = fs::remove_file(rotated);
        Ok(())
    }

    #[test]
    fn assembly_occurrence_with_missing_product_definition_is_rejected() {
        let fixture = include_str!("../tests/fixtures/step/analytic-compound.step");
        let broken = fixture.replace(
            "#493 = NEXT_ASSEMBLY_USAGE_OCCURRENCE('2','','',#5,#380,$);",
            "#493 = NEXT_ASSEMBLY_USAGE_OCCURRENCE('2','','',#5,#999999,$);",
        );
        assert_ne!(broken, fixture, "fixture occurrence anchor must exist");
        let error = match load_step_solids(&broken) {
            Err(error) => error,
            Ok(_) => panic!("missing product must not disappear"),
        };
        assert!(error.contains("missing product definition"), "{error}");
    }

    #[test]
    fn imports_analytic_cylinder_fixture_and_round_trips_as_stl() -> io::Result<()> {
        let path =
            std::env::temp_dir().join(format!("scad-step-cylinder-{}.step", std::process::id()));
        let stl =
            std::env::temp_dir().join(format!("scad-step-cylinder-{}.stl", std::process::id()));
        let roundtrip = std::env::temp_dir().join(format!(
            "scad-step-cylinder-{}-roundtrip.step",
            std::process::id()
        ));
        fs::write(
            &path,
            include_str!("../tests/fixtures/step/analytic-cylinder.step"),
        )?;
        let (solids, faces, proven, metrics, _, proof_details) =
            inspect_step(&path).map_err(|error| io::Error::other(error.to_string()))?;
        assert_eq!(solids, 1);
        assert_eq!(faces, 3);
        assert!(proven, "{proof_details}");
        assert!((metrics.volume - std::f64::consts::PI * 9.0 * 8.0).abs() < 0.1);
        import_step_stl(&path, &stl)?;
        let mut imported_mesh = scad_mesh::load(&stl)?;
        assert!(imported_mesh.topology().is_volume);
        // STL stores coordinates as float32, so round-tripping an analytic
        // cylinder incurs a small, expected quantization error.
        assert!((imported_mesh.metrics().volume - metrics.volume).abs() < 1.0e-3);
        export_stl_step(&stl, &roundtrip, 0.01)?;
        let (_, _, roundtrip_proven, roundtrip_metrics, _, _) =
            inspect_step(&roundtrip).map_err(|error| io::Error::other(error.to_string()))?;
        assert!(roundtrip_proven);
        assert!((roundtrip_metrics.volume - metrics.volume).abs() < 0.1);
        // A wrong analytic radius must fail against the STEP cylinder. Scaling
        // the measured mesh creates a concrete negative volume case (~0.729x).
        for vertex in &mut imported_mesh.vertices {
            for coordinate in vertex {
                *coordinate *= 0.9;
            }
        }
        let wrong_volume_stl = std::env::temp_dir().join(format!(
            "scad-step-cylinder-{}-wrong-volume.stl",
            std::process::id()
        ));
        scad_mesh::write_stl(&mut fs::File::create(&wrong_volume_stl)?, &imported_mesh)?;
        assert_eq!(run(&path, &wrong_volume_stl).verdict, Verdict::Fail);
        let _ = fs::remove_file(path);
        let _ = fs::remove_file(stl);
        let _ = fs::remove_file(roundtrip);
        let _ = fs::remove_file(wrong_volume_stl);
        Ok(())
    }

    #[cfg(feature = "occt")]
    #[test]
    fn occt_imports_sphere_and_cone_and_rejects_mismatched_stl() -> io::Result<()> {
        use opencascade::primitives::Shape as OcctShape;

        let suffix = format!("{}-occt", std::process::id());
        let box_step = std::env::temp_dir().join(format!("scad-step-{suffix}-box.step"));
        let box_stl = std::env::temp_dir().join(format!("scad-step-{suffix}-box.stl"));
        OcctShape::box_with_dimensions(10.0, 8.0, 6.0)
            .write_step(&box_step)
            .map_err(io::Error::other)?;
        import_step_stl(&box_step, &box_stl)?;
        let box_mesh = scad_mesh::load(&box_stl)?;
        assert!((box_mesh.metrics().volume - 480.0).abs() < 1e-8);
        assert!((box_mesh.metrics().area - 376.0).abs() < 1e-8);
        assert_eq!(
            run(&box_step, &box_stl).verdict,
            Verdict::Pass(
                Checked::new(7)
                    .unwrap_or_else(|| unreachable!("seven STEP comparisons were judged"))
            )
        );

        let sphere_step = std::env::temp_dir().join(format!("scad-step-{suffix}-sphere.step"));
        let sphere_stl = std::env::temp_dir().join(format!("scad-step-{suffix}-sphere.stl"));
        let sphere = OcctShape::sphere(10.0).build();
        sphere.write_step(&sphere_step).map_err(io::Error::other)?;

        let sphere_brep_volume = occt_brep_volume(&sphere_step).map_err(io::Error::other)?;
        let analytic_sphere_volume = 4.0 * std::f64::consts::PI * 10.0_f64.powi(3) / 3.0;
        assert!(
            (sphere_brep_volume - analytic_sphere_volume).abs() / analytic_sphere_volume < 0.01
        );
        import_step_stl(&sphere_step, &sphere_stl)?;
        let sphere_mesh = scad_mesh::load(&sphere_stl)?;
        assert!(
            (sphere_mesh.metrics().volume - analytic_sphere_volume).abs() / analytic_sphere_volume
                < 0.01,
            "sphere mesh volume {} differs from analytic volume {analytic_sphere_volume}",
            sphere_mesh.metrics().volume
        );
        assert!(run(&sphere_step, &sphere_stl).verdict.is_pass());
        let analytic_sphere_area = 4.0 * std::f64::consts::PI * 10.0_f64.powi(2);
        assert!(
            (sphere_mesh.metrics().area - analytic_sphere_area).abs() / analytic_sphere_area
                < 0.005,
            "sphere mesh area {} differs from analytic area {analytic_sphere_area}",
            sphere_mesh.metrics().area
        );

        let different_shape_stl = std::env::temp_dir().join(format!("scad-step-{suffix}-box.stl"));
        let box_mesh = scad_mesh::Mesh {
            vertices: vec![
                [0.0, 0.0, 0.0],
                [1.0, 0.0, 0.0],
                [1.0, 1.0, 0.0],
                [0.0, 1.0, 0.0],
                [0.0, 0.0, 1.0],
                [1.0, 0.0, 1.0],
                [1.0, 1.0, 1.0],
                [0.0, 1.0, 1.0],
            ],
            faces: vec![
                [0, 2, 1],
                [0, 3, 2],
                [4, 5, 6],
                [4, 6, 7],
                [0, 1, 5],
                [0, 5, 4],
                [1, 2, 6],
                [1, 6, 5],
                [2, 3, 7],
                [2, 7, 6],
                [3, 0, 4],
                [3, 4, 7],
            ],
        };
        scad_mesh::write_stl(&mut fs::File::create(&different_shape_stl)?, &box_mesh)?;
        assert_eq!(
            run(&sphere_step, &different_shape_stl).verdict,
            Verdict::Fail
        );

        let cone_step = std::env::temp_dir().join(format!("scad-step-{suffix}-cone.step"));
        let cone_stl = std::env::temp_dir().join(format!("scad-step-{suffix}-cone.stl"));
        let cone = OcctShape::cone()
            .bottom_radius(10.0)
            .top_radius(0.0)
            .height(20.0)
            .build();
        cone.write_step(&cone_step).map_err(io::Error::other)?;
        let cone_brep_volume = occt_brep_volume(&cone_step).map_err(io::Error::other)?;
        let analytic_cone_volume = std::f64::consts::PI * 10.0_f64.powi(2) * 20.0 / 3.0;
        assert!((cone_brep_volume - analytic_cone_volume).abs() / analytic_cone_volume < 0.01);
        import_step_stl(&cone_step, &cone_stl)?;
        let cone_mesh = scad_mesh::load(&cone_stl)?;
        assert!(
            (cone_mesh.metrics().volume - analytic_cone_volume).abs() / analytic_cone_volume < 0.01,
            "cone mesh volume {} differs from analytic volume {analytic_cone_volume}",
            cone_mesh.metrics().volume
        );
        let analytic_cone_area = std::f64::consts::PI * 10.0 * (10.0 + 500.0_f64.sqrt());
        assert!(
            (cone_mesh.metrics().area - analytic_cone_area).abs() / analytic_cone_area < 0.005,
            "cone mesh area {} differs from analytic area {analytic_cone_area}",
            cone_mesh.metrics().area
        );
        assert!(run(&cone_step, &cone_stl).verdict.is_pass());

        // OCCT refines against its 0.001 mm deflection target and requires
        // volume error <= 0.5% plus a 0.1 rad surface-normal bound.
        let torus_step = std::env::temp_dir().join(format!("scad-step-{suffix}-torus.step"));
        let torus_stl = std::env::temp_dir().join(format!("scad-step-{suffix}-torus.stl"));
        let torus_major_radius = 20.0;
        let torus_minor_radius = 10.0;
        OcctShape::torus()
            .radius_1(torus_major_radius)
            .radius_2(torus_minor_radius)
            .build()
            .write_step(&torus_step)
            .map_err(io::Error::other)?;
        let analytic_torus_volume =
            2.0 * std::f64::consts::PI.powi(2) * torus_major_radius * torus_minor_radius.powi(2);
        let analytic_torus_area =
            4.0 * std::f64::consts::PI.powi(2) * torus_major_radius * torus_minor_radius;
        let torus_brep_volume = occt_brep_volume(&torus_step).map_err(io::Error::other)?;
        assert!((torus_brep_volume - analytic_torus_volume).abs() / analytic_torus_volume < 1e-8);
        import_step_stl(&torus_step, &torus_stl)?;
        let torus_mesh = scad_mesh::load(&torus_stl)?;
        assert!(
            (torus_mesh.metrics().volume - analytic_torus_volume).abs() / analytic_torus_volume
                < 0.005
        );
        assert!(
            (torus_mesh.metrics().area - analytic_torus_area).abs() / analytic_torus_area < 0.005
        );
        assert!(run(&torus_step, &torus_stl).verdict.is_pass());

        let garbage = std::env::temp_dir().join(format!("scad-step-{suffix}-garbage.step"));
        fs::write(&garbage, "not a STEP document")?;
        assert!(import_mesh(&garbage).is_err());
        assert_eq!(run(&garbage, &sphere_stl).verdict, Verdict::Fail);

        for path in [
            box_step,
            box_stl,
            sphere_step,
            sphere_stl,
            different_shape_stl,
            cone_step,
            cone_stl,
            torus_step,
            torus_stl,
            garbage,
        ] {
            let _ = fs::remove_file(path);
        }
        Ok(())
    }

    #[test]
    fn rejects_overlapping_step_compound_solids() -> io::Result<()> {
        let path =
            std::env::temp_dir().join(format!("scad-step-overlap-{}.step", std::process::id()));
        let solids = [
            box_solid([0.0, 0.0, 0.0], [2.0, 2.0, 2.0]),
            box_solid([1.5, 0.0, 0.0], [2.0, 2.0, 2.0]),
        ];
        write_solids_step(&path, &solids)?;
        let error = import_mesh(&path).expect_err("overlapping solid AABBs must not be hidden");
        assert!(error.contains("AABBs overlap"));
        let _ = fs::remove_file(path);
        Ok(())
    }

    #[test]
    fn invalid_box_dimensions_are_rejected() {
        let path =
            std::env::temp_dir().join(format!("scad-step-invalid-{}.step", std::process::id()));
        assert_eq!(
            export_box_step(&path, [10.0, 0.0, 10.0])
                .err()
                .map(|error| error.kind()),
            Some(io::ErrorKind::InvalidInput)
        );
    }
}
