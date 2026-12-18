//! Operator configuration (`msd.toml`), plus the secrets that only ever come
//! from the environment.

use std::path::Path;

use anyhow::{Context, Result};
use serde::Deserialize;

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Config {
    pub http: HttpConfig,
    pub spec: SourceRepo,
    pub mscs: MscConfig,
    #[serde(default, rename = "implementation")]
    pub implementations: Vec<Implementation>,
    pub tickets: TicketConfig,
    pub playpen: PlaypenConfig,
    pub llm: LlmConfig,
    pub budget: Budget,
    pub data: DataConfig,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HttpConfig {
    /// Pause between consecutive API requests, to keep it chill.
    pub request_delay_ms: u64,
    pub user_agent: String,
}

/// Which forge hosts a repository. Only GitHub for now, but nothing outside
/// `forge/` should care.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ForgeKind {
    Github,
}

// No `deny_unknown_fields`: serde doesn't support it with `flatten`.
#[derive(Debug, Clone, Deserialize)]
pub struct RepoRef {
    pub forge: ForgeKind,
    /// `owner/name` on the forge.
    pub slug: String,
}

impl RepoRef {
    pub fn clone_url(&self) -> String {
        match self.forge {
            ForgeKind::Github => format!("https://github.com/{}.git", self.slug),
        }
    }

    /// A path-safe identifier, e.g. `github/element-hq/synapse`.
    pub fn storage_key(&self) -> String {
        let forge = match self.forge {
            ForgeKind::Github => "github",
        };
        format!("{forge}/{}", self.slug)
    }
}

/// A repository tracked as a submodule of the data repo.
// No `deny_unknown_fields`: serde doesn't support it with `flatten`.
#[derive(Debug, Clone, Deserialize)]
pub struct SourceRepo {
    #[serde(flatten)]
    pub repo: RepoRef,
    pub branch: String,
    /// Submodule path, relative to the data repo.
    pub path: String,
}

// No `deny_unknown_fields`: serde doesn't support it with `flatten`.
#[derive(Debug, Clone, Deserialize)]
pub struct MscConfig {
    #[serde(flatten)]
    pub source: SourceRepo,
    /// MSCs at or below this number are not processed further (their text is
    /// still kept).
    pub min_number: u32,
    /// The label marking an MSC whose spec PR has merged, i.e. that is
    /// already in matrix-spec `main` (which the site renders). Such MSCs are
    /// not processed further (their text is still kept).
    pub in_spec_label: String,
    /// MSCs known to be in the spec despite lacking the label.
    #[serde(default)]
    pub in_spec: Vec<u32>,
    /// MSCs known not to be (wholly) in the spec despite having the label.
    #[serde(default)]
    pub not_in_spec: Vec<u32>,
    /// Labels that put an MSC in the top priority tier.
    pub fcp_labels: Vec<String>,
    /// Most MSC listing pages fetched in one run; the cursor carries on next
    /// time.
    pub max_pages_per_run: u32,
}

// No `deny_unknown_fields`: serde doesn't support it with `flatten`.
#[derive(Debug, Clone, Deserialize)]
pub struct Implementation {
    /// Short identifier used in paths, e.g. `synapse`.
    pub id: String,
    pub name: String,
    pub kind: String,
    /// The spec's APIs (`client-server`, `server-server`, ...) it implements,
    /// for auditing it against the base spec. Event schemas apply to all.
    #[serde(default)]
    pub apis: Vec<String>,
    #[serde(flatten)]
    pub source: SourceRepo,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TicketConfig {
    /// Most issue listing pages fetched per repository per run.
    pub max_pages_per_run: u32,
    /// Longest ticket body kept, in characters.
    pub max_body_chars: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum NetworkMode {
    /// The playpen's only network is an internal one shared with the
    /// updater's own container, so the proxy is all it can reach.
    Internal,
    /// Local development: the default bridge network, reaching the proxy on
    /// the host. The playpen then has internet access too.
    Dev,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PlaypenConfig {
    /// `docker` or `podman`.
    pub engine: String,
    pub image: String,
    pub network: NetworkMode,
    pub network_name: String,
    pub memory: String,
    pub pids_limit: u32,
    /// Wall-clock limit for a single agent run.
    pub timeout_minutes: u64,
    pub max_turns: u32,
    /// How many times a profile may go back to the agent with linter errors.
    pub max_fix_attempts: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LlmProtocol {
    Openai,
    Anthropic,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LlmConfig {
    pub protocol: LlmProtocol,
    /// Port the proxy listens on, inside the updater's container.
    pub proxy_port: u16,
    /// Network alias the playpen reaches the proxy by.
    pub proxy_host: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Budget {
    pub max_jobs: u32,
    /// Jobs run at the same time, if they don't conflict. Agents spend most
    /// of their time waiting for the LLM, so a few at once mostly shortens
    /// the run; each holds a playpen container (see `playpen.memory`).
    #[serde(default = "one")]
    pub parallel_jobs: u32,
    pub max_wall_minutes: u64,
    /// Total LLM tokens (input + output) per run. No job starts past it;
    /// the proxy cuts running agents off 20% above it.
    pub max_tokens: u64,
    /// LLM requests per run, likewise.
    pub max_requests: u64,
    /// A job whose inputs failed this many times is skipped until they change.
    pub max_failures: u32,
    /// Ambiguity reviews of base spec areas per run.
    pub max_spec_reviews: u32,
    /// Divergence audits of base spec areas per run. Deliberately small: the
    /// first pass over every implementation is meant to take months.
    pub max_spec_audits: u32,
    /// Ticket correlation jobs (batches of tickets) run first in each run,
    /// ahead of the priority order: they are cheap, and would otherwise wait
    /// for every MSC job.
    pub ticket_correlations: u32,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DataConfig {
    /// Push the data repo after this many commits, so a crash loses little.
    pub push_every_commits: u32,
    /// Implementation audits are refreshed for a new implementation commit
    /// only once their last run is older than this.
    pub audit_refresh_days: u32,
    /// The same for audits against base spec areas.
    pub spec_audit_refresh_days: u32,
}

fn one() -> u32 {
    1
}

impl Config {
    pub fn load(path: &Path) -> Result<Config> {
        let text =
            std::fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?;
        let mut config: Config =
            toml::from_str(&text).with_context(|| format!("parsing {}", path.display()))?;
        // Per deployment: CI points this at the image it built for its own
        // owner on GHCR.
        if let Ok(image) = std::env::var("MSD_PLAYPEN_IMAGE") {
            config.playpen.image = image;
        }
        Ok(config)
    }

    pub fn implementation(&self, id: &str) -> Option<&Implementation> {
        self.implementations.iter().find(|i| i.id == id)
    }
}

/// Secrets and per-deployment values; never in `msd.toml`.
#[derive(Debug, Clone)]
pub struct LlmSecrets {
    /// Upstream base URL, e.g. `https://api.example.com/v1`.
    pub base_url: String,
    pub api_key: String,
    pub model: String,
}

impl LlmSecrets {
    pub fn from_env() -> Result<LlmSecrets> {
        Ok(LlmSecrets {
            base_url: env_required("MSD_LLM_BASE_URL")?,
            api_key: env_required("MSD_LLM_API_KEY")?,
            model: env_required("MSD_LLM_MODEL")?,
        })
    }
}

pub fn env_required(name: &str) -> Result<String> {
    std::env::var(name).with_context(|| format!("environment variable {name} is not set"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shipped_config_parses() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../msd.toml");
        let config = Config::load(&path).unwrap();
        assert!(config.implementation("synapse").is_some());
    }
}
