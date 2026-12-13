//! Pre-render input complexity limits for `validate`.
use std::{fs, path::Path};

/// Parse the evaluated CSG tree emitted by OpenSCAD. The tokenizer deliberately treats quoted
/// strings and comments as opaque so parentheses and apostrophes inside them cannot affect depth.
pub fn csg_stats(src: &str) -> Result<(usize, usize), String> {
    let mut tokens = Vec::new();
    let mut chars = src.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '/' && chars.peek() == Some(&'/') {
            chars.next();
            for x in chars.by_ref() {
                if x == '\n' {
                    break;
                }
            }
        } else if c == '/' && chars.peek() == Some(&'*') {
            chars.next();
            let mut prev = ' ';
            for x in chars.by_ref() {
                if prev == '*' && x == '/' {
                    break;
                }
                prev = x;
            }
        } else if c == '"' {
            while let Some(x) = chars.next() {
                if x == '\\' {
                    chars.next();
                } else if x == '"' {
                    break;
                }
            }
        } else if c.is_ascii_alphabetic() || c == '_' {
            let mut word = c.to_string();
            while chars
                .peek()
                .is_some_and(|x| x.is_ascii_alphanumeric() || *x == '_')
            {
                word.push(chars.next().unwrap_or_default());
            }
            tokens.push(word);
        } else if c == '{' || c == '}' || c == '(' || c == ')' {
            tokens.push(c.to_string());
        }
    }
    let mut depth = 0usize;
    let mut max_depth = 0usize;
    let mut bools = 0usize;
    let mut parens = 0usize;
    let mut previous = String::new();
    for token in tokens {
        if token == "{" {
            // OpenSCAD emits ordinary CSG nodes (group, color, transform, ...) as
            // function calls too. Only require the generic call shape here; the
            // operation count is independent of whether the node has children.
            if previous != ")" || parens != 0 {
                return Err("unexpected CSG block".into());
            }
            depth += 1;
            max_depth = max_depth.max(depth);
        } else if token == "}" {
            if depth == 0 {
                return Err("unbalanced CSG block".into());
            }
            depth -= 1;
        } else if token == "(" {
            parens += 1;
        } else if token == ")" {
            if parens == 0 {
                return Err("unbalanced CSG arguments".into());
            }
            parens -= 1;
        } else if ["union", "difference", "intersection", "hull", "minkowski"]
            .contains(&token.as_str())
        {
            bools += 1;
        }
        previous = token;
    }
    if depth != 0 || parens != 0 {
        return Err("unbalanced CSG tree".into());
    }
    Ok((max_depth, bools))
}

#[derive(Clone, Copy, Debug)]
pub struct Budget {
    pub stl_triangles: usize,
    pub csg_nesting_depth: usize,
    pub boolean_operations: usize,
    pub parts: usize,
    pub motion_samples: usize,
    pub json_nesting_depth: usize,
    /// Wall-clock seconds for the assembly-sequence search; past it the check is INCONCLUSIVE.
    pub assembly_sequence_seconds: usize,
}

impl Default for Budget {
    fn default() -> Self {
        Self {
            stl_triangles: 10_000_000,
            csg_nesting_depth: 512,
            boolean_operations: 100_000,
            parts: 10_000,
            motion_samples: 1_000_000,
            json_nesting_depth: 512,
            assembly_sequence_seconds: 60,
        }
    }
}

impl Budget {
    pub fn from_value(value: &serde_json::Value) -> Result<Self, String> {
        let object = value.as_object().ok_or("expected an object")?;
        let mut budget = Self::default();
        for (key, value) in object {
            let slot = match key.as_str() {
                "stl_triangles" => &mut budget.stl_triangles,
                "csg_nesting_depth" => &mut budget.csg_nesting_depth,
                "boolean_operations" => &mut budget.boolean_operations,
                "parts" => &mut budget.parts,
                "motion_samples" => &mut budget.motion_samples,
                "json_nesting_depth" => &mut budget.json_nesting_depth,
                "assembly_sequence_seconds" => &mut budget.assembly_sequence_seconds,
                _ => return Err(format!("unknown key '{key}'")),
            };
            let number = value
                .as_u64()
                .and_then(|n| usize::try_from(n).ok())
                .filter(|n| *n > 0)
                .ok_or_else(|| format!("'{key}' must be a positive integer"))?;
            *slot = number;
        }
        Ok(budget)
    }
}

pub fn max_depth(value: &serde_json::Value, depth: usize) -> usize {
    match value {
        serde_json::Value::Array(a) => a
            .iter()
            .map(|v| max_depth(v, depth + 1))
            .max()
            .unwrap_or(depth),
        serde_json::Value::Object(o) => o
            .values()
            .map(|v| max_depth(v, depth + 1))
            .max()
            .unwrap_or(depth),
        _ => depth,
    }
}

pub fn stl_triangles(path: &Path) -> usize {
    let Ok(bytes) = fs::read(path) else { return 0 };
    if bytes.len() >= 84 {
        let n = u32::from_le_bytes([bytes[80], bytes[81], bytes[82], bytes[83]]) as usize;
        if bytes.len() == 84usize.saturating_add(n.saturating_mul(50)) {
            return n;
        }
    }
    String::from_utf8_lossy(&bytes)
        .matches("facet normal")
        .count()
}

#[allow(clippy::cast_possible_truncation)]
pub fn motion_samples(value: &serde_json::Value) -> usize {
    fn walk(v: &serde_json::Value) -> usize {
        let own = v
            .get("range_deg")
            .and_then(serde_json::Value::as_array)
            .and_then(|r| {
                let lo = scad_core::num::finite(r.first()?, "range_deg").ok()?;
                let hi = scad_core::num::finite(r.get(1)?, "range_deg").ok()?;
                let step = v
                    .get("step_deg")
                    .and_then(|v| scad_core::num::finite(v, "step_deg").ok())
                    .unwrap_or(2.0);
                (step > 0.0 && hi >= lo)
                    .then(|| ((hi - lo) / step).ceil() as usize + 1)
                    .or(Some(0))
            })
            .unwrap_or(0);
        match v {
            serde_json::Value::Array(a) => a.iter().map(walk).sum::<usize>().saturating_add(own),
            serde_json::Value::Object(o) => o.values().map(walk).sum::<usize>().saturating_add(own),
            _ => own,
        }
    }
    walk(value)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn json_depth_counts_nested_values() {
        let v: serde_json::Value = serde_json::from_str("{\"a\":[{}]}").unwrap();
        assert_eq!(max_depth(&v, 0), 2);
    }

    #[test]
    fn budget_json_rejects_bad_shapes_keys_and_values() {
        for value in [
            serde_json::json!([]),
            serde_json::json!({"bogus": 1}),
            serde_json::json!({"parts": 0}),
            serde_json::json!({"parts": -1}),
            serde_json::json!({"parts": 1.5}),
            serde_json::json!({"parts": "2"}),
        ] {
            assert!(Budget::from_value(&value).is_err(), "accepted {value}");
        }
        assert!(matches!(
            Budget::from_value(&serde_json::json!({"parts": 7})),
            Ok(Budget { parts: 7, .. })
        ));
        assert_eq!(Budget::default().assembly_sequence_seconds, 60);
        assert!(matches!(
            Budget::from_value(&serde_json::json!({"assembly_sequence_seconds": 240})),
            Ok(Budget {
                assembly_sequence_seconds: 240,
                ..
            })
        ));
        assert!(Budget::from_value(&serde_json::json!({"assembly_sequence_seconds": 0})).is_err());
    }

    #[test]
    fn motion_samples_uses_range_and_step_counts() {
        let value = serde_json::json!({"motion":[{"range_deg":[0,10],"step_deg":2}]});
        assert_eq!(motion_samples(&value), 6);
    }

    #[test]
    fn csg_counts_evaluated_boolean_tree_and_ignores_quoted_apostrophes() {
        let text = "// user's note: difference()\nunion() { cube(size=[1, 2, 3]); difference() { sphere(r=1); cube(1); } echo(\"it's only text { }\"); }";
        assert_eq!(csg_stats(text), Ok((2, 2)));
    }

    #[test]
    fn csg_accepts_non_boolean_nodes_and_nested_transform_arguments() {
        let text =
            "group() { multmatrix([[1, 0, 0], [0, 1, 0], [0, 0, 1]]) { union() { cube(1); } } }";
        assert_eq!(csg_stats(text), Ok((3, 1)));
    }

    #[test]
    fn csg_rejects_unbalanced_tree() {
        assert!(csg_stats("union() { cube(1); ").is_err());
    }
}
