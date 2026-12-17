//! Forges (GitHub, and in future others) behind one interface, so nothing
//! else needs to know where a repository is hosted.

pub mod github;

use anyhow::Result;

use crate::config::{ForgeKind, RepoRef};
use crate::http::Http;
use crate::model::PullState;

/// An issue or pull request.
#[derive(Debug, Clone)]
pub struct Issue {
    pub number: u64,
    pub title: String,
    pub url: String,
    pub state: PullState,
    pub labels: Vec<String>,
    pub author: String,
    pub created_at: String,
    pub updated_at: String,
    pub body: String,
    pub is_pull_request: bool,
}

pub struct IssueListing {
    /// Oldest update first.
    pub issues: Vec<Issue>,
    /// Pass back as `since` next time.
    pub cursor: Option<String>,
    /// ETag of the first page, for a conditional request next time.
    pub etag: Option<String>,
    /// Whether the listing stopped at the page limit with more to come.
    pub incomplete: bool,
}

/// An unresolved review thread on a pull request, attached to a line.
#[derive(Debug, Clone)]
pub struct ReviewThread {
    pub id: String,
    pub url: String,
    pub author: String,
    pub created_at: String,
    pub comment_count: u32,
    /// The first comment.
    pub body: String,
    pub outdated: bool,
    pub path: String,
    /// 1-based line in the file at the pull request's head, if current.
    pub line: Option<u32>,
    /// 1-based line in the file at `original_commit`.
    pub original_line: Option<u32>,
    pub original_commit: Option<String>,
}

pub trait Forge {
    /// Issues and pull requests updated at or after `since`, oldest first,
    /// up to `max_pages` pages. `Ok(None)` if the ETag still matches.
    fn issues_since(
        &mut self,
        repo: &RepoRef,
        since: Option<&str>,
        etag: Option<&str>,
        max_pages: u32,
    ) -> Result<Option<IssueListing>>;

    /// Unresolved review threads on pull request `number`.
    fn open_review_threads(&mut self, repo: &RepoRef, number: u64) -> Result<Vec<ReviewThread>>;

    /// Git refspec that fetches every pull request's head into
    /// `refs/remotes/pr/<number>`.
    fn pull_request_refspec(&self) -> &'static str;
}

pub struct Forges {
    github: github::GitHub,
}

impl Forges {
    pub fn new(http: Http) -> Forges {
        Forges {
            github: github::GitHub::new(http, std::env::var("GITHUB_TOKEN").ok()),
        }
    }

    pub fn for_repo(&mut self, repo: &RepoRef) -> &mut dyn Forge {
        match repo.forge {
            ForgeKind::Github => &mut self.github,
        }
    }
}
