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
        }
    }
}

impl Budget {
    pub fn from_value(value: &serde_json::Value) -> Self {
        let defaults = Self::default();
        let get = |key: &str, fallback: usize| {
            value
                .get(key)
                .and_then(serde_json::Value::as_u64)
                .and_then(|n| usize::try_from(n).ok())
                .unwrap_or(fallback)
        };
        Self {
            stl_triangles: get("stl_triangles", defaults.stl_triangles),
            csg_nesting_depth: get("csg_nesting_depth", defaults.csg_nesting_depth),
            boolean_operations: get("boolean_operations", defaults.boolean_operations),
            parts: get("parts", defaults.parts),
            motion_samples: get("motion_samples", defaults.motion_samples),
            json_nesting_depth: get("json_nesting_depth", defaults.json_nesting_depth),
        }
    }
}

fn tokens(src: &str) -> Vec<String> {
    let mut out = Vec::new();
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
        } else if c.is_ascii_alphanumeric() || c == '_' {
            let mut s = c.to_string();
            while chars
                .peek()
                .is_some_and(|x| x.is_ascii_alphanumeric() || *x == '_')
            {
                s.push(chars.next().unwrap_or_default());
            }
            out.push(s);
        } else if !c.is_whitespace() {
            out.push(c.to_string());
        }
    }
    out
}

fn max_depth(value: &serde_json::Value, depth: usize) -> usize {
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

fn stl_triangles(path: &Path) -> usize {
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

/// Return the first exceeded limit as `(name, limit, measured)`.
pub fn exceeded(
    project: &Path,
    scad: &[std::path::PathBuf],
    stls: &[std::path::PathBuf],
) -> Result<Option<(String, usize, usize)>, String> {
    let budget_path = project.join("budget.json");
    let budget: Budget = if budget_path.exists() {
        let value: serde_json::Value =
            serde_json::from_slice(&fs::read(&budget_path).map_err(|e| e.to_string())?)
                .map_err(|e| format!("invalid budget.json: {e}"))?;
        let defaults = Budget::default();
        let get = |key: &str, fallback: usize| {
            value
                .get(key)
                .and_then(serde_json::Value::as_u64)
                .and_then(|n| usize::try_from(n).ok())
                .unwrap_or(fallback)
        };
        Budget {
            stl_triangles: get("stl_triangles", defaults.stl_triangles),
            csg_nesting_depth: get("csg_nesting_depth", defaults.csg_nesting_depth),
            boolean_operations: get("boolean_operations", defaults.boolean_operations),
            parts: get("parts", defaults.parts),
            motion_samples: get("motion_samples", defaults.motion_samples),
            json_nesting_depth: get("json_nesting_depth", defaults.json_nesting_depth),
        }
    } else {
        Budget::default()
    };
    let check = |name: &str, limit: usize, count: usize| {
        (count > limit).then(|| (name.to_owned(), limit, count))
    };
    let triangles = stls.iter().map(|p| stl_triangles(p)).sum();
    if let Some(v) = check("stl_triangles", budget.stl_triangles, triangles) {
        return Ok(Some(v));
    }
    let mut nesting = 0usize;
    let mut max_nesting = 0usize;
    let mut bools = 0usize;
    for path in scad {
        if let Ok(source) = fs::read_to_string(path) {
            let t = tokens(&source);
            for (i, token) in t.iter().enumerate() {
                if ["union", "difference", "intersection", "hull", "minkowski"]
                    .contains(&token.as_str())
                {
                    bools += 1;
                }
                if token == "{" {
                    nesting += 1;
                    max_nesting = max_nesting.max(nesting);
                }
                if token == "}" {
                    nesting = nesting.saturating_sub(1);
                }
                if token == "("
                    && i > 0
                    && ["union", "difference", "intersection"].contains(&t[i - 1].as_str())
                {
                    bools += 1;
                }
            }
        }
    }
    if let Some(v) = check("csg_nesting_depth", budget.csg_nesting_depth, max_nesting) {
        return Ok(Some(v));
    }
    if let Some(v) = check("boolean_operations", budget.boolean_operations, bools) {
        return Ok(Some(v));
    }
    let parts = fs::read_dir(project.join("parts"))
        .ok()
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| {
            e.path()
                .extension()
                .is_some_and(|x| x == "scad" || x == "py")
        })
        .count();
    if let Some(v) = check("parts", budget.parts, parts) {
        return Ok(Some(v));
    }
    let mut samples = 0usize;
    for path in project
        .join("behavior.json")
        .exists()
        .then_some(project.join("behavior.json"))
        .into_iter()
        .chain(
            project
                .join("joints.json")
                .exists()
                .then_some(project.join("joints.json")),
        )
    {
        if let Ok(bytes) = fs::read(path)
            && let Ok(value) = serde_json::from_slice::<serde_json::Value>(&bytes)
        {
            samples = samples.max(value.to_string().split("samples").count().saturating_sub(1));
        }
    }
    if let Some(v) = check("motion_samples", budget.motion_samples, samples) {
        return Ok(Some(v));
    }
    let mut json_depth = 0;
    for entry in fs::read_dir(project).into_iter().flatten().flatten() {
        if entry.path().extension().is_some_and(|x| x == "json")
            && let Ok(bytes) = fs::read(entry.path())
            && let Ok(value) = serde_json::from_slice::<serde_json::Value>(&bytes)
        {
            json_depth = json_depth.max(max_depth(&value, 0));
        }
    }
    Ok(check(
        "json_nesting_depth",
        budget.json_nesting_depth,
        json_depth,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn scad_tokenizer_ignores_comments_and_strings() {
        let t = tokens("// difference()\ncube(1); echo(\"union()\"); difference(){ cube(1); }");
        assert_eq!(t.iter().filter(|x| x.as_str() == "difference").count(), 1);
    }
    #[test]
    fn json_depth_counts_nested_values() {
        let v: serde_json::Value = serde_json::from_str("{\"a\":[{}]}").unwrap();
        assert_eq!(max_depth(&v, 0), 2);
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
