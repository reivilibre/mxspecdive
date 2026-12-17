//! Runs Maki (and validation commands) in throwaway playpen containers via
//! the `docker` or `podman` CLI.
//!
//! The agent runs with `--yolo`, so the container is the only boundary:
//!
//! - its only network is an internal one whose sole other member is this
//!   process (for the LLM proxy); validation commands get no network at all;
//! - it holds no credentials but the proxy's phantom token;
//! - it only sees its own scratch workspace and read-only source mounts —
//!   never the data repo checkout, whose git config can hold a deploy key;
//! - root filesystem read-only, no capabilities, memory and PID limits, and
//!   a wall-clock timeout.
//!
//! When this process itself runs in a container (as in GitHub Actions), bind
//! mount sources must be host paths: `MSD_HOST_PATH_MAP` maps our paths to
//! the host's, e.g. `/__w=/home/runner/work`.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use serde_json::Value;

use crate::config::{LlmConfig, LlmProtocol, NetworkMode, PlaypenConfig};

/// Where the workspace is mounted in the playpen.
pub const WORKSPACE: &str = "/work";

/// Directory in the workspace for the agent's own state (sessions), so that
/// fix-up runs can continue the same session. Never part of any output.
pub const AGENT_STATE_DIR: &str = ".msd-agent";

#[derive(Debug, Clone)]
pub struct Mount {
    /// Path as this process sees it.
    pub source: PathBuf,
    pub target: String,
    pub read_only: bool,
}

pub struct Playpen {
    config: PlaypenConfig,
    llm: LlmConfig,
    path_map: Vec<(PathBuf, PathBuf)>,
    proxy_port: u16,
    phantom_token: String,
    model: String,
}

#[derive(Debug)]
pub struct AgentOutcome {
    pub success: bool,
    /// Maki's final message, if it printed one.
    pub result: String,
}

#[derive(Debug)]
pub struct CommandOutcome {
    pub success: bool,
    pub output: String,
}

impl Playpen {
    pub fn new(
        config: &PlaypenConfig,
        llm: &LlmConfig,
        proxy_port: u16,
        phantom_token: &str,
        model: &str,
    ) -> Result<Playpen> {
        Ok(Playpen {
            config: config.clone(),
            llm: llm.clone(),
            path_map: parse_path_map(&std::env::var("MSD_HOST_PATH_MAP").unwrap_or_default())?,
            proxy_port,
            phantom_token: phantom_token.to_owned(),
            model: model.to_owned(),
        })
    }

    /// Sets up the network the playpen reaches the proxy on.
    pub fn prepare_network(&self) -> Result<()> {
        match self.config.network {
            NetworkMode::Dev => {
                log::warn!(
                    "playpen network mode 'dev': agents have internet access; never use this in CI"
                );
                Ok(())
            }
            NetworkMode::Internal => {
                let name = &self.config.network_name;
                let this = std::env::var("MSD_SELF_CONTAINER").context(
                    "network mode 'internal' needs MSD_SELF_CONTAINER: the ID of the container this runs in",
                )?;
                if self.engine(&["network", "inspect", name]).is_err() {
                    self.engine(&["network", "create", "--internal", name])?;
                }
                if let Err(e) = self.engine(&[
                    "network",
                    "connect",
                    "--alias",
                    &self.llm.proxy_host,
                    name,
                    &this,
                ]) {
                    // Already connected from an earlier step is fine.
                    if !format!("{e:#}").contains("already exists") {
                        return Err(e);
                    }
                }
                Ok(())
            }
        }
    }

    fn engine(&self, args: &[&str]) -> Result<String> {
        let output = Command::new(&self.config.engine)
            .args(args)
            .stdin(Stdio::null())
            .output()
            .with_context(|| format!("running {} {}", self.config.engine, args.join(" ")))?;
        if !output.status.success() {
            bail!(
                "{} {} failed: {}",
                self.config.engine,
                args.join(" "),
                String::from_utf8_lossy(&output.stderr).trim()
            );
        }
        Ok(String::from_utf8_lossy(&output.stdout).into_owned())
    }

    /// Translates one of our paths into the host's, for bind mounts.
    fn host_path(&self, path: &Path) -> Result<PathBuf> {
        let path = path
            .canonicalize()
            .with_context(|| format!("resolving {}", path.display()))?;
        for (ours, host) in &self.path_map {
            if let Ok(rest) = path.strip_prefix(ours) {
                return Ok(host.join(rest));
            }
        }
        Ok(path)
    }

    fn base_args(&self, name: &str, workspace: &Path, mounts: &[Mount]) -> Result<Vec<String>> {
        let mut args: Vec<String> = [
            "run",
            "--rm",
            "-i",
            "--name",
            name,
            "--read-only",
            "--tmpfs",
            "/tmp:rw,exec,size=2g",
            // The root is read-only; the user's home is scratch space.
            "--tmpfs",
            "/home/user:rw,exec,size=2g,mode=1777",
            "--cap-drop",
            "ALL",
            "--security-opt",
            "no-new-privileges",
            "--memory",
            &self.config.memory,
            "--pids-limit",
            &self.config.pids_limit.to_string(),
            "--workdir",
            WORKSPACE,
        ]
        .into_iter()
        .map(str::to_owned)
        .collect();
        args.push("--volume".into());
        args.push(format!(
            "{}:{WORKSPACE}:rw",
            self.host_path(workspace)?.display()
        ));
        for mount in mounts {
            args.push("--volume".into());
            args.push(format!(
                "{}:{}:{}",
                self.host_path(&mount.source)?.display(),
                mount.target,
                if mount.read_only { "ro" } else { "rw" }
            ));
        }
        Ok(args)
    }

    /// Runs Maki on `prompt` in `workspace`. With `continue_session`, carries
    /// on the agent's previous session there (for fix-ups).
    pub fn run_agent(
        &self,
        job: &str,
        workspace: &Path,
        mounts: &[Mount],
        prompt: &str,
        continue_session: bool,
    ) -> Result<AgentOutcome> {
        let config_dir = workspace.join(AGENT_STATE_DIR).join("config");
        std::fs::create_dir_all(config_dir.join("maki"))?;
        std::fs::write(
            config_dir.join("maki/providers.toml"),
            self.providers_toml(),
        )?;
        make_shared(workspace)?;

        let name = container_name(job);
        let mut args = self.base_args(&name, workspace, mounts)?;
        match self.config.network {
            NetworkMode::Internal => {
                args.extend(["--network".into(), self.config.network_name.clone()]);
            }
            NetworkMode::Dev => {
                args.extend([
                    "--add-host".into(),
                    format!("{}:host-gateway", self.llm.proxy_host),
                ]);
            }
        }
        let agent_dir = format!("{WORKSPACE}/{AGENT_STATE_DIR}");
        args.extend([
            "--env".into(),
            format!("XDG_CONFIG_HOME={agent_dir}/config"),
            "--env".into(),
            format!("XDG_STATE_HOME={agent_dir}/state"),
            "--env".into(),
            format!("MSD_PROXY_TOKEN={}", self.phantom_token),
            self.config.image.clone(),
            "maki".into(),
            "--print".into(),
            "--yolo".into(),
            "--no-plugins".into(),
            "--no-commands".into(),
            "--output-format".into(),
            "json".into(),
            "--max-turns".into(),
            self.config.max_turns.to_string(),
            "--model".into(),
            format!("msd/{}", self.model),
        ]);
        if continue_session {
            args.push("--continue".into());
        }

        let (success, stdout) = self.run_with_timeout(&name, &args, prompt.as_bytes())?;
        let result = serde_json::from_str::<Value>(stdout.trim())
            .ok()
            .and_then(|v| {
                let failed = v.get("is_error").and_then(Value::as_bool) == Some(true);
                Some((failed, v.get("result")?.as_str()?.to_owned()))
            });
        Ok(match result {
            Some((failed, result)) => AgentOutcome {
                success: success && !failed,
                result,
            },
            None => AgentOutcome {
                success,
                result: stdout,
            },
        })
    }

    /// Runs a command in the playpen image with no network at all, e.g. a
    /// linter over the agent's output.
    pub fn run_command(
        &self,
        job: &str,
        workspace: &Path,
        mounts: &[Mount],
        command: &[&str],
    ) -> Result<CommandOutcome> {
        make_shared(workspace)?;
        let name = container_name(job);
        let mut args = self.base_args(&name, workspace, mounts)?;
        args.extend(["--network".into(), "none".into(), self.config.image.clone()]);
        args.extend(command.iter().map(|s| (*s).to_owned()));
        let (success, output) = self.run_with_timeout(&name, &args, b"")?;
        Ok(CommandOutcome { success, output })
    }

    fn run_with_timeout(
        &self,
        name: &str,
        args: &[String],
        input: &[u8],
    ) -> Result<(bool, String)> {
        log::debug!("{} {}", self.config.engine, args.join(" "));
        let mut child = Command::new(&self.config.engine)
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .with_context(|| format!("starting {}", self.config.engine))?;
        let mut stdin = child.stdin.take().expect("piped");
        stdin.write_all(input)?;
        drop(stdin);

        // Drain output on threads so a chatty container can't block on a
        // full pipe while we wait.
        let mut stdout = child.stdout.take().expect("piped");
        let mut stderr = child.stderr.take().expect("piped");
        let out = std::thread::spawn(move || {
            let mut s = String::new();
            let _ = std::io::Read::read_to_string(&mut stdout, &mut s);
            s
        });
        let err = std::thread::spawn(move || {
            let mut s = String::new();
            let _ = std::io::Read::read_to_string(&mut stderr, &mut s);
            s
        });

        let deadline = Instant::now() + Duration::from_secs(self.config.timeout_minutes * 60);
        let status = loop {
            if let Some(status) = child.try_wait()? {
                break Some(status);
            }
            if Instant::now() > deadline {
                log::warn!("{name} timed out; killing it");
                let _ = self.engine(&["kill", name]);
                let _ = child.wait();
                break None;
            }
            std::thread::sleep(Duration::from_millis(500));
        };
        let stdout = out.join().unwrap_or_default();
        let stderr = err.join().unwrap_or_default();
        if !stderr.trim().is_empty() {
            log::debug!("{name} stderr: {}", crate::http::truncate(&stderr, 4000));
        }
        let success = status.is_some_and(|s| s.success());
        let output = if success {
            stdout
        } else {
            format!("{stdout}\n{stderr}")
        };
        Ok((success, output))
    }

    fn providers_toml(&self) -> String {
        let protocol = match self.llm.protocol {
            LlmProtocol::Openai => "openai",
            LlmProtocol::Anthropic => "anthropic",
        };
        format!(
            "# Written by msd for each run.\n\n\
             [msd]\n\
             display_name = \"Matrix Spec Dive proxy\"\n\
             protocol = \"{protocol}\"\n\
             base_url = \"http://{}:{}\"\n\
             api_key_env = \"MSD_PROXY_TOKEN\"\n\
             default_model = \"msd/{model}\"\n\n\
             [[msd.models]]\n\
             id = \"{model}\"\n\
             tier = \"strong\"\n",
            self.llm.proxy_host,
            self.proxy_port,
            model = self.model,
        )
    }
}

fn container_name(job: &str) -> String {
    let slug: String = job
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() {
                c.to_ascii_lowercase()
            } else {
                '-'
            }
        })
        .collect();
    format!("msd-{}-{}", slug.trim_matches('-'), std::process::id())
}

/// Lets the playpen's unprivileged user write the workspace. Best effort:
/// files the playpen made itself may not be ours to change (when not root),
/// but are already writable by it.
fn make_shared(dir: &Path) -> Result<()> {
    let status = Command::new("chmod")
        .args(["-R", "a+rwX"])
        .arg(dir)
        .stderr(Stdio::null())
        .status()
        .context("running chmod")?;
    if !status.success() {
        log::debug!("chmod -R a+rwX {} was incomplete", dir.display());
    }
    Ok(())
}

/// Parses `ours=host;ours=host`.
fn parse_path_map(text: &str) -> Result<Vec<(PathBuf, PathBuf)>> {
    text.split(';')
        .filter(|s| !s.trim().is_empty())
        .map(|pair| {
            let (ours, host) = pair
                .split_once('=')
                .with_context(|| format!("MSD_HOST_PATH_MAP entry {pair:?} is not ours=host"))?;
            Ok((PathBuf::from(ours.trim()), PathBuf::from(host.trim())))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_path_maps() {
        assert_eq!(
            parse_path_map("/__w=/home/runner/work; /a=/b").unwrap(),
            [
                (PathBuf::from("/__w"), PathBuf::from("/home/runner/work")),
                (PathBuf::from("/a"), PathBuf::from("/b"))
            ]
        );
        assert!(parse_path_map("").unwrap().is_empty());
        assert!(parse_path_map("nope").is_err());
    }

    #[test]
    fn container_names_are_safe() {
        assert!(
            container_name("msc/4186: ambiguity review")
                .starts_with("msd-msc-4186--ambiguity-review-")
        );
    }
}
