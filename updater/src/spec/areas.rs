//! Spec areas: the unit of work for reviewing the base spec. Each content
//! file is split at its `##` headings (and a long section further at its
//! `###`, then `####`, headings); an area owns its prose and the endpoints and events whose
//! shortcodes it places.

use serde::Serialize;

use super::markdown::{self, BlockKind};
use super::{OperationKey, Spec};

/// Sections longer than this are split at their next level of headings.
pub const MAX_AREA_LINES: usize = 300;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Area {
    /// `client-server-api/modules/room_upgrades#room-upgrades`.
    pub id: String,
    /// The content file, relative to the checkout.
    pub document: String,
    /// The heading the area starts at; `None` for text before the first.
    pub heading: Option<String>,
    pub title: String,
    /// Byte range in the document.
    pub start: usize,
    pub end: usize,
    pub operations: Vec<OperationKey>,
    /// Event schema names (as in `Spec::events`).
    pub events: Vec<String>,
}

impl Area {
    pub fn text<'a>(&self, document: &'a str) -> &'a str {
        &document[self.start..self.end]
    }

    /// Where the area's review files live in the data repo.
    pub fn dir(&self) -> String {
        format!("spec-review/{}", self.id.replace('#', "/"))
    }

    /// The ID as a lowercase hyphenated slug, for divergence IDs.
    pub fn slug(&self) -> String {
        let mut slug = String::new();
        for c in self.id.chars() {
            if c.is_ascii_alphanumeric() {
                slug.push(c.to_ascii_lowercase());
            } else if !slug.ends_with('-') {
                slug.push('-');
            }
        }
        slug.trim_matches('-').to_owned()
    }

    /// Whether there are endpoints or events for implementations to diverge
    /// from.
    pub fn has_schemas(&self) -> bool {
        !self.operations.is_empty() || !self.events.is_empty()
    }
}

/// Every area of the spec, in document order.
pub fn areas(spec: &Spec) -> Vec<Area> {
    spec.documents
        .iter()
        .flat_map(|(document, text)| document_areas(spec, document, text))
        .collect()
}

/// `content/client-server-api/_index.md` becomes `client-server-api`.
fn document_key(document: &str) -> String {
    let key = document
        .trim_start_matches("content/")
        .trim_end_matches(".md")
        .trim_end_matches("/_index");
    if key == "_index" {
        "index".to_owned()
    } else {
        key.to_owned()
    }
}

fn document_areas(spec: &Spec, document: &str, text: &str) -> Vec<Area> {
    // Heading positions: (start, level, id, title).
    let headings: Vec<(usize, usize, String, String)> = markdown::blocks(text)
        .into_iter()
        .filter(|b| b.kind == BlockKind::Heading)
        .filter_map(|b| {
            let line = b.text(text).trim_start();
            let level = markdown::heading_level(line)?;
            Some((
                b.start,
                level,
                markdown::heading_id(line),
                heading_title(line),
            ))
        })
        .collect();

    // Split at second-level (or higher) headings...
    let mut cuts: Vec<usize> = headings.iter().filter(|h| h.1 <= 2).map(|h| h.0).collect();
    // ...and long sections again at their next level of headings, down to
    // the fourth.
    for level in 3..=4 {
        cuts.sort_unstable();
        let mut bounds = vec![0];
        bounds.extend(&cuts);
        bounds.push(text.len());
        let mut extra = Vec::new();
        for pair in bounds.windows(2) {
            let (start, end) = (pair[0], pair[1]);
            if text[start..end].lines().count() > MAX_AREA_LINES {
                extra.extend(
                    headings
                        .iter()
                        .filter(|h| h.1 == level && h.0 > start && h.0 < end)
                        .map(|h| h.0),
                );
            }
        }
        cuts.extend(extra);
    }
    cuts.sort_unstable();
    cuts.dedup();

    let key = document_key(document);
    let mut starts = vec![0];
    starts.extend(cuts.iter().copied().filter(|&c| c > 0));
    let mut used = std::collections::BTreeSet::new();
    let mut out = Vec::new();
    for (i, &start) in starts.iter().enumerate() {
        let end = starts.get(i + 1).copied().unwrap_or(text.len());
        let heading = headings.iter().find(|h| h.0 == start);
        let area_text = &text[start..end];
        if heading.is_none() && !has_prose(area_text) {
            continue;
        }
        let base = heading.map_or("intro".to_owned(), |h| h.2.clone());
        let mut name = base.clone();
        let mut n = 0;
        while !used.insert(name.clone()) {
            n += 1;
            name = format!("{base}-{n}");
        }
        let (operations, events) = owned_schemas(spec, area_text);
        out.push(Area {
            id: format!("{key}#{name}"),
            document: document.to_owned(),
            heading: heading.map(|h| h.2.clone()),
            title: match heading {
                Some(h) => h.3.clone(),
                None => untitled_area_title(&headings, start, end, text),
            },
            start,
            end,
            operations,
            events,
        });
    }
    out
}

/// A title for text before the first cut: its first heading, else the
/// document's front matter title.
fn untitled_area_title(
    headings: &[(usize, usize, String, String)],
    start: usize,
    end: usize,
    text: &str,
) -> String {
    if let Some(h) = headings.iter().find(|h| h.0 >= start && h.0 < end) {
        return h.3.clone();
    }
    text.lines()
        .take_while(|l| !l.is_empty() || text.starts_with("---"))
        .find_map(|l| l.strip_prefix("title:"))
        .map(|t| t.trim().trim_matches('"').to_owned())
        .unwrap_or_else(|| "Introduction".to_owned())
}

/// Whether text has anything but front matter and blank lines.
fn has_prose(text: &str) -> bool {
    markdown::blocks(text)
        .iter()
        .any(|b| b.kind != BlockKind::FrontMatter)
}

fn heading_title(line: &str) -> String {
    markdown::decode_entities(markdown::heading_parts(line).0)
}

/// The value of `name="value"` in a shortcode's arguments.
fn argument<'a>(arguments: &'a str, name: &str) -> Option<&'a str> {
    let start = arguments.find(&format!("{name}=\""))? + name.len() + 2;
    let end = arguments[start..].find('"')?;
    Some(&arguments[start..start + end])
}

/// The schemas `text` includes with shortcodes (`definition`,
/// `event-fields`), by path under `data/` without the extension.
pub fn included_definitions(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    for (i, _) in text.match_indices("{{%") {
        let Some(close) = text[i..].find("%}}") else {
            continue;
        };
        let inner = text[i + 3..i + close].trim();
        let (name, arguments) = inner.split_once(' ').unwrap_or((inner, ""));
        let path = match name {
            "definition" => argument(arguments, "path").map(str::to_owned),
            "event-fields" => argument(arguments, "event_type")
                .map(|t| format!("event-schemas/schema/core-event-schema/{t}")),
            _ => None,
        };
        out.extend(path);
    }
    out
}

/// The endpoints and events placed by shortcodes in `text`.
fn owned_schemas(spec: &Spec, text: &str) -> (Vec<OperationKey>, Vec<String>) {
    let mut operations = std::collections::BTreeSet::new();
    let mut events = std::collections::BTreeSet::new();
    for (i, _) in text.match_indices("{{%") {
        let Some(close) = text[i..].find("%}}") else {
            continue;
        };
        let inner = text[i + 3..i + close].trim();
        let (name, arguments) = inner.split_once(' ').unwrap_or((inner, ""));
        match name {
            "http-api" => {
                if let (Some(api), Some(file)) =
                    (argument(arguments, "spec"), argument(arguments, "api"))
                {
                    let file = format!("{}/{api}/{file}.yaml", super::API_DIR);
                    operations.extend(
                        spec.operations
                            .values()
                            .filter(|o| o.file == file)
                            .map(|o| o.key()),
                    );
                }
            }
            "event" => {
                if let Some(event) = argument(arguments, "event")
                    && spec.events.contains_key(event)
                {
                    events.insert(event.to_owned());
                }
            }
            "event-group" => {
                if let Some(group) = argument(arguments, "group_name") {
                    let prefix = format!("{group}.");
                    events.extend(
                        spec.events
                            .values()
                            .filter(|e| e.event_type.starts_with(&prefix))
                            .map(|e| e.name.clone()),
                    );
                }
            }
            "msgtypes" => events.extend(
                spec.events
                    .values()
                    .filter(|e| e.event_type == "m.room.message" && e.variant.is_some())
                    .map(|e| e.name.clone()),
            ),
            _ => {}
        }
    }
    (
        operations.into_iter().collect(),
        events.into_iter().collect(),
    )
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::*;
    use crate::spec::{EventSchema, Operation, routes};

    fn operation(api: &str, file: &str, id: &str) -> Operation {
        Operation {
            api: api.into(),
            operation_id: id.into(),
            method: "GET".into(),
            full_path: format!("/_matrix/client/v3/{id}"),
            file: format!("data/api/{api}/{file}.yaml"),
            endpoint: routes::classify(&format!("/_matrix/client/v3/{id}")),
            resolved: serde_json::Value::Null,
        }
    }

    fn event(name: &str) -> EventSchema {
        let (event_type, variant) = match name.split_once('$') {
            Some((t, v)) => (t.to_owned(), Some(v.to_owned())),
            None => (name.to_owned(), None),
        };
        EventSchema {
            name: name.into(),
            event_type,
            variant,
            file: String::new(),
            resolved: serde_json::Value::Null,
        }
    }

    fn spec(documents: &[(&str, String)]) -> Spec {
        let operations = [
            operation("client-server", "room_upgrades", "upgradeRoom"),
            operation("client-server", "joining", "joinRoom"),
        ];
        let events = [
            "m.call.invite",
            "m.call.hangup",
            "m.room.message$m.text",
            "m.room.message",
            "m.room.tombstone",
        ];
        Spec {
            definitions: BTreeMap::new(),
            operations: operations.into_iter().map(|o| (o.key(), o)).collect(),
            events: events.iter().map(|e| (e.to_string(), event(e))).collect(),
            documents: documents
                .iter()
                .map(|(k, v)| (k.to_string(), v.clone()))
                .collect::<BTreeMap<_, _>>(),
        }
    }

    #[test]
    fn finds_included_definitions() {
        let text = "{{% definition path=\"api/server-server/definitions/edu\" %}}\n\n\
                    {{% event-fields event_type=\"room_event\" %}}\n\n\
                    {{% event event=\"m.room.tombstone\" %}}\n";
        assert_eq!(
            included_definitions(text),
            [
                "api/server-server/definitions/edu",
                "event-schemas/schema/core-event-schema/room_event"
            ]
        );
    }

    #[test]
    fn splits_at_second_level_headings() {
        let text = "---\ntitle: Rooms\n---\n\nIntro text.\n\n## Upgrades\n\nUpgrade prose.\n\n\
                    {{% http-api spec=\"client-server\" api=\"room_upgrades\" %}}\n\n\
                    {{% event event=\"m.room.tombstone\" %}}\n\n### Detail\n\nMore.\n\n\
                    ## Calls {#voip}\n\n{{% event-group group_name=\"m.call\" %}}\n\n{{% msgtypes %}}\n";
        let spec = spec(&[(
            "content/client-server-api/modules/rooms.md",
            text.to_owned(),
        )]);
        let areas = areas(&spec);
        let ids: Vec<&str> = areas.iter().map(|a| a.id.as_str()).collect();
        assert_eq!(
            ids,
            [
                "client-server-api/modules/rooms#intro",
                "client-server-api/modules/rooms#upgrades",
                "client-server-api/modules/rooms#voip"
            ]
        );
        let upgrades = &areas[1];
        assert_eq!(upgrades.title, "Upgrades");
        assert!(upgrades.text(text).starts_with("## Upgrades"));
        assert!(upgrades.text(text).contains("More."));
        assert_eq!(
            upgrades.operations,
            [("client-server".to_owned(), "upgradeRoom".to_owned())]
        );
        assert_eq!(upgrades.events, ["m.room.tombstone"]);
        assert_eq!(
            areas[2].events,
            ["m.call.hangup", "m.call.invite", "m.room.message$m.text"]
        );
        assert!(!areas[0].has_schemas());
        assert_eq!(areas[0].title, "Rooms");
        assert_eq!(
            upgrades.dir(),
            "spec-review/client-server-api/modules/rooms/upgrades"
        );
        assert_eq!(upgrades.slug(), "client-server-api-modules-rooms-upgrades");
    }

    #[test]
    fn long_sections_split_at_third_level_headings() {
        let filler = "Line.\n".repeat(MAX_AREA_LINES);
        let text = format!("## Big\n\nStart.\n\n### Part one\n\n{filler}\n### Part two\n\nEnd.\n");
        let spec = spec(&[("content/client-server-api/_index.md", text)]);
        let ids: Vec<String> = areas(&spec).into_iter().map(|a| a.id).collect();
        assert_eq!(
            ids,
            [
                "client-server-api#big",
                "client-server-api#part-one",
                "client-server-api#part-two"
            ]
        );
    }

    #[test]
    fn duplicate_heading_ids_are_numbered() {
        let text = "## Errors\n\nA.\n\n## Errors\n\nB.\n".to_owned();
        let spec = spec(&[("content/appendices.md", text)]);
        let ids: Vec<String> = areas(&spec).into_iter().map(|a| a.id).collect();
        assert_eq!(ids, ["appendices#errors", "appendices#errors-1"]);
    }

    #[test]
    fn titles_lose_heading_attributes() {
        let text = "## Login {id=\"legacy-login\"}\n\nA.\n".to_owned();
        let spec = spec(&[("content/client-server-api/_index.md", text)]);
        let areas = areas(&spec);
        assert_eq!(areas[0].id, "client-server-api#legacy-login");
        assert_eq!(areas[0].title, "Login");
    }

    #[test]
    fn titles_decode_entities() {
        let text = "## Homeserver -&gt; AS\n\nB.\n".to_owned();
        let spec = spec(&[("content/application-service-api.md", text)]);
        let areas = areas(&spec);
        assert_eq!(areas[0].id, "application-service-api#homeserver---as");
        assert_eq!(areas[0].title, "Homeserver -> AS");
    }
}

#[cfg(test)]
mod real_spec_tests {
    use super::*;

    /// Needs a real matrix-spec checkout in `MSD_TEST_SPEC`.
    #[test]
    fn real_spec_areas() {
        let Ok(root) = std::env::var("MSD_TEST_SPEC") else {
            return;
        };
        let spec = Spec::load(std::path::Path::new(&root)).unwrap();
        let areas = areas(&spec);
        let owned: std::collections::BTreeSet<_> =
            areas.iter().flat_map(|a| a.operations.clone()).collect();
        let largest = areas
            .iter()
            .map(|a| a.text(&spec.documents[&a.document]).lines().count())
            .max()
            .unwrap();
        eprintln!(
            "{} areas, {} with schemas, {}/{} operations owned, {} events owned, largest {largest} lines",
            areas.len(),
            areas.iter().filter(|a| a.has_schemas()).count(),
            owned.len(),
            spec.operations.len(),
            areas
                .iter()
                .flat_map(|a| a.events.clone())
                .collect::<std::collections::BTreeSet<_>>()
                .len(),
        );
        assert!(owned.len() * 10 > spec.operations.len() * 9);
    }
}
