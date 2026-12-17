//! Loads the spec's YAML files as JSON values and inlines their `$ref`s.

use std::collections::BTreeMap;
use std::path::{Component, Path, PathBuf};

use anyhow::{Context, Result, bail};
use serde_json::{Map, Value};

/// Loads YAML files from one root and resolves references between them,
/// caching each file.
pub struct Resolver {
    root: PathBuf,
    files: BTreeMap<PathBuf, Value>,
}

impl Resolver {
    pub fn new(root: &Path) -> Resolver {
        Resolver {
            root: root.to_owned(),
            files: BTreeMap::new(),
        }
    }

    /// The parsed contents of `rel` (relative to the root).
    pub fn load(&mut self, rel: &Path) -> Result<&Value> {
        if !self.files.contains_key(rel) {
            let path = self.root.join(rel);
            let text = std::fs::read_to_string(&path)
                .with_context(|| format!("reading {}", path.display()))?;
            let value = parse_yaml(&text).with_context(|| format!("parsing {}", rel.display()))?;
            self.files.insert(rel.to_owned(), value);
        }
        Ok(&self.files[rel])
    }

    /// Returns `value` (found in file `rel`) with every `$ref` inlined.
    /// References that would recurse are left as `$ref`s.
    pub fn resolve(&mut self, rel: &Path, value: &Value) -> Result<Value> {
        let mut stack = Vec::new();
        self.resolve_inner(rel, value, &mut stack)
    }

    fn resolve_inner(
        &mut self,
        rel: &Path,
        value: &Value,
        stack: &mut Vec<String>,
    ) -> Result<Value> {
        match value {
            Value::Object(object) => {
                if let Some(Value::String(reference)) = object.get("$ref") {
                    let (target_file, pointer) = split_reference(rel, reference)?;
                    let key = format!("{}#{pointer}", target_file.display());
                    if stack.contains(&key) {
                        return Ok(value.clone());
                    }
                    let target = self
                        .load(&target_file)?
                        .pointer(&pointer)
                        .cloned()
                        .with_context(|| {
                            format!("dangling $ref {reference} in {}", rel.display())
                        })?;
                    stack.push(key);
                    let resolved = self.resolve_inner(&target_file, &target, stack);
                    stack.pop();
                    let mut resolved = resolved?;
                    // OpenAPI 3.1 allows siblings of `$ref`; they win.
                    if object.len() > 1
                        && let Value::Object(resolved_object) = &mut resolved
                    {
                        for (k, v) in object {
                            if k != "$ref" {
                                resolved_object
                                    .insert(k.clone(), self.resolve_inner(rel, v, stack)?);
                            }
                        }
                    }
                    return Ok(resolved);
                }
                let mut out = Map::new();
                for (k, v) in object {
                    out.insert(k.clone(), self.resolve_inner(rel, v, stack)?);
                }
                Ok(Value::Object(out))
            }
            Value::Array(items) => Ok(Value::Array(
                items
                    .iter()
                    .map(|v| self.resolve_inner(rel, v, stack))
                    .collect::<Result<_>>()?,
            )),
            other => Ok(other.clone()),
        }
    }
}

/// Splits `definitions/foo.yaml#/bar` (relative to the file `rel`) into the
/// target file and a JSON Pointer.
fn split_reference(rel: &Path, reference: &str) -> Result<(PathBuf, String)> {
    let (file, fragment) = reference.split_once('#').unwrap_or((reference, ""));
    if file.contains("://") {
        bail!("external $ref {reference} in {}", rel.display());
    }
    let target = if file.is_empty() {
        rel.to_owned()
    } else {
        normalise(&rel.parent().unwrap_or(Path::new("")).join(file))
    };
    Ok((target, fragment.to_owned()))
}

/// Resolves `..` and `.` lexically, as the files are all under one root.
fn normalise(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for component in path.components() {
        match component {
            Component::ParentDir => {
                out.pop();
            }
            Component::CurDir => {}
            other => out.push(other),
        }
    }
    out
}

/// Parses YAML into JSON values, stringifying non-string keys.
pub fn parse_yaml(text: &str) -> Result<Value> {
    let yaml: serde_yaml::Value = serde_yaml::from_str(text)?;
    yaml_to_json(yaml)
}

fn yaml_to_json(yaml: serde_yaml::Value) -> Result<Value> {
    use serde_yaml::Value as Y;
    Ok(match yaml {
        Y::Null => Value::Null,
        Y::Bool(b) => Value::Bool(b),
        Y::Number(n) => {
            if let Some(i) = n.as_i64() {
                Value::from(i)
            } else if let Some(u) = n.as_u64() {
                Value::from(u)
            } else {
                Value::from(n.as_f64().unwrap_or(f64::NAN))
            }
        }
        Y::String(s) => Value::String(s),
        Y::Sequence(items) => {
            Value::Array(items.into_iter().map(yaml_to_json).collect::<Result<_>>()?)
        }
        Y::Mapping(mapping) => {
            let mut out = Map::new();
            for (k, v) in mapping {
                let key = match k {
                    Y::String(s) => s,
                    Y::Number(n) => n.to_string(),
                    Y::Bool(b) => b.to_string(),
                    other => bail!("unsupported YAML key {other:?}"),
                };
                out.insert(key, yaml_to_json(v)?);
            }
            Value::Object(out)
        }
        Y::Tagged(tagged) => yaml_to_json(tagged.value)?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inlines_relative_and_local_references() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("api/definitions")).unwrap();
        std::fs::write(
            dir.path().join("api/definitions/thing.yaml"),
            "type: object\nproperties:\n  child:\n    $ref: '#/definitions/child'\n\
             definitions:\n  child: {type: string, maxLength: 255}\n",
        )
        .unwrap();
        std::fs::write(
            dir.path().join("api/op.yaml"),
            "schema:\n  $ref: definitions/thing.yaml\n  description: Overridden\n\
             loop:\n  $ref: '#/loop'\n200: numeric key\n",
        )
        .unwrap();
        let mut resolver = Resolver::new(dir.path());
        let file = Path::new("api/op.yaml");
        let raw = resolver.load(file).unwrap().clone();
        let resolved = resolver.resolve(file, &raw).unwrap();
        assert_eq!(
            resolved.pointer("/schema/properties/child/maxLength"),
            Some(&Value::from(255))
        );
        assert_eq!(
            resolved.pointer("/schema/description"),
            Some(&Value::from("Overridden"))
        );
        assert_eq!(resolved.pointer("/loop/$ref"), Some(&Value::from("#/loop")));
        assert_eq!(resolved.pointer("/200"), Some(&Value::from("numeric key")));
    }
}
