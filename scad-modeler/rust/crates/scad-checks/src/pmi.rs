//! Minimal Part 21 semantic PMI reader and CAx-IF Table 12 checker.
use scad_core::{Checked, ExitMap, Outcome, Verdict};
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
    /// Datum identifiers carried by STEP PMI `DATUM` entities, in entity order.
    pub(crate) fn datum_names(&self) -> Vec<String> {
        self.entities
            .values()
            .filter(|entity| entity.kinds.iter().any(|kind| kind == "DATUM"))
            .filter_map(|entity| quoted_values(&entity.body).last().cloned())
            .filter(|name| !name.is_empty())
            .collect()
    }

    pub fn report(&self) -> Report {
        self.report_with_count().0
    }

    fn report_with_count(&self) -> (Report, usize) {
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
        let datum_rules_judged = out.tolerances.len();
        let judged = semantic_rules(self, &mut out);
        (out, judged + datum_rules_judged)
    }
}
pub fn check(path: &Path) -> Result<(Report, Outcome), String> {
    let p = read(path)?;
    let (r, judged) = p.report_with_count();
    let mut messages = r.findings.clone();
    messages.extend(r.warnings.clone());
    if !r.findings.is_empty() {
        return Ok((r.clone(), Outcome::new(Verdict::Fail, messages)));
    }
    if r.semantic_entities == 0 {
        return Ok((
            r,
            Outcome::new(
                Verdict::Inconclusive("no-semantic-pmi".into()),
                vec!["INCONCLUSIVE: no semantic PMI".into()],
            ),
        ));
    }
    if judged == 0 {
        return Ok((r, Outcome::new(Verdict::Done, messages)));
    }
    Ok((
        r,
        Outcome::new(
            Verdict::Pass(
                Checked::new(judged)
                    .unwrap_or_else(|| unreachable!("semantic rules judged an item")),
            ),
            messages,
        ),
    ))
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
        "SHAPE_ASPECT_RELATIONSHIP",
        "COMMON_DATUM",
        "DATUM_REFERENCE_ELEMENT",
        "DATUM_TARGET",
        "DATUM_TARGET_FEATURE",
        "PLACED_DATUM_TARGET_FEATURE",
        "DIMENSIONAL_SIZE_WITH_DATUM_FEATURE",
        "DIMENSIONAL_LOCATION_WITH_DATUM_FEATURE",
        "DIMENSIONAL_CHARACTERISTIC_REPRESENTATION",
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
fn args(s: &str) -> Vec<&str> {
    let Some(open) = s.find('(') else {
        return vec![];
    };
    let mut depth = 0i32;
    let mut quoted = false;
    let mut start = open + 1;
    let mut result = Vec::new();
    for (i, c) in s.char_indices().skip_while(|(i, _)| *i <= open) {
        match c {
            '\'' => quoted = !quoted,
            '(' if !quoted => depth += 1,
            ')' if !quoted => {
                if depth == 0 {
                    result.push(s[start..i].trim());
                    break;
                }
                depth -= 1;
            }
            ',' if !quoted && depth == 0 => {
                result.push(s[start..i].trim());
                start = i + 1;
            }
            _ => (),
        }
    }
    result
}
fn quoted_values(s: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut chars = s.char_indices().peekable();
    while let Some((i, c)) = chars.next() {
        if c == '\'' {
            let start = i + 1;
            let mut end = start;
            for (j, x) in chars.by_ref() {
                if x == '\'' {
                    end = j;
                    break;
                }
            }
            out.push(s[start..end].to_owned());
        }
    }
    out
}
fn component_args<'a>(s: &'a str, name: &str) -> Vec<&'a str> {
    s.find(name)
        .map(|p| args(&s[p + name.len()..]))
        .unwrap_or_default()
}
fn semantic_rules(p: &Part21, out: &mut Report) -> usize {
    let mut judged = 0;
    // R4: no datum can occur twice in one datum system.
    for system in p
        .entities
        .values()
        .filter(|e| e.kinds.iter().any(|k| k == "DATUM_SYSTEM"))
    {
        let datum_ids: Vec<_> = last_ref_list(&system.body)
            .into_iter()
            .filter_map(|id| p.entities.get(&id))
            .flat_map(|c| references(&c.body))
            .filter_map(|id| p.entities.get(&id))
            .filter(|d| d.kinds.iter().any(|k| k == "DATUM"))
            .map(|d| d.id)
            .collect();
        let mut seen = std::collections::BTreeSet::new();
        let mut repeated = false;
        for id in datum_ids {
            judged += 1;
            repeated |= !seen.insert(id);
        }
        if repeated {
            out.findings.push(format!(
                "R4 #{}: datum system repeats a datum (CAx-IF RP §6.9.7; SFA geotol.tcl 655-666)",
                system.id
            ));
        }
    }
    // R6: every datum must relate to a datum feature or target.
    for datum in p
        .entities
        .values()
        .filter(|e| e.kinds.iter().any(|k| k == "DATUM"))
    {
        judged += 1;
        let related = p
            .entities
            .values()
            .filter(|r| r.kinds.iter().any(|k| k == "SHAPE_ASPECT_RELATIONSHIP"))
            .any(|r| {
                let refs = references(&r.body);
                refs.contains(&datum.id)
                    && refs.iter().any(|id| {
                        p.entities.get(id).is_some_and(|e| {
                            e.kinds.iter().any(|k| {
                                matches!(
                                    k.as_str(),
                                    // AP242 subtypes count too (NIST ctc_02/05, ftc_06, stc_07 use them).
                                    "DATUM_FEATURE"
                                        | "DATUM_TARGET"
                                        | "DATUM_TARGET_FEATURE"
                                        | "PLACED_DATUM_TARGET_FEATURE"
                                        | "DIMENSIONAL_SIZE_WITH_DATUM_FEATURE"
                                        | "DIMENSIONAL_LOCATION_WITH_DATUM_FEATURE"
                                )
                            })
                        })
                    })
            });
        if !related {
            out.findings.push(format!("R6 #{}: DATUM has no related DATUM_FEATURE or DATUM_TARGET (CAx-IF RP §6.5.1, Fig. 36; SFA geotol.tcl 951)", datum.id));
        }
    }
    // R7: present and unique identification per referenced product definition shape.
    let mut datum_ids: BTreeMap<u64, Vec<(u64, String)>> = BTreeMap::new();
    for datum in p
        .entities
        .values()
        .filter(|e| e.kinds.iter().any(|k| k == "DATUM"))
    {
        judged += 1;
        let a = args(&datum.body);
        let product_shape = a
            .get(2)
            .and_then(|v| references(v).first().copied())
            .unwrap_or(0);
        let ident = a
            .get(4)
            .and_then(|v| quoted_values(v).first().cloned())
            .unwrap_or_default();
        if ident.is_empty() {
            out.findings.push(format!(
                "R7 #{}: DATUM identification is missing (SFA geotol.tcl 906-940, 958)",
                datum.id
            ));
        } else {
            if ident
                .chars()
                .any(|c| matches!(c.to_ascii_uppercase(), 'I' | 'O' | 'Q'))
            {
                out.warnings.push(format!("R7 #{}: datum identification '{}' uses I/O/Q (SFA geotol.tcl 906-940, 958; advisory)", datum.id, ident));
            }
            datum_ids
                .entry(product_shape)
                .or_default()
                .push((datum.id, ident));
        }
    }
    for (shape, datums) in datum_ids {
        let mut seen = std::collections::BTreeSet::new();
        for (id, name) in datums {
            judged += 1;
            if !seen.insert(name.clone()) {
                out.findings.push(format!("R7 #{id}: duplicate DATUM identification '{name}' for product definition shape #{shape} (SFA geotol.tcl 906-940, 958)"));
            }
        }
    }
    // R8: magnitude and toleranced shape aspect are the third and fourth GEOMETRIC_TOLERANCE arguments.
    for tol in p
        .entities
        .values()
        .filter(|e| e.kinds.iter().any(|k| PMI_KINDS.contains(&k.as_str())))
    {
        judged += 1;
        let component = if tol.body.contains("GEOMETRIC_TOLERANCE(") {
            "GEOMETRIC_TOLERANCE"
        } else {
            tol.kinds
                .iter()
                .find(|k| PMI_KINDS.contains(&k.as_str()))
                .map(String::as_str)
                .unwrap_or("")
        };
        let a = component_args(&tol.body, component);
        if a.len() < 4 || references(a[2]).is_empty() || references(a[3]).is_empty() {
            out.findings.push(format!("R8 #{}: geometric tolerance lacks a toleranced shape aspect or magnitude (CAx-IF RP §6.9; SFA geotol.tcl 279-285, 341)", tol.id));
        }
    }
    // R13: at least two DATUM_REFERENCE_ELEMENTs in a common datum.
    for e in p
        .entities
        .values()
        .filter(|e| e.kinds.iter().any(|k| k == "COMMON_DATUM"))
    {
        judged += 1;
        let count = references(&e.body)
            .into_iter()
            .filter(|id| {
                p.entities
                    .get(id)
                    .is_some_and(|x| x.kinds.iter().any(|k| k == "DATUM_REFERENCE_ELEMENT"))
            })
            .count();
        if count < 2 {
            out.findings.push(format!("R13 #{}: COMMON_DATUM has {count} DATUM_REFERENCE_ELEMENTs (CAx-IF RP §6.9.8; SFA geotol.tcl 255)", e.id));
        }
    }
    // R14: compare explicit lower, nominal and upper values carried by dimension representations.
    for dim in p.entities.values().filter(|e| {
        e.kinds
            .iter()
            .any(|k| matches!(k.as_str(), "DIMENSIONAL_SIZE" | "DIMENSIONAL_LOCATION"))
    }) {
        for rep in p.entities.values().filter(|e| {
            e.kinds
                .iter()
                .any(|k| k == "DIMENSIONAL_CHARACTERISTIC_REPRESENTATION")
                && references(&e.body).contains(&dim.id)
        }) {
            let Some(representation) = references(&rep.body)
                .get(1)
                .and_then(|id| p.entities.get(id))
            else {
                continue;
            };
            let mut limits = BTreeMap::new();
            for id in references(&representation.body) {
                if let Some(value) = p.entities.get(&id) {
                    let label = quoted_values(&value.body)
                        .last()
                        .cloned()
                        .unwrap_or_default()
                        .to_ascii_lowercase();
                    if let Some(number) = first_number(&value.body) {
                        limits.insert(label, number);
                    }
                }
            }
            if let (Some(nom), Some(upper), Some(lower)) = (
                limits.get("nominal value"),
                limits.get("upper limit"),
                limits.get("lower limit"),
            ) {
                judged += 1;
                if upper < nom
                    || upper < lower
                    || lower > nom
                    || upper.partial_cmp(lower) == Some(std::cmp::Ordering::Equal)
                {
                    out.findings.push(format!("R14 #{}: invalid dimension range lower={lower}, nominal={nom}, upper={upper} (SFA dimtol.tcl 331-334; CAx-IF RP §5.2.4)", dim.id));
                }
            }
        }
    }
    judged
}
fn strip_strings(input: &str) -> String {
    let mut o = String::with_capacity(input.len());
    let mut c = input.chars().peekable();
    let mut q = false;
    while let Some(x) = c.next() {
        if x == '\'' {
            if q && c.peek() == Some(&'\'') {
                o.push_str("  ");
                c.next();
            } else {
                q = !q;
                o.push(' ')
            }
        } else if q {
            o.extend(std::iter::repeat_n(' ', x.len_utf8()));
        } else {
            o.push(x)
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
    fn extracts_named_step_datum_features() {
        let parsed = parse("#1=DATUM('',#9,.F.,'A');\n#2=DATUM('',#9,.F.,'B');\n").unwrap();
        assert_eq!(parsed.datum_names(), ["A", "B"]);
        let no_label = parse("#1=DATUM('',#9,.F.,'');\n").unwrap();
        assert!(no_label.datum_names().is_empty());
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
        assert_eq!(r.findings.iter().filter(|m| !m.starts_with("R")).count(), 1);
        assert!(
            r.findings
                .iter()
                .any(|m| m.contains("#5") && !m.starts_with("R"))
        );
        assert_eq!(r.warnings.len(), 1);
    }
    #[test]
    fn form_tolerance_fails_when_datum_system_has_no_compartments() {
        let s = "#1=DATUM_SYSTEM('x',$,#2,.F.,());#2=FOO();#3=(GEOMETRIC_TOLERANCE('',$,#4,#5) GEOMETRIC_TOLERANCE_WITH_DATUM_REFERENCE((#1)) FLATNESS_TOLERANCE());#4=LENGTH_MEASURE_WITH_UNIT(LENGTH_MEASURE(0.1),#2);#5=FOO();";
        let report = parse(s).unwrap().report();
        assert_eq!(report.tolerances[0].datum_count, 0);
        assert_eq!(
            report
                .findings
                .iter()
                .filter(|m| !m.starts_with("R"))
                .count(),
            1
        );
        assert!(
            report
                .findings
                .iter()
                .any(|m| m.contains("#3") && !m.starts_with("R"))
        );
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
        assert_eq!(outcome.verdict, Verdict::Done);
        assert_eq!(EXIT_MAP.code_for(&outcome.verdict), 0);
    }
    #[test]
    fn two_semantic_entities_are_counted_in_the_real_check() {
        let path =
            std::env::temp_dir().join(format!("pmi-check-{}.stp", scad_core::unique_suffix()));
        fs::write(
            &path,
            "#1=FLATNESS_TOLERANCE('f',#2,#3,#4);#5=FLATNESS_TOLERANCE('g',#2,#3,#4);#2=SHAPE_ASPECT();#3=LENGTH_MEASURE_WITH_UNIT(1.,#7);#4=SHAPE_ASPECT();#7=SI_UNIT($,.MILLI.,.METRE.);",
        )
        .unwrap_or_else(|e| panic!("write PMI fixture: {e}"));
        let (report, outcome) = check(&path).unwrap_or_else(|e| panic!("check PMI fixture: {e}"));
        let _ = fs::remove_file(path);
        assert_eq!(report.semantic_entities, 2);
        assert_eq!(
            outcome.verdict,
            Verdict::Pass(
                Checked::new(4).unwrap_or_else(|| unreachable!("four tolerance rules were judged"))
            )
        );
    }

    #[test]
    fn report_with_count_adds_datum_and_tolerance_rule_counts() {
        let text = "#1=DATUM('',#9,.F.,'A');#2=FLATNESS_TOLERANCE('f',#3,#4,#5);#3=LENGTH_MEASURE_WITH_UNIT(1.,#7);#4=SHAPE_ASPECT();#5=SHAPE_ASPECT();#7=SI_UNIT($,.MILLI.,.METRE.);";
        let (report, judged) = parse(text).unwrap().report_with_count();
        assert_eq!(report.tolerances.len(), 1);
        assert_eq!(report.semantic_entities, 2);
        // One tolerance table rule, plus R6/R7 and R8.
        assert_eq!(judged, 4);
    }

    #[test]
    fn semantic_entity_with_no_judged_rules_has_zero_count() {
        let (report, judged) = parse("#1=DIMENSIONAL_SIZE('diameter',$,#2,#3);")
            .unwrap()
            .report_with_count();
        assert_eq!(report.semantic_entities, 1);
        assert!(report.findings.is_empty());
        assert_eq!(judged, 0);
    }
    #[test]
    fn nist_ctc01_counts_and_semantic_rules_match_published_oracle() {
        let input =
            include_str!("../../scad-check/tests/fixtures/pmi/nist_ctc_01_asme1_ap242-e1.stp");
        let p = parse(input).unwrap();
        let (r, judged) = p.report_with_count();
        assert_eq!(judged, 27);
        for (kind, expected) in [
            ("FLATNESS", 1),
            ("PERPENDICULARITY", 1),
            ("POSITION", 2),
            ("SURFACE_PROFILE", 2),
        ] {
            assert_eq!(
                r.tolerances.iter().filter(|t| t.kind == kind).count(),
                expected,
                "{kind}"
            );
        }
        for (kind, expected) in [
            ("DATUM_SYSTEM", 2),
            ("DATUM_FEATURE", 3),
            ("DATUM", 3),
            ("DIMENSIONAL_SIZE", 9),
            ("DIMENSIONAL_LOCATION", 2),
        ] {
            assert_eq!(
                p.entities
                    .values()
                    .filter(|e| e.kinds.iter().any(|k| k == kind))
                    .count(),
                expected,
                "{kind}"
            );
        }
        assert!(
            r.findings.is_empty(),
            "NIST ctc_01 findings: {:?}",
            r.findings
        );
        assert!(
            !r.warnings
                .iter()
                .any(|w| ["R4", "R6", "R7", "R8", "R13", "R14"]
                    .iter()
                    .any(|r| w.starts_with(r))),
            "NIST ctc_01 warnings: {:?}",
            r.warnings
        );
    }
    fn check_from_text(s: &str) -> (Report, Outcome) {
        let (r, judged) = parse(s).unwrap().report_with_count();
        let o = if !r.findings.is_empty() {
            Outcome::new(Verdict::Fail, r.findings.clone())
        } else if r.semantic_entities == 0 {
            Outcome::new(Verdict::Inconclusive("no-semantic-pmi".into()), vec![])
        } else if judged == 0 {
            Outcome::new(Verdict::Done, r.warnings.clone())
        } else {
            Outcome::new(
                Verdict::Pass(Checked::new(judged).unwrap()),
                r.warnings.clone(),
            )
        };
        (r, o)
    }
    fn assert_rule_pair(bad: &str, fixed: &str, rule: &str) {
        let (bad_report, bad_outcome) = check_from_text(bad);
        assert_eq!(
            bad_outcome.verdict,
            Verdict::Fail,
            "{rule}: {:?}",
            bad_report.findings
        );
        assert!(
            bad_report.findings.iter().any(|m| m.starts_with(rule)),
            "{rule}: {:?}",
            bad_report.findings
        );
        assert!(
            bad_report.findings.iter().all(|m| m.starts_with(rule)),
            "{rule} fixture also violates another rule: {:?}",
            bad_report.findings
        );
        let (fixed_report, fixed_outcome) = check_from_text(fixed);
        assert!(
            !fixed_report.findings.iter().any(|m| m.starts_with(rule)),
            "{rule}: {:?}",
            fixed_report.findings
        );
        assert_ne!(
            fixed_outcome.verdict,
            Verdict::Fail,
            "{rule}: {:?}",
            fixed_report.findings
        );
    }
    #[test]
    fn r4_rejects_repeated_datum_in_system() {
        let bad = "#1=DATUM_SYSTEM('',$,#9,.F.,(#2,#3));#2=DATUM_REFERENCE_COMPARTMENT('',$,#9,.F.,#4,$);#3=DATUM_REFERENCE_COMPARTMENT('',$,#9,.F.,#4,$);#4=DATUM('',$,#9,.F.,'A');#5=DATUM_FEATURE('',$,#9,.T.);#6=SHAPE_ASPECT_RELATIONSHIP('',$,#5,#4);";
        let fixed = "#1=DATUM_SYSTEM('',$,#9,.F.,(#2));#2=DATUM_REFERENCE_COMPARTMENT('',$,#9,.F.,#4,$);#4=DATUM('',$,#9,.F.,'A');#5=DATUM_FEATURE('',$,#9,.T.);#6=SHAPE_ASPECT_RELATIONSHIP('',$,#5,#4);";
        assert_rule_pair(bad, fixed, "R4");
        let repeated_label = parse("#1=DATUM_SYSTEM('',$,#9,.F.,(#2,#3));#2=DATUM_REFERENCE_COMPARTMENT('',$,#9,.F.,#4,$);#3=DATUM_REFERENCE_COMPARTMENT('',$,#9,.F.,#5,$);#4=DATUM('',$,#9,.F.,'A');#5=DATUM('',$,#9,.F.,'A');").unwrap().report();
        assert!(!repeated_label.findings.iter().any(|m| m.starts_with("R4")));
    }
    #[test]
    fn r6_requires_datum_feature_or_target_relationship() {
        let bad = "#1=DATUM('',$,#9,.F.,'A');";
        let fixed = "#1=DATUM('',$,#9,.F.,'A');#2=DATUM_FEATURE('',$,#9,.T.);#3=SHAPE_ASPECT_RELATIONSHIP('',$,#2,#1);";
        assert_rule_pair(bad, fixed, "R6");
    }
    #[test]
    fn r7_requires_unique_datum_identification() {
        let bad = "#1=DATUM('',$,#9,.F.,'A');#2=DATUM('',$,#9,.F.,'A');#3=DATUM_FEATURE('',$,#9,.T.);#4=SHAPE_ASPECT_RELATIONSHIP('',$,#3,#1);#5=SHAPE_ASPECT_RELATIONSHIP('',$,#3,#2);";
        let fixed = "#1=DATUM('',$,#9,.F.,'A');#2=DATUM('',$,#9,.F.,'B');#3=DATUM_FEATURE('',$,#9,.T.);#4=SHAPE_ASPECT_RELATIONSHIP('',$,#3,#1);#5=SHAPE_ASPECT_RELATIONSHIP('',$,#3,#2);";
        assert_rule_pair(bad, fixed, "R7");
        let (missing, missing_outcome) = check_from_text(
            "#1=DATUM('',$,#9,.F.,$);#2=DATUM_FEATURE('',$,#9,.T.);#3=SHAPE_ASPECT_RELATIONSHIP('',$,#2,#1);",
        );
        assert_eq!(missing_outcome.verdict, Verdict::Fail);
        assert!(missing.findings.iter().any(|m| m.starts_with("R7")));
        let (warn, outcome) = check_from_text(
            "#1=DATUM('',$,#9,.F.,'I');#2=DATUM_FEATURE('',$,#9,.T.);#3=SHAPE_ASPECT_RELATIONSHIP('',$,#2,#1);",
        );
        assert_ne!(outcome.verdict, Verdict::Fail);
        assert!(warn.warnings.iter().any(|m| m.starts_with("R7")));
    }
    #[test]
    fn r8_requires_toleranced_shape_and_magnitude() {
        let bad = "#1=FLATNESS_TOLERANCE('',$,$,#2);#2=SHAPE_ASPECT('',$,#9,.F.);";
        let fixed = "#1=FLATNESS_TOLERANCE('',$,#3,#2);#2=SHAPE_ASPECT('',$,#9,.F.);#3=LENGTH_MEASURE_WITH_UNIT(LENGTH_MEASURE(1.),#9);";
        assert_rule_pair(bad, fixed, "R8");
    }
    #[test]
    fn r13_requires_two_common_datum_reference_elements() {
        let bad = "#1=COMMON_DATUM('',$,#2);#2=DATUM_REFERENCE_ELEMENT('',$,#9,.F.,#3);#3=DATUM('',$,#9,.F.,'A');#4=DATUM_FEATURE('',$,#9,.T.);#5=SHAPE_ASPECT_RELATIONSHIP('',$,#4,#3);";
        let fixed = "#1=COMMON_DATUM('',$,(#2,#3));#2=DATUM_REFERENCE_ELEMENT('',$,#9,.F.,#4);#3=DATUM_REFERENCE_ELEMENT('',$,#9,.F.,#5);#4=DATUM('',$,#9,.F.,'A');#5=DATUM('',$,#9,.F.,'B');#6=DATUM_FEATURE('',$,#9,.T.);#7=SHAPE_ASPECT_RELATIONSHIP('',$,#6,#4);#8=SHAPE_ASPECT_RELATIONSHIP('',$,#6,#5);";
        assert_rule_pair(bad, fixed, "R13");
    }
    #[test]
    fn semantic_failure_takes_precedence_over_missing_pmi_data() {
        let path = std::env::temp_dir().join(format!(
            "scad-pmi-missing-and-fail-{}.stp",
            std::process::id()
        ));
        let text = "#1=COMMON_DATUM('',$());";
        let (_, judged) = parse(text).unwrap().report_with_count();
        assert_eq!(judged, 1);
        std::fs::write(&path, text).unwrap();
        let (report, outcome) = check(&path).unwrap();
        let _ = std::fs::remove_file(path);
        assert_eq!(report.semantic_entities, 0);
        assert!(report.findings.iter().any(|m| m.starts_with("R13")));
        assert_eq!(outcome.verdict, Verdict::Fail);
    }
    #[test]
    fn r14_rejects_invalid_explicit_dimension_range() {
        let bad = "#1=DIMENSIONAL_SIZE(#9,'diameter');#2=DIMENSIONAL_CHARACTERISTIC_REPRESENTATION(#1,#3);#3=SHAPE_DIMENSION_REPRESENTATION('',(#4,#5,#6),#9);#4=LENGTH_MEASURE_WITH_UNIT(LENGTH_MEASURE(5.),#9,'nominal value');#5=LENGTH_MEASURE_WITH_UNIT(LENGTH_MEASURE(4.),#9,'upper limit');#6=LENGTH_MEASURE_WITH_UNIT(LENGTH_MEASURE(3.),#9,'lower limit');";
        let fixed = "#1=DIMENSIONAL_SIZE(#9,'diameter');#2=DIMENSIONAL_CHARACTERISTIC_REPRESENTATION(#1,#3);#3=SHAPE_DIMENSION_REPRESENTATION('',(#4,#5,#6),#9);#4=LENGTH_MEASURE_WITH_UNIT(LENGTH_MEASURE(5.),#9,'nominal value');#5=LENGTH_MEASURE_WITH_UNIT(LENGTH_MEASURE(6.),#9,'upper limit');#6=LENGTH_MEASURE_WITH_UNIT(LENGTH_MEASURE(4.),#9,'lower limit');";
        assert_rule_pair(bad, fixed, "R14");
    }
    #[test]
    fn r14_accepts_upper_limit_equal_to_nominal() {
        let equal = "#1=DIMENSIONAL_SIZE(#9,'diameter');#2=DIMENSIONAL_CHARACTERISTIC_REPRESENTATION(#1,#3);#3=SHAPE_DIMENSION_REPRESENTATION('',(#4,#5,#6),#9);#4=LENGTH_MEASURE_WITH_UNIT(LENGTH_MEASURE(5.),#9,'nominal value');#5=LENGTH_MEASURE_WITH_UNIT(LENGTH_MEASURE(5.),#9,'upper limit');#6=LENGTH_MEASURE_WITH_UNIT(LENGTH_MEASURE(4.),#9,'lower limit');";
        let (report, outcome) = check_from_text(equal);
        assert_eq!(
            outcome.verdict,
            Verdict::Pass(scad_core::Checked::new(1).unwrap())
        );
        assert!(
            !report
                .findings
                .iter()
                .any(|finding| finding.starts_with("R14"))
        );
    }
    #[test]
    fn nist_oracle_counts_when_directory_is_configured() {
        let Ok(dir) = std::env::var("SCAD_NIST_PMI_DIR") else {
            println!("SKIP: SCAD_NIST_PMI_DIR is not set");
            return;
        };
        let root = std::path::Path::new(&dir);
        let oracle = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../scad-check/tests/fixtures/pmi/nist_grep_oracle_counts.csv");
        let csv = std::fs::read_to_string(oracle).unwrap();
        let mut rows = csv.lines();
        let headers: Vec<_> = rows.next().unwrap().split(',').collect();
        let mut differences = Vec::new();
        for row in rows {
            let fields: Vec<_> = row.split(',').collect();
            let name = fields[0];
            let parsed = read(&root.join(name)).unwrap_or_else(|e| panic!("{name}: {e}"));
            let report = parsed.report();
            // NIST models are published as conforming: no semantic rule may fire on them.
            differences.extend(
                report
                    .findings
                    .iter()
                    .filter(|f| f.starts_with('R'))
                    .map(|f| format!("{name}: {f}")),
            );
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
}
