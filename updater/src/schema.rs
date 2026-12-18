//! The data repo's schema, for the site (and anything else) to build from:
//! every kind of file in it, with a JSON Schema for each structured one.
//! `msd schema` prints it; it's kept in the code repo as
//! `schema/data.schema.json`, and a test checks that copy is current.

use schemars::generate::{SchemaGenerator, SchemaSettings};
use schemars::{JsonSchema, Schema};
use serde::Serialize;
use serde_json::{Value, json};

use crate::model;

#[derive(Debug, Serialize)]
pub struct FileKind {
    /// Relative to the data repo; `{placeholders}` stand for variable parts.
    pub path: &'static str,
    /// `toml`, `json`, `markdown`, `patch`, or `directory`.
    pub format: &'static str,
    /// The `$ref` of its schema, if it's a structured file of ours.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub schema: Option<String>,
    /// Only for the updater's own use; the site shouldn't read it.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub internal: bool,
    pub description: &'static str,
}

struct Files {
    generator: SchemaGenerator,
    files: Vec<FileKind>,
}

impl Files {
    fn typed<T: JsonSchema>(&mut self, path: &'static str, description: &'static str) {
        let format = if path.ends_with(".json") {
            "json"
        } else {
            "toml"
        };
        let reference = self.generator.subschema_for::<T>();
        self.files.push(FileKind {
            path,
            format,
            schema: reference
                .get("$ref")
                .and_then(Value::as_str)
                .map(str::to_owned),
            internal: false,
            description,
        });
    }

    fn untyped(&mut self, path: &'static str, format: &'static str, description: &'static str) {
        self.files.push(FileKind {
            path,
            format,
            schema: None,
            internal: false,
            description,
        });
    }

    /// Marks the file kind just added as internal.
    fn internal(&mut self) {
        if let Some(last) = self.files.last_mut() {
            last.internal = true;
        }
    }
}

/// The whole schema document.
pub fn schema() -> Value {
    let mut files = Files {
        generator: SchemaGenerator::new(SchemaSettings::draft2020_12()),
        files: Vec::new(),
    };

    files.typed::<model::SourceIndex>(
        "sources.toml",
        "The pinned source repositories and their commits.",
    );
    files.untyped(
        "sources/{source}",
        "directory",
        "A source repository, as a git submodule. The site reads the spec's \
         prose from `sources/matrix-spec/content/**.md` (Hugo markdown); \
         spec areas give byte ranges into those files.",
    );
    files.typed::<model::SpecMeta>(
        "spec/meta.toml",
        "The matrix-spec commit everything under `spec/` was exported from.",
    );
    files.typed::<model::EndpointIndex>(
        "spec/endpoints.toml",
        "Every endpoint (operation) of the base spec, with its site route.",
    );
    files.untyped(
        "spec/operations/{api}/{operationId}.json",
        "json",
        "An OpenAPI operation object, with path-level parameters merged in \
         and every `$ref` inlined.",
    );
    files.typed::<model::EventIndex>("spec/events.toml", "Every event schema of the base spec.");
    files.untyped(
        "spec/events/{name}.json",
        "json",
        "An event's JSON Schema, with every `$ref` inlined. `{name}` is the \
         event type, then `$` and the variant (e.g. a `msgtype`) if any.",
    );
    files.untyped(
        "spec/definitions/{path}.json",
        "json",
        "A JSON Schema the spec's prose includes (with the `definition` or \
         `event-fields` shortcode), with every `$ref` inlined. `{path}` is \
         its path under matrix-spec's `data/`, without the extension.",
    );
    files.typed::<model::AreaIndex>(
        "spec/areas.toml",
        "The spec split into areas: the unit it is reviewed and audited in.",
    );
    files.typed::<model::MscMeta>(
        "msc/{number}/meta.toml",
        "An MSC's pull request metadata, and whether it is included.",
    );
    files.untyped(
        "msc/{number}/text.md",
        "markdown",
        "The MSC's proposal text, as of its pull request's head. Kept for \
         excluded MSCs too.",
    );
    files.typed::<model::Threads>(
        "msc/{number}/threads.toml",
        "Unresolved review threads, anchored to the text where possible.",
    );
    files.untyped(
        "msc/{number}/conversion.patch",
        "patch",
        "The MSC's schema changes, as a git patch against matrix-spec.",
    );
    files.typed::<model::Conversion>(
        "msc/{number}/conversion.toml",
        "About `conversion.patch` (its base commit), unstable names, event kinds, and the MSC blocks for what the patch can't show.",
    );
    files.typed::<model::Overlay>(
        "msc/{number}/overlay.toml",
        "The semantic diff `conversion.patch` makes to the base spec.",
    );
    files.typed::<model::Ambiguities>(
        "msc/{number}/ambiguities.toml",
        "The MSC's ambiguity review.",
    );
    files.typed::<model::Support>(
        "msc/{number}/support/{implementation}.toml",
        "An implementation's support for the MSC. Only present where the \
         implementation's code mentions it.",
    );
    files.typed::<model::Ambiguities>(
        "spec-review/{area}/ambiguities.toml",
        "A spec area's ambiguity review. `spec-review/{area}` is the area's \
         `dir`.",
    );
    files.typed::<model::Support>(
        "spec-review/{area}/support/{implementation}.toml",
        "An implementation's adherence to a spec area.",
    );
    files.typed::<model::Divergence>(
        "divergence/{implementation}/{id}.toml",
        "Where an implementation diverges from an MSC or the spec. Never \
         deleted: fixed ones have `fixed_in`.",
    );
    files.typed::<model::Ticket>(
        "tickets/{forge}/{owner}/{repo}/{number}.toml",
        "An issue, what it mentions, and where it is relevant.",
    );
    files.typed::<model::Gaps>("gaps.toml", "Everything still missing, to work through.");
    files.typed::<model::Cursors>("state/cursors.toml", "API cursors.");
    files.internal();
    files.typed::<model::Failures>("state/failures.toml", "LLM job failure counts.");
    files.internal();
    files.untyped(
        "agent-memory/{scope}",
        "directory",
        "The agent's own notes, per kind of job.",
    );
    files.internal();

    let Files {
        mut generator,
        files,
    } = files;
    let definitions = generator.take_definitions(true);
    let mut root = Schema::default();
    root.insert(
        "$schema".into(),
        "https://json-schema.org/draft/2020-12/schema".into(),
    );
    root.insert("title".into(), "Matrix Spec Dive data repo".into());
    root.insert(
        "description".into(),
        "Every kind of file in the data repo (`files`), with the schemas of \
         the structured ones (`$defs`). TOML files are described as their \
         JSON equivalents. Fields that are absent take their default: empty \
         lists, `false`, or no value."
            .into(),
    );
    root.insert("files".into(), json!(files));
    root.insert("$defs".into(), Value::Object(definitions));
    root.to_value()
}

/// The schema as committed.
pub fn render() -> String {
    let mut text = serde_json::to_string_pretty(&schema()).expect("a schema serialises");
    text.push('\n');
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Where the schema is kept, relative to the code repo.
    const PATH: &str = "schema/data.schema.json";

    /// Run with `MSD_UPDATE_SCHEMA=1` to rewrite the committed copy.
    #[test]
    fn committed_schema_is_current() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join(PATH);
        let fresh = render();
        if std::env::var_os("MSD_UPDATE_SCHEMA").is_some() {
            std::fs::write(&path, &fresh).unwrap();
        }
        let committed = std::fs::read_to_string(&path).unwrap_or_default();
        assert!(
            committed == fresh,
            "{PATH} is out of date: run `MSD_UPDATE_SCHEMA=1 cargo test schema`"
        );
    }

    #[test]
    fn every_file_kind_is_documented() {
        let schema = schema();
        let definitions = schema["$defs"].as_object().unwrap();
        for file in schema["files"].as_array().unwrap() {
            if let Some(reference) = file["schema"].as_str() {
                let name = reference.trim_start_matches("#/$defs/");
                assert!(definitions.contains_key(name), "{reference}");
            }
            assert!(!file["description"].as_str().unwrap().is_empty());
        }
    }
}
