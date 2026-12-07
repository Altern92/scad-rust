//! Minimal Part 21 semantic PMI reader and CAx-IF Table 12 checker.
use scad_core::{ExitMap, Outcome, Verdict};
use std::{collections::BTreeMap, fs, path::Path};

pub const EXIT_MAP: ExitMap = ExitMap {
    pass: 0,
    fail: 3,
    degraded: None,
    usage: 4,
    extra: &[("no-semantic-pmi", 5)],
};

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Entity {
    pub id: u64,
    pub kinds: Vec<String>,
    pub body: String,
}
#[derive(Clone, Debug, Default)]
pub struct Part21 {
    pub entities: BTreeMap<u64, Entity>,
}
#[derive(Clone, Debug, PartialEq)]
pub struct Tolerance {
    pub id: u64,
    pub kind: String,
    pub value: Option<f64>,
    pub unit: Option<String>,
    pub modifiers: Vec<String>,
    pub datum_systems: Vec<u64>,
    pub datum_count: usize,
    pub datums: Vec<String>,
}
#[derive(Clone, Debug, Default)]
pub struct Report {
    pub tolerances: Vec<Tolerance>,
    pub datum_features: usize,
    pub dimensional_sizes: usize,
    pub dimensional_locations: usize,
    pub semantic_entities: usize,
    pub findings: Vec<String>,
    pub warnings: Vec<String>,
}

const PMI_KINDS: &[&str] = &[
    "FLATNESS_TOLERANCE",
    "CYLINDRICITY_TOLERANCE",
    "STRAIGHTNESS_TOLERANCE",
    "ROUNDNESS_TOLERANCE",
    "PARALLELISM_TOLERANCE",
    "PERPENDICULARITY_TOLERANCE",
    "ANGULARITY_TOLERANCE",
    "CIRCULAR_RUNOUT_TOLERANCE",
    "TOTAL_RUNOUT_TOLERANCE",
    "COAXIALITY_TOLERANCE",
    "CONCENTRICITY_TOLERANCE",
    "SYMMETRY_TOLERANCE",
    "POSITION_TOLERANCE",
    "LINE_PROFILE_TOLERANCE",
    "SURFACE_PROFILE_TOLERANCE",
];

pub fn parse(input: &str) -> Result<Part21, String> {
    let text = strip_strings(input);
    let mut entities = BTreeMap::new();
    let bytes = text.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] != b'#' {
            i += 1;
            continue;
        }
        let s = i + 1;
        let mut e = s;
        while e < bytes.len() && bytes[e].is_ascii_digit() {
            e += 1;
        }
        if s == e {
            i += 1;
            continue;
        }
        let id = text[s..e]
            .parse::<u64>()
            .map_err(|_| "invalid instance id")?;
        let Some(eqrel) = text[e..].find('=') else {
            i = e;
            continue;
        };
        let b = e + eqrel + 1;
        let mut depth = 0i32;
        let mut end = None;
        for (off, ch) in text[b..].char_indices() {
            match ch {
                '(' => depth += 1,
                ')' => depth -= 1,
                ';' if depth == 0 => {
                    end = Some(b + off);
                    break;
                }
                _ => (),
            }
        }
        let z = end.ok_or_else(|| format!("#{id} unterminated instance"))?;
        let body = input[b..z].trim().to_owned();
        let kinds = entity_kinds(&text[b..z]);
        if entities.insert(id, Entity { id, kinds, body }).is_some() {
            return Err(format!("duplicate #{id}"));
        }
        i = z + 1;
    }
    let p = Part21 { entities };
    for ent in p
        .entities
        .values()
        .filter(|e| e.kinds.iter().any(|k| PMI_KINDS.contains(&k.as_str())))
    {
        for r in references(&ent.body) {
            if !p.entities.contains_key(&r) {
                return Err(format!("#{} references missing #{r}", ent.id));
            }
        }
    }
    Ok(p)
}
pub fn read(path: &Path) -> Result<Part21, String> {
    parse(&fs::read_to_string(path).map_err(|e| e.to_string())?)
}

impl Part21 {
    pub fn report(&self) -> Report {
        let mut out = Report::default();
        let systems: BTreeMap<u64, Vec<u64>> = self
            .entities
            .values()
            .filter(|e| e.kinds.iter().any(|k| k == "DATUM_SYSTEM"))
            .map(|e| (e.id, last_ref_list(&e.body)))
            .collect();
        for ent in self.entities.values() {
            if ent.kinds.iter().any(|k| {
                matches!(
                    k.as_str(),
                    "DATUM_SYSTEM"
                        | "DATUM_FEATURE"
                        | "DATUM"
                        | "DIMENSIONAL_SIZE"
                        | "DIMENSIONAL_LOCATION"
                ) || PMI_KINDS.contains(&k.as_str())
            }) {
                out.semantic_entities += 1;
            }
            out.datum_features += usize::from(ent.kinds.iter().any(|k| k == "DATUM_FEATURE"));
            out.dimensional_sizes += usize::from(ent.kinds.iter().any(|k| k == "DIMENSIONAL_SIZE"));
            out.dimensional_locations +=
                usize::from(ent.kinds.iter().any(|k| k == "DIMENSIONAL_LOCATION"));
            if let Some(kind) = ent.kinds.iter().find(|k| PMI_KINDS.contains(&k.as_str())) {
                let sys = if ent
                    .kinds
                    .iter()
                    .any(|k| k == "GEOMETRIC_TOLERANCE_WITH_DATUM_REFERENCE")
                {
                    call_references(&ent.body, "GEOMETRIC_TOLERANCE_WITH_DATUM_REFERENCE")
                } else {
                    last_ref_list(&ent.body)
                };
                let sys: Vec<u64> = sys
                    .into_iter()
                    .filter(|id| systems.contains_key(id))
                    .collect();
                let count = sys
                    .iter()
                    .map(|id| systems.get(id).map_or(0, Vec::len))
                    .sum();
                let datums = sys
                    .iter()
                    .flat_map(|id| systems.get(id).into_iter().flatten())
                    .filter_map(|r| self.entities.get(r))
                    .flat_map(|c| references(&c.body))
                    .filter_map(|r| self.entities.get(&r))
                    .filter(|d| d.kinds.iter().any(|k| k == "DATUM"))
                    .map(|d| quoted_tail(&d.body))
                    .collect();
                let magnitude = references(&ent.body)
                    .into_iter()
                    .find_map(|r| self.entities.get(&r));
                let val = magnitude.and_then(|e| first_number(&e.body));
                let unit = magnitude
                    .and_then(|e| {
                        references(&e.body)
                            .last()
                            .and_then(|r| self.entities.get(r))
                    })
                    .map(|e| unit_description(&e.body));
                let modifiers = call_text(&ent.body, "GEOMETRIC_TOLERANCE_WITH_MODIFIERS")
                    .map(enums)
                    .unwrap_or_default();
                out.tolerances.push(Tolerance {
                    id: ent.id,
                    kind: kind.trim_end_matches("_TOLERANCE").to_owned(),
                    value: val,
                    unit,
                    modifiers,
                    datum_systems: sys,
                    datum_count: count,
                    datums,
                });
            }
        }
        for t in &out.tolerances {
            let allowed = allowed(&t.kind);
            let form_with_datum_system = matches!(
                t.kind.as_str(),
                "FLATNESS" | "CYLINDRICITY" | "STRAIGHTNESS" | "ROUNDNESS"
            ) && !t.datum_systems.is_empty();
            if form_with_datum_system || !allowed.contains(&t.datum_count) {
                out.findings.push(format!(
                    "#{} {} has {} datum references; allowed {:?}",
                    t.id, t.kind, t.datum_count, allowed
                ));
            }
            if t.kind == "POSITION" && t.datum_count == 0 {
                out.warnings
                    .push(format!("#{} POSITION has no datum system", t.id));
            }
        }
        out
    }
}
pub fn check(path: &Path) -> Result<(Report, Outcome), String> {
    let p = read(path)?;
    let r = p.report();
    let mut messages = r.findings.clone();
    messages.extend(r.warnings.clone());
    if r.semantic_entities == 0 {
        return Ok((
            r,
            Outcome::new(
                Verdict::Inconclusive("no-semantic-pmi".into()),
                vec!["INCONCLUSIVE: no semantic PMI".into()],
            ),
        ));
    }
    let v = if !r.findings.is_empty() {
        Verdict::Fail
    } else {
        Verdict::Pass
    };
    Ok((r.clone(), Outcome::new(v, messages)))
}
fn allowed(k: &str) -> Vec<usize> {
    match k {
        "FLATNESS" | "CYLINDRICITY" | "STRAIGHTNESS" | "ROUNDNESS" => vec![0],
        "POSITION" | "LINE_PROFILE" | "SURFACE_PROFILE" => vec![0, 1, 2, 3],
        _ => vec![1, 2, 3],
    }
}
fn entity_kinds(body: &str) -> Vec<String> {
    let names = PMI_KINDS.iter().copied().chain([
        "GEOMETRIC_TOLERANCE",
        "GEOMETRIC_TOLERANCE_WITH_DATUM_REFERENCE",
        "GEOMETRIC_TOLERANCE_WITH_MODIFIERS",
        "DATUM_SYSTEM",
        "DATUM_REFERENCE_COMPARTMENT",
        "DATUM_FEATURE",
        "DATUM",
        "DIMENSIONAL_SIZE",
        "DIMENSIONAL_LOCATION",
    ]);
    let up = body.to_ascii_uppercase();
    names
        .filter(|n| {
            up.split(|c: char| !c.is_ascii_uppercase() && !c.is_ascii_digit() && c != '_')
                .any(|s| s == *n)
        })
        .map(str::to_owned)
        .collect()
}
fn references(s: &str) -> Vec<u64> {
    let b = s.as_bytes();
    let (mut i, mut v, mut quoted) = (0, Vec::new(), false);
    while i < b.len() {
        if b[i] == b'\'' {
            quoted = !quoted;
            i += 1;
        } else if !quoted && b[i] == b'#' {
            let a = i + 1;
            i = a;
            while i < b.len() && b[i].is_ascii_digit() {
                i += 1
            }
            if i > a
                && let Ok(x) = s[a..i].parse()
            {
                v.push(x)
            }
        } else {
            i += 1
        }
    }
    v
}
fn last_ref_list(s: &str) -> Vec<u64> {
    let Some(a) = s.rfind('(') else { return vec![] };
    let Some(b) = s[a..].find(')') else {
        return vec![];
    };
    references(&s[a..a + b])
}
fn call_references(s: &str, name: &str) -> Vec<u64> {
    let Some(p) = s.find(name) else { return vec![] };
    let Some(openrel) = s[p + name.len()..].find('(') else {
        return vec![];
    };
    let open = p + name.len() + openrel;
    let mut depth = 0;
    for (off, c) in s[open..].char_indices() {
        if c == '(' {
            depth += 1
        } else if c == ')' {
            depth -= 1;
            if depth == 0 {
                return references(&s[open..open + off + 1]);
            }
        }
    }
    vec![]
}
fn call_text<'a>(s: &'a str, name: &str) -> Option<&'a str> {
    let p = s.find(name)?;
    let a = p + name.len() + s[p + name.len()..].find('(')?;
    let mut d = 0;
    for (off, c) in s[a..].char_indices() {
        if c == '(' {
            d += 1
        } else if c == ')' {
            d -= 1;
            if d == 0 {
                return Some(&s[a + 1..a + off]);
            }
        }
    }
    None
}
fn enums(s: &str) -> Vec<String> {
    s.split(|c: char| !c.is_ascii_uppercase() && c != '_')
        .filter(|v| v.len() > 1 && v.chars().all(|c| c.is_ascii_uppercase() || c == '_'))
        .map(str::to_owned)
        .collect()
}
fn leading_kind(s: &str) -> String {
    s.split(|c: char| !c.is_ascii_uppercase() && c != '_')
        .find(|v| !v.is_empty())
        .unwrap_or("UNKNOWN")
        .to_owned()
}
fn unit_description(s: &str) -> String {
    if let Some(start) = s.find("SI_UNIT(")
        && let Some(end) = s[start..].find(')')
    {
        return s[start..start + end + 1].to_owned();
    }
    leading_kind(s)
}
fn first_number(s: &str) -> Option<f64> {
    let start = [
        "LENGTH_MEASURE(",
        "POSITIVE_LENGTH_MEASURE(",
        "PLANE_ANGLE_MEASURE(",
        "AREA_MEASURE(",
    ]
    .iter()
    .filter_map(|needle| s.find(needle).map(|p| p + needle.len()))
    .min()?;
    let tail = &s[start..];
    let end = tail
        .find(|c: char| !c.is_ascii_digit() && !matches!(c, '.' | '-' | '+' | 'e' | 'E'))
        .unwrap_or(tail.len());
    tail[..end].parse().ok()
}
fn quoted_tail(s: &str) -> String {
    s.rsplit(',')
        .next()
        .unwrap_or("")
        .trim()
        .trim_end_matches(')')
        .trim()
        .trim_matches('\'')
        .to_owned()
}
fn strip_strings(input: &str) -> String {
    let mut o = String::with_capacity(input.len());
    let mut c = input.chars().peekable();
    let mut q = false;
    while let Some(x) = c.next() {
        if x == '\'' {
            if q && c.peek() == Some(&'\'') {
                o.push(' ');
                c.next();
            } else {
                q = !q;
                o.push(' ')
            }
        } else {
            o.push(if q { ' ' } else { x })
        }
    }
    o
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn parses_simple_complex_and_strings() {
        let p =
            parse("#1=FOO('text #77'); #2=(GEOMETRIC_TOLERANCE() POSITION_TOLERANCE());").unwrap();
        assert!(
            p.entities[&2]
                .kinds
                .contains(&"POSITION_TOLERANCE".to_owned())
        );
    }
    #[test]
    fn rejects_dangling_tolerance_reference() {
        assert!(
            parse("#1=POSITION_TOLERANCE(#88);")
                .unwrap_err()
                .contains("missing #88")
        );
    }
    #[test]
    fn table12_fails_form_with_datum_and_position_without_datum_warns() {
        let s = "#1=DATUM_SYSTEM('x',$,#2,.F.,(#3));#2=FOO();#3=DATUM_REFERENCE_COMPARTMENT(#4);#4=DATUM('',$,#2,.F.,'A');#5=(GEOMETRIC_TOLERANCE('',$,#6,#7) GEOMETRIC_TOLERANCE_WITH_DATUM_REFERENCE((#1)) FLATNESS_TOLERANCE());#6=LENGTH_MEASURE_WITH_UNIT(LENGTH_MEASURE(0.1),#2);#7=FOO();#8=POSITION_TOLERANCE('',$,#6,#7);";
        let r = parse(s).unwrap().report();
        assert_eq!(r.findings.len(), 1);
        assert!(r.findings[0].contains("#5"));
        assert_eq!(r.warnings.len(), 1);
    }
    #[test]
    fn form_tolerance_fails_when_datum_system_has_no_compartments() {
        let s = "#1=DATUM_SYSTEM('x',$,#2,.F.,());#2=FOO();#3=(GEOMETRIC_TOLERANCE('',$,#4,#5) GEOMETRIC_TOLERANCE_WITH_DATUM_REFERENCE((#1)) FLATNESS_TOLERANCE());#4=LENGTH_MEASURE_WITH_UNIT(LENGTH_MEASURE(0.1),#2);#5=FOO();";
        let report = parse(s).unwrap().report();
        assert_eq!(report.tolerances[0].datum_count, 0);
        assert_eq!(report.findings.len(), 1);
        assert!(report.findings[0].contains("#3"));
    }
    #[test]
    fn missing_semantic_pmi_is_inconclusive() {
        let (r, o) = check_from_text("DATA;ENDSEC;");
        assert!(r.tolerances.is_empty());
        assert_eq!(EXIT_MAP.code_for(&o.verdict), 5);
    }
    #[test]
    fn dimensions_alone_are_semantic_pmi() {
        let (report, outcome) = check_from_text("#1=DIMENSIONAL_SIZE('diameter',$,#2,#3);");
        assert_eq!(report.semantic_entities, 1);
        assert_eq!(EXIT_MAP.code_for(&outcome.verdict), 0);
    }
    #[test]
    fn nist_oracle_counts_when_directory_is_configured() {
        let Ok(dir) = std::env::var("SCAD_NIST_PMI_DIR") else {
            println!("SKIP: SCAD_NIST_PMI_DIR is not set");
            return;
        };
        let root = std::path::Path::new(&dir);
        let oracle = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .ancestors()
            .nth(5)
            .unwrap()
            .join("codex-jobs/inputs/v15/nist/grep_oracle_counts.csv");
        let csv = std::fs::read_to_string(oracle).unwrap();
        let mut rows = csv.lines();
        let headers: Vec<_> = rows.next().unwrap().split(',').collect();
        let mut differences = Vec::new();
        for row in rows {
            let fields: Vec<_> = row.split(',').collect();
            let name = fields[0];
            let parsed = read(&root.join(name)).unwrap_or_else(|e| panic!("{name}: {e}"));
            let report = parsed.report();
            for (index, (col, expected)) in headers
                .iter()
                .skip(1)
                .zip(fields.iter().skip(1))
                .enumerate()
            {
                let want = expected.parse::<usize>().unwrap();
                let got = if index < 15 {
                    report
                        .tolerances
                        .iter()
                        .filter(|t| format!("{}_TOLERANCE", t.kind) == format!("{col}_TOLERANCE"))
                        .count()
                } else {
                    let kind = if *col == "DATUM" { "DATUM" } else { col };
                    parsed
                        .entities
                        .values()
                        .filter(|e| e.kinds.iter().any(|k| k == kind))
                        .count()
                };
                if got != want {
                    differences.push(format!("{name} {col}: parser {got}, oracle {want}"));
                }
            }
        }
        assert!(
            differences.is_empty(),
            "checked NIST oracle differences:\n{}",
            differences.join("\n")
        );
    }
    fn check_from_text(s: &str) -> (Report, Outcome) {
        let r = parse(s).unwrap().report();
        let o = if r.semantic_entities == 0 {
            Outcome::new(Verdict::Inconclusive("no-semantic-pmi".into()), vec![])
        } else {
            Outcome::new(Verdict::Pass, vec![])
        };
        (r, o)
    }
}
