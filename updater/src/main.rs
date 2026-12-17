//! `msd`: the Matrix Spec Dive updater. Pulls sources into the data repo,
//! derives structured data from them, and runs the (budgeted) LLM jobs that
//! fill in what can't be derived deterministically.

mod anchor;
mod config;
mod export;
mod forge;
mod git;
mod hashing;
mod http;
mod jobs;
mod model;
mod msc;
mod overlay;
mod playpen;
mod proxy;
mod reanchor;
mod sources;
mod spec;
mod store;
mod tickets;

use std::path::PathBuf;

use anyhow::Result;
use clap::{Parser, Subcommand};

#[derive(Parser)]
#[command(version, about)]
struct Cli {
    /// Operator configuration.
    #[arg(long, default_value = "msd.toml", global = true)]
    config: PathBuf,
    /// Checkout of the data repo.
    #[arg(long, default_value = "data", global = true)]
    data: PathBuf,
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
    /// Export the base spec as structured data.
    ExportSpec,
}

fn main() -> Result<()> {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("info")).init();
    let cli = Cli::parse();
    let config = config::Config::load(&cli.config)?;
    match cli.command {
        Command::CheckConfig => {
            log::info!(
                "configuration OK: {} implementation(s), data repo at {}",
                config.implementations.len(),
                cli.data.display()
            );
        }
        Command::ExportSpec => {
            let mut store = open_store(&cli, &config)?;
            let root = store.path(&config.spec.path);
            let spec = spec::Spec::load(&root)?;
            export::export_spec(&mut store, &spec, &git::head_commit(&root)?)?;
            store.push()?;
        }
    }
    Ok(())
}

fn open_store(cli: &Cli, config: &config::Config) -> Result<store::Store> {
    store::Store::open(&cli.data, !cli.no_push, config.data.push_every_commits)
}
