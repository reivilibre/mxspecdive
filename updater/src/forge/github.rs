//! GitHub: REST for issue listings (with conditional requests), GraphQL for
//! review threads.

use anyhow::{Context, Result};
use serde_json::{Value, json};

use super::{Forge, Issue, IssueListing, ReviewThread};
use crate::config::RepoRef;
use crate::http::{Fetched, Http};
use crate::model::PullState;

const API: &str = "https://api.github.com";

const REVIEW_THREADS_QUERY: &str = "
query($owner: String!, $name: String!, $number: Int!, $cursor: String) {
  repository(owner: $owner, name: $name) {
    pullRequest(number: $number) {
      reviewThreads(first: 100, after: $cursor) {
        pageInfo { hasNextPage endCursor }
        nodes {
          id isResolved isOutdated path line originalLine
          comments(first: 1) {
            totalCount
            nodes { url createdAt bodyText author { login } originalCommit { oid } }
          }
        }
      }
    }
  }
}";

pub struct GitHub {
    http: Http,
    token: Option<String>,
}

impl GitHub {
    pub fn new(http: Http, token: Option<String>) -> GitHub {
        if token.is_none() {
            log::warn!(
                "GITHUB_TOKEN is not set: GitHub API limits are much lower, and review threads are skipped"
            );
        }
        GitHub { http, token }
    }

    fn headers(&self) -> Vec<(&'static str, String)> {
        let mut headers = vec![
            ("Accept", "application/vnd.github+json".to_owned()),
            ("X-GitHub-Api-Version", "2022-11-28".to_owned()),
        ];
        if let Some(token) = &self.token {
            headers.push(("Authorization", format!("Bearer {token}")));
        }
        headers
    }
}

impl Forge for GitHub {
    fn issues_since(
        &mut self,
        repo: &RepoRef,
        since: Option<&str>,
        etag: Option<&str>,
        max_pages: u32,
    ) -> Result<Option<IssueListing>> {
        let mut url = format!(
            "{API}/repos/{}/issues?state=all&sort=updated&direction=asc&per_page=100",
            repo.slug
        );
        if let Some(since) = since {
            url.push_str(&format!("&since={since}"));
        }
        let headers = self.headers();
        let mut listing = IssueListing {
            issues: Vec::new(),
            cursor: since.map(str::to_owned),
            etag: None,
            incomplete: false,
        };
        let mut next = Some(url);
        let mut page = 0;
        while let Some(url) = next.take() {
            if page == max_pages {
                listing.incomplete = true;
                break;
            }
            let first = page == 0;
            let fetched = self
                .http
                .get_json(&url, &headers, if first { etag } else { None })?;
            let (body, page_etag, page_next) = match fetched {
                Fetched::NotModified => return Ok(None),
                Fetched::Body { json, etag, next } => (json, etag, next),
            };
            if first {
                listing.etag = page_etag;
            }
            for item in body.as_array().context("issue listing is not an array")? {
                let issue = parse_issue(item)?;
                listing.cursor = Some(issue.updated_at.clone());
                listing.issues.push(issue);
            }
            next = page_next;
            page += 1;
        }
        Ok(Some(listing))
    }

    fn open_review_threads(&mut self, repo: &RepoRef, number: u64) -> Result<Vec<ReviewThread>> {
        if self.token.is_none() {
            return Ok(Vec::new());
        }
        let (owner, name) = repo
            .slug
            .split_once('/')
            .context("repository slug is not owner/name")?;
        let headers = self.headers();
        let mut threads = Vec::new();
        let mut cursor: Option<String> = None;
        loop {
            let response = self.http.post_json(
                &format!("{API}/graphql"),
                &headers,
                &json!({
                    "query": REVIEW_THREADS_QUERY,
                    "variables": {"owner": owner, "name": name, "number": number, "cursor": cursor},
                }),
            )?;
            if let Some(errors) = response.get("errors") {
                anyhow::bail!("GraphQL errors for {}#{number}: {errors}", repo.slug);
            }
            let connection = response
                .pointer("/data/repository/pullRequest/reviewThreads")
                .context("no reviewThreads in GraphQL response")?;
            for node in connection["nodes"].as_array().into_iter().flatten() {
                if node["isResolved"].as_bool() == Some(true) {
                    continue;
                }
                let first = &node["comments"]["nodes"][0];
                threads.push(ReviewThread {
                    id: str_field(node, "id"),
                    url: str_field(first, "url"),
                    author: first["author"]["login"]
                        .as_str()
                        .unwrap_or("ghost")
                        .to_owned(),
                    created_at: str_field(first, "createdAt"),
                    comment_count: node["comments"]["totalCount"].as_u64().unwrap_or(0) as u32,
                    body: str_field(first, "bodyText"),
                    outdated: node["isOutdated"].as_bool().unwrap_or(false),
                    path: str_field(node, "path"),
                    line: node["line"].as_u64().map(|l| l as u32),
                    original_line: node["originalLine"].as_u64().map(|l| l as u32),
                    original_commit: first["originalCommit"]["oid"].as_str().map(str::to_owned),
                });
            }
            if connection["pageInfo"]["hasNextPage"].as_bool() != Some(true) {
                break;
            }
            cursor = connection["pageInfo"]["endCursor"]
                .as_str()
                .map(str::to_owned);
        }
        Ok(threads)
    }

    fn pull_request_refspec(&self) -> &'static str {
        "+refs/pull/*/head:refs/remotes/pr/*"
    }
}

fn str_field(value: &Value, key: &str) -> String {
    value[key].as_str().unwrap_or_default().to_owned()
}

fn parse_issue(item: &Value) -> Result<Issue> {
    let is_pull_request = item.get("pull_request").is_some();
    let merged = item
        .pointer("/pull_request/merged_at")
        .is_some_and(|v| !v.is_null());
    let state = match (item["state"].as_str(), merged) {
        (_, true) => PullState::Merged,
        (Some("open"), _) => PullState::Open,
        _ => PullState::Closed,
    };
    let mut labels: Vec<String> = item["labels"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|l| l["name"].as_str().map(str::to_owned))
        .collect();
    labels.sort();
    Ok(Issue {
        number: item["number"].as_u64().context("issue without a number")?,
        title: str_field(item, "title"),
        url: str_field(item, "html_url"),
        state,
        labels,
        author: item["user"]["login"].as_str().unwrap_or("ghost").to_owned(),
        created_at: str_field(item, "created_at"),
        updated_at: str_field(item, "updated_at"),
        body: str_field(item, "body"),
        is_pull_request,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_merged_pull_requests() {
        let item = json!({
            "number": 4186, "title": "MSC4186: Simplified Sliding Sync",
            "html_url": "https://github.com/matrix-org/matrix-spec-proposals/pull/4186",
            "state": "closed", "labels": [{"name": "proposal"}, {"name": "kind:core"}],
            "user": {"login": "erikjohnston"}, "created_at": "2024-08-01T00:00:00Z",
            "updated_at": "2024-09-01T00:00:00Z", "body": null,
            "pull_request": {"merged_at": "2024-09-01T00:00:00Z"}
        });
        let issue = parse_issue(&item).unwrap();
        assert_eq!(issue.state, PullState::Merged);
        assert!(issue.is_pull_request);
        assert_eq!(issue.labels, ["kind:core", "proposal"]);
        assert_eq!(issue.body, "");
    }
}
