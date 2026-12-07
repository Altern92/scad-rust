//! One engineering model of a project: parts, their positioned instances and the declarations
//! that name them. Declarations keep their raw JSON; IDs are the strings checkers already print.
//! Name resolution is the single rule every checker shares (see [`resolve_name`]).
use serde_json::Value;
use std::fmt;
use std::path::PathBuf;

/// `parts/<x>.scad` stem.
#[derive(Clone, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct PartId(pub String);
/// `build/positioned/<x>.stl` stem.
#[derive(Clone, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct InstanceId(pub String);
/// `behavior.json` bodies key.
#[derive(Clone, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct BodyId(pub String);
/// check_limits key, e.g. `joints.json contacts[a|b]`.
#[derive(Clone, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct JointId(pub String);
/// check_limits key, e.g. `loads.json cases[name]`.
#[derive(Clone, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct ScenarioId(pub String);
/// Stable material profile identifier from `materials.toml`.
#[derive(Clone, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct MaterialId(pub String);

#[derive(Clone, Debug, PartialEq)]
pub struct Part {
    pub id: PartId,
    pub scad: PathBuf,
    pub material: Option<MaterialId>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Instance {
    pub id: InstanceId,
    /// The part this instance was rendered from, when its stem names one.
    pub part: Option<PartId>,
    pub stl: PathBuf,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Body {
    pub id: BodyId,
    pub instances: Vec<InstanceId>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Joint {
    pub id: JointId,
    pub a: String,
    pub b: String,
    /// Declaration file, e.g. `joints.json`.
    pub source: String,
    pub raw: Value,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ScenarioKind {
    Load,
    Motion,
    Metal,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Scenario {
    pub id: ScenarioId,
    pub kind: ScenarioKind,
    pub raw: Value,
}

/// A declaration naming something the model cannot resolve. A checker meeting one never PASSes.
#[derive(Clone, Debug, PartialEq)]
pub struct Dangling {
    /// Where the name was declared, e.g. `loads.json cases[c1].part`.
    pub source: String,
    pub name: String,
    pub error: ResolveError,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Model {
    pub parts: Vec<Part>,
    pub instances: Vec<Instance>,
    pub bodies: Vec<Body>,
    pub joints: Vec<Joint>,
    pub scenarios: Vec<Scenario>,
    pub dangling: Vec<Dangling>,
}

/// Why a name did not resolve; both are usage errors (exit 4).
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ResolveError {
    Missing(String),
    /// The name matched two or more candidates case-insensitively and none exactly.
    Ambiguous(String, Vec<String>),
}

impl fmt::Display for ResolveError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Missing(name) => write!(f, "no part named '{name}'"),
            Self::Ambiguous(name, matches) => write!(
                f,
                "'{name}' is ambiguous: it matches {} (names that differ only in case) -- name one exactly",
                matches.join(", ")
            ),
        }
    }
}

/// The shared rule: one exact match wins; else a single case-insensitive match; two or more
/// case-insensitive (or duplicate exact) matches are ambiguous; none is missing.
pub fn resolve_name<'a>(
    candidates: impl IntoIterator<Item = &'a str>,
    name: &str,
) -> Result<&'a str, ResolveError> {
    let lower = name.to_lowercase();
    let folded: Vec<&str> = candidates
        .into_iter()
        .filter(|c| c.to_lowercase() == lower)
        .collect();
    let exact: Vec<&str> = folded.iter().copied().filter(|c| *c == name).collect();
    match (exact.as_slice(), folded.as_slice()) {
        ([one], _) | ([], [one]) => Ok(one),
        ([], []) => Err(ResolveError::Missing(name.to_owned())),
        (_, many) => Err(ResolveError::Ambiguous(
            name.to_owned(),
            many.iter().map(|s| (*s).to_owned()).collect(),
        )),
    }
}

impl Model {
    /// The positioned instance a declaration names.
    pub fn resolve(&self, name: &str) -> Result<&Instance, ResolveError> {
        let id = resolve_name(self.instances.iter().map(|i| i.id.0.as_str()), name)?;
        self.instances
            .iter()
            .find(|i| i.id.0 == id)
            .ok_or_else(|| ResolveError::Missing(name.to_owned()))
    }

    /// The part (`parts/<x>.scad`) a declaration names.
    pub fn resolve_part(&self, name: &str) -> Result<&Part, ResolveError> {
        let id = resolve_name(self.parts.iter().map(|p| p.id.0.as_str()), name)?;
        self.parts
            .iter()
            .find(|p| p.id.0 == id)
            .ok_or_else(|| ResolveError::Missing(name.to_owned()))
    }

    /// Record `name` from `source` as dangling unless it resolves to an instance.
    pub fn check_name(&mut self, source: String, name: &str) {
        if let Err(error) = self.resolve(name) {
            self.dangling.push(Dangling {
                source,
                name: name.to_owned(),
                error,
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn model(names: &[&str]) -> Model {
        Model {
            instances: names
                .iter()
                .map(|n| Instance {
                    id: InstanceId((*n).into()),
                    part: None,
                    stl: PathBuf::from(format!("{n}.stl")),
                })
                .collect(),
            ..Model::default()
        }
    }

    #[test]
    fn exact_wins_then_unique_case_insensitive() {
        let m = model(&["Arm", "arm", "Base"]);
        assert_eq!(m.resolve("arm").map(|i| i.id.0.as_str()), Ok("arm"));
        assert_eq!(m.resolve("base").map(|i| i.id.0.as_str()), Ok("Base"));
    }

    #[test]
    fn case_only_duplicates_are_ambiguous_and_unknown_is_missing() {
        let m = model(&["Arm", "arm"]);
        let err = m.resolve("ARM").unwrap_err();
        assert_eq!(
            err,
            ResolveError::Ambiguous("ARM".into(), vec!["Arm".into(), "arm".into()])
        );
        assert!(err.to_string().contains("ambiguous"), "{err}");
        assert_eq!(
            m.resolve("ghost").unwrap_err(),
            ResolveError::Missing("ghost".into())
        );
        // The same stem twice (two directories) is ambiguous too, never a silent pick.
        assert!(matches!(
            model(&["a", "a"]).resolve("a"),
            Err(ResolveError::Ambiguous(..))
        ));
    }

    #[test]
    fn check_name_records_dangling_declarations() {
        let mut m = model(&["a"]);
        m.check_name("relations.json relations[0].parts".into(), "a");
        m.check_name("relations.json relations[0].parts".into(), "ghost");
        assert_eq!(m.dangling.len(), 1);
        assert_eq!(m.dangling[0].name, "ghost");
    }
}
