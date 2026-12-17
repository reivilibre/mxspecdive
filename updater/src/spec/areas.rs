//! Spec areas: the unit of work for reviewing the base spec. Each content
//! file is split at its `##` headings (and a long section further at its
//! `###` headings); an area owns its prose and the endpoints and events whose
//! shortcodes it places.

use serde::Serialize;

use super::markdown::{self, BlockKind};
use super::{OperationKey, Spec};

/// Sections longer than this are split at their `###` headings.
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
        todo!()
    }

    /// Whether there are endpoints or events for implementations to diverge
    /// from.
    pub fn has_schemas(&self) -> bool {
        !self.operations.is_empty() || !self.events.is_empty()
    }
}

/// Every area of the spec, in document order.
pub fn areas(spec: &Spec) -> Vec<Area> {
    todo!()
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
        let events = ["m.call.invite", "m.call.hangup", "m.room.message$m.text", "m.room.message", "m.room.tombstone"];
        Spec {
            operations: operations.into_iter().map(|o| (o.key(), o)).collect(),
            events: events.iter().map(|e| (e.to_string(), event(e))).collect(),
            documents: documents.iter().map(|(k, v)| (k.to_string(), v.clone())).collect::<BTreeMap<_, _>>(),
        }
    }

    #[test]
    fn splits_at_second_level_headings() {
        let text = "---\ntitle: Rooms\n---\n\nIntro text.\n\n## Upgrades\n\nUpgrade prose.\n\n\
                    {{% http-api spec=\"client-server\" api=\"room_upgrades\" %}}\n\n\
                    {{% event event=\"m.room.tombstone\" %}}\n\n### Detail\n\nMore.\n\n\
                    ## Calls {#voip}\n\n{{% event-group group_name=\"m.call\" %}}\n\n{{% msgtypes %}}\n";
        let spec = spec(&[("content/client-server-api/modules/rooms.md", text.to_owned())]);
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
        assert_eq!(upgrades.operations, [("client-server".to_owned(), "upgradeRoom".to_owned())]);
        assert_eq!(upgrades.events, ["m.room.tombstone"]);
        assert_eq!(areas[2].events, ["m.call.hangup", "m.call.invite", "m.room.message$m.text"]);
        assert!(!areas[0].has_schemas());
        assert_eq!(upgrades.dir(), "spec-review/client-server-api/modules/rooms/upgrades");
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
}
