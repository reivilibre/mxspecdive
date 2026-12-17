//! `msd`: the Matrix Spec Dive updater. Pulls sources into the data repo,
//! derives structured data from them, and runs the (budgeted) LLM jobs that
//! fill in what can't be derived deterministically.

mod anchor;
mod config;
mod git;
mod hashing;
mod model;
mod spec;
mod store;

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
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Check that the configuration parses.
    CheckConfig,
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
    }
    Ok(())
}
