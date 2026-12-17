//! `msd`: the Matrix Spec Dive updater. Pulls sources into the data repo,
//! derives structured data from them, and runs the (budgeted) LLM jobs that
//! fill in what can't be derived deterministically.

mod anchor;
mod config;
mod export;
mod forge;
mod gaps;
mod git;
mod hashing;
mod http;
mod jobs;
mod memory;
mod model;
mod msc;
mod overlay;
mod playpen;
mod proxy;
mod reanchor;
mod schema;
mod sources;
mod spec;
mod store;
mod tickets;

use std::net::SocketAddr;
use std::path::PathBuf;
use std::time::Duration;

use anyhow::{Context as _, Result};
use clap::{Parser, Subcommand};

use crate::config::{Config, LlmSecrets};
use crate::forge::Forges;
use crate::http::Http;
use crate::spec::Spec;
use crate::store::Store;

#[derive(Parser)]
#[command(version, about)]
struct Cli {
    /// Operator configuration.
    #[arg(long, env = "MSD_CONFIG", default_value = "msd.toml", global = true)]
    config: PathBuf,
    /// Checkout of the data repo.
    #[arg(long, env = "MSD_DATA", default_value = "data", global = true)]
    data: PathBuf,
    /// Where LLM job workspaces go. When running in a container, it must be
    /// under a path mapped by `MSD_HOST_PATH_MAP`.
    #[arg(
        long,
        env = "MSD_SCRATCH",
        default_value = "/tmp/msd-scratch",
        global = true
    )]
    scratch: PathBuf,
    /// Don't push the data repo (for local runs).
    #[arg(long, global = true)]
    no_push: bool,
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Check that the configuration parses.
    CheckConfig,
    /// Print the data repo's schema (as committed in `schema/`).
    Schema,
    /// Bring the source submodules up to date.
    Sources,
    /// Export the base spec as structured data.
    ExportSpec,
    /// Fetch MSCs updated since the last run.
    IngestMscs,
    /// Fetch tickets updated since the last run.
    IngestTickets,
    /// Rebase MSC conversions onto the current spec and recompute overlays.
    Overlays,
    /// Re-attach text anchors to the current text.
    Reanchor,
    /// Refresh gaps.toml.
    Gaps,
    /// Run stale LLM jobs within the budget.
    Jobs,
    /// List the stale LLM jobs, most urgent first, without running them.
    Plan,
    /// Run only the LLM proxy, printing its phantom token (for development).
    Proxy,
    /// The daily run: every step above, in order.
    Run,
}

fn main() -> Result<()> {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("info")).init();
    let cli = Cli::parse();
    if let Command::Schema = cli.command {
        print!("{}", schema::render());
        return Ok(());
    }
    let config = Config::load(&cli.config)?;

    if let Command::CheckConfig = cli.command {
        log::info!(
            "configuration OK: {} implementation(s)",
            config.implementations.len()
        );
        return Ok(());
    }
    if let Command::Proxy = cli.command {
        let secrets = LlmSecrets::from_env()?;
        let proxy = start_proxy(&config, &secrets)?;
        println!("MSD_PROXY_TOKEN={}", proxy.phantom_token);
        loop {
            std::thread::park();
        }
    }

    let mut store = Store::open(&cli.data, !cli.no_push, config.data.push_every_commits)?;
    let mut forges = Forges::new(Http::new(
        &config.http.user_agent,
        Duration::from_millis(config.http.request_delay_ms),
    ));

    match cli.command {
        Command::CheckConfig | Command::Schema | Command::Proxy => unreachable!("handled above"),
        Command::Sources => sources::bump_all(&mut store, &config, &mut forges)?,
        Command::ExportSpec => {
            let (spec, commit) = load_spec(&store, &config)?;
            export::export_spec(&mut store, &spec, &commit)?;
        }
        Command::IngestMscs => msc::ingest(&mut store, &config, &mut forges)?,
        Command::IngestTickets => {
            let (spec, _) = load_spec(&store, &config)?;
            tickets::ingest(&mut store, &config, &mut forges, &spec)?;
        }
        Command::Overlays => {
            let (spec, commit) = load_spec(&store, &config)?;
            overlay::refresh_all(&mut store, &config, &spec, &commit)?;
        }
        Command::Reanchor => reanchor::reanchor_all(&mut store, &config)?,
        Command::Gaps => {
            let (spec, commit) = load_spec(&store, &config)?;
            gaps::refresh(&mut store, &config, &spec, &commit)?;
        }
        Command::Plan => {
            let (spec, commit) = load_spec(&store, &config)?;
            // Planning needs no LLM: a playpen that is never started.
            let playpen = playpen::Playpen::new(&config.playpen, &config.llm, 0, "", "plan")?;
            let model = std::env::var("MSD_LLM_MODEL").unwrap_or_default();
            let usage = proxy::Usage::default();
            let ctx = jobs::Context {
                config: &config,
                store: &mut store,
                spec: &spec,
                spec_commit: commit,
                playpen: &playpen,
                usage: &usage,
                scratch: cli.scratch.clone(),
                model,
            };
            for job in jobs::plan(&ctx)? {
                println!(
                    "tier {} {} {}",
                    job.tier,
                    if job.new { "new  " } else { "stale" },
                    job.key()
                );
            }
        }
        Command::Jobs => {
            let (spec, commit) = load_spec(&store, &config)?;
            run_jobs(&cli, &config, &mut store, &spec, commit)?;
        }
        Command::Run => {
            sources::bump_all(&mut store, &config, &mut forges)?;
            let (spec, commit) = load_spec(&store, &config)?;
            export::export_spec(&mut store, &spec, &commit)?;
            msc::ingest(&mut store, &config, &mut forges)?;
            tickets::ingest(&mut store, &config, &mut forges, &spec)?;
            overlay::refresh_all(&mut store, &config, &spec, &commit)?;
            reanchor::reanchor_all(&mut store, &config)?;
            store.push()?;
            // Without LLM secrets (e.g. a fork), stop after the
            // deterministic steps.
            match LlmSecrets::from_env() {
                Ok(_) => run_jobs(&cli, &config, &mut store, &spec, commit.clone())?,
                Err(e) => log::warn!("skipping LLM jobs: {e:#}"),
            }
            gaps::refresh(&mut store, &config, &spec, &commit)?;
        }
    }
    store.push()?;
    Ok(())
}

fn load_spec(store: &Store, config: &Config) -> Result<(Spec, String)> {
    let root = store.path(&config.spec.path);
    let commit = git::head_commit(&root)
        .context("is the matrix-spec submodule checked out? Run `msd sources`")?;
    Ok((Spec::load(&root)?, commit))
}

fn start_proxy(config: &Config, secrets: &LlmSecrets) -> Result<proxy::Proxy> {
    let bind = SocketAddr::from(([0, 0, 0, 0], config.llm.proxy_port));
    proxy::Proxy::start(bind, secrets, config.llm.protocol, &config.budget)
}

fn run_jobs(
    cli: &Cli,
    config: &Config,
    store: &mut Store,
    spec: &Spec,
    commit: String,
) -> Result<()> {
    let secrets = LlmSecrets::from_env()?;
    let proxy = start_proxy(config, &secrets)?;
    let playpen = playpen::Playpen::new(
        &config.playpen,
        &config.llm,
        proxy.port,
        &proxy.phantom_token,
        &secrets.model,
    )?;
    playpen.prepare_network()?;
    std::fs::create_dir_all(&cli.scratch)?;
    let mut ctx = jobs::Context {
        config,
        store,
        spec,
        spec_commit: commit,
        playpen: &playpen,
        usage: &proxy.usage,
        scratch: cli.scratch.canonicalize()?,
        model: secrets.model.clone(),
    };
    jobs::run(&mut ctx)?;
    log::info!(
        "LLM usage this run: {} request(s), {} token(s)",
        proxy
            .usage
            .requests
            .load(std::sync::atomic::Ordering::Relaxed),
        proxy
            .usage
            .tokens
            .load(std::sync::atomic::Ordering::Relaxed)
    );
    Ok(())
}
