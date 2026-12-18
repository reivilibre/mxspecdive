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
    let trimmed = full_path.trim_start_matches('/');
    let (section, remainder) = if let Some(rest) = trimmed.strip_prefix("_matrix/") {
        rest.split_once('/').unwrap_or((rest, ""))
    } else if let Some(rest) = trimmed.strip_prefix(".well-known/") {
        ("well-known", rest)
    } else {
        ("other", trimmed)
    };
    let (version, rest) = match remainder.split_once('/') {
        Some((first, rest)) if is_version(first) => (Some(first.to_owned()), rest),
        None if is_version(remainder) => (Some(remainder.to_owned()), ""),
        _ => (None, remainder),
    };
    EndpointPath {
        section: section.to_owned(),
        version,
        rest: rest.to_owned(),
    }
}

/// `v3`, `unstable`, or the old `r0`.
fn is_version(component: &str) -> bool {
    component == "unstable"
        || component
            .strip_prefix(['v', 'r'])
            .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
}

/// The canonical route, e.g. `/api/client/v3/rooms/_roomId_/join`.
pub fn canonical_route(path: &EndpointPath) -> String {
    let version = path.version.as_deref().unwrap_or(UNVERSIONED);
    let mut route = format!("/api/{}/{version}", path.section);
    if !path.rest.is_empty() {
        route.push('/');
        route.push_str(&route_components(&path.rest));
    }
    route
}

/// The last non-variable component of the path, e.g. `join`.
pub fn short_name(path: &EndpointPath) -> Option<String> {
    path.rest
        .split('/')
        .rev()
        .find(|c| !c.is_empty() && !is_variable(c))
        .map(str::to_owned)
}

fn is_variable(component: &str) -> bool {
    component.starts_with('{') && component.ends_with('}')
}

/// Rewrites `{roomId}` components as `_roomId_`.
pub fn route_components(rest: &str) -> String {
    rest.split('/')
        .map(|c| {
            if is_variable(c) {
                format!("_{}_", &c[1..c.len() - 1])
            } else {
                c.to_owned()
            }
        })
        .collect::<Vec<_>>()
        .join("/")
}

/// The unstable path an MSC would use for a proposed stable endpoint, e.g.
/// `/_matrix/client/unstable/org.matrix.msc4186/sync` for
/// `/_matrix/client/v5/sync`.
pub fn unstable_alias(full_path: &str, msc: u32) -> Option<String> {
    let path = classify(full_path);
    if !full_path.starts_with("/_matrix/") || path.version.is_none() {
        return None;
    }
    Some(format!(
        "/_matrix/{}/unstable/org.matrix.msc{msc}/{}",
        path.section, path.rest
    ))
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
        assert_eq!(
            canonical_route(&path),
            "/api/well-known/unversioned/matrix/client"
        );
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
