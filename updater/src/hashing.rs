//! Content hashes used to record what a derived file was made from.

use sha2::{Digest, Sha256};

pub fn hash_bytes(data: &[u8]) -> String {
    let digest = Sha256::digest(data);
    let mut out = String::with_capacity(7 + 64);
    out.push_str("sha256:");
    for byte in digest.iter() {
        out.push_str(&format!("{byte:02x}"));
    }
    out
}

pub fn hash_str(data: &str) -> String {
    hash_bytes(data.as_bytes())
}

/// Current time as RFC 3339 in UTC, to the second.
pub fn now_rfc3339() -> String {
    let now = time::OffsetDateTime::now_utc()
        .replace_nanosecond(0)
        .expect("0 is a valid nanosecond");
    now.format(&time::format_description::well_known::Rfc3339)
        .expect("formatting the current time")
}

/// Whole days between an RFC 3339 timestamp and now; `None` if it doesn't
/// parse.
pub fn days_since(timestamp: &str) -> Option<i64> {
    let then = time::OffsetDateTime::parse(
        timestamp,
        &time::format_description::well_known::Rfc3339,
    )
    .ok()?;
    Some((time::OffsetDateTime::now_utc() - then).whole_days())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hashes_are_prefixed_hex() {
        assert_eq!(
            hash_str(""),
            "sha256:e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
    }

    #[test]
    fn now_round_trips() {
        assert_eq!(days_since(&now_rfc3339()), Some(0));
    }
}
