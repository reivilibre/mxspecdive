//! Site routes for endpoints, e.g. `/_matrix/client/v3/rooms/{roomId}/join`
//! lives at `/api/client/v3/rooms/_roomId_/join`.

use serde::Serialize;

/// Stands in for the version in routes of endpoints that have none, such as
/// `/_matrix/client/versions`, so that canonical routes never collide with
/// the abbreviation routes (`/api/<section>/<full endpoint>`).
pub const UNVERSIONED: &str = "unversioned";

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct EndpointPath {
    /// `client`, `federation`, `media`, `key`, `app`, `identity`, `push`,
    /// `well-known`, ...
    pub section: String,
    /// `v3`, `unstable`, ...; `None` if the path has no version component.
    pub version: Option<String>,
    /// The rest of the path, without a leading slash: `rooms/{roomId}/join`.
    pub rest: String,
}

/// Splits a full endpoint path into section, version and the rest.
pub fn classify(full_path: &str) -> EndpointPath {
    todo!()
}

/// The canonical route, e.g. `/api/client/v3/rooms/_roomId_/join`.
pub fn canonical_route(path: &EndpointPath) -> String {
    todo!()
}

/// The last non-variable component of the path, e.g. `join`.
pub fn short_name(path: &EndpointPath) -> Option<String> {
    todo!()
}

/// Rewrites `{roomId}` components as `_roomId_`.
pub fn route_components(rest: &str) -> String {
    todo!()
}

/// The unstable path an MSC would use for a proposed stable endpoint, e.g.
/// `/_matrix/client/unstable/org.matrix.msc4186/sync` for
/// `/_matrix/client/v5/sync`.
pub fn unstable_alias(full_path: &str, msc: u32) -> Option<String> {
    todo!()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_versioned_paths() {
        let path = classify("/_matrix/client/v3/rooms/{roomId}/join");
        assert_eq!(path.section, "client");
        assert_eq!(path.version.as_deref(), Some("v3"));
        assert_eq!(path.rest, "rooms/{roomId}/join");
        assert_eq!(canonical_route(&path), "/api/client/v3/rooms/_roomId_/join");
        assert_eq!(short_name(&path).as_deref(), Some("join"));
    }

    #[test]
    fn classifies_unversioned_paths() {
        let path = classify("/_matrix/client/versions");
        assert_eq!(path.version, None);
        assert_eq!(canonical_route(&path), "/api/client/unversioned/versions");
        let path = classify("/.well-known/matrix/client");
        assert_eq!(path.section, "well-known");
        assert_eq!(canonical_route(&path), "/api/well-known/unversioned/matrix/client");
    }

    #[test]
    fn classifies_unstable_paths() {
        let path = classify("/_matrix/client/unstable/org.matrix.msc4186/sync");
        assert_eq!(path.version.as_deref(), Some("unstable"));
        assert_eq!(path.rest, "org.matrix.msc4186/sync");
    }

    #[test]
    fn short_name_skips_variables() {
        let path = classify("/_matrix/client/v3/rooms/{roomId}/state/{eventType}/{stateKey}");
        assert_eq!(short_name(&path).as_deref(), Some("state"));
        let path = classify("/_matrix/federation/v1/send/{txnId}");
        assert_eq!(short_name(&path).as_deref(), Some("send"));
    }

    #[test]
    fn unstable_alias_replaces_the_version() {
        assert_eq!(
            unstable_alias("/_matrix/client/v5/sync", 4186).as_deref(),
            Some("/_matrix/client/unstable/org.matrix.msc4186/sync")
        );
        assert_eq!(unstable_alias("/.well-known/matrix/client", 1), None);
    }
}
