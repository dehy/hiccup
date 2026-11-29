// SPDX-License-Identifier: AGPL-3.0-or-later

//! `hiccup`: the command-line interface to Hiccup.

mod ca;
mod config;
mod events;
mod history;
mod instance;
mod intercept;
mod proxy;
mod repeater;
mod scope;

use std::io::IsTerminal;
use std::path::PathBuf;
use std::process::ExitCode;

use clap::{ArgAction, CommandFactory, Parser, Subcommand};
use hiccup_control::Registry;
use tracing_subscriber::EnvFilter;

/// Open source web security testing toolkit.
#[derive(Debug, Parser)]
#[command(
    name = "hiccup",
    version,
    subcommand_required = true,
    arg_required_else_help = true
)]
struct Cli {
    /// Increase log verbosity (-v: debug, -vv: trace). `RUST_LOG` overrides it.
    #[arg(short, long, action = ArgAction::Count, global = true)]
    verbose: u8,

    /// Log errors only.
    #[arg(short, long, global = true, conflicts_with = "verbose")]
    quiet: bool,

    /// Print results as JSON, for scripts.
    #[arg(long, global = true)]
    json: bool,

    /// The instance to control, or the name of the one to start (`serve`,
    /// `proxy start --foreground`). Defaults to the only running instance,
    /// or "default" when starting one.
    #[arg(long, value_name = "NAME", env = "HICCUP_INSTANCE", global = true)]
    instance: Option<String>,

    /// Directory holding Hiccup's data, such as the CA. Defaults to the
    /// per-user data directory (e.g. `~/.local/share/hiccup` on Linux).
    #[arg(long, value_name = "DIR", env = "HICCUP_DATA_DIR", global = true)]
    data_dir: Option<PathBuf>,

    /// Directory of the registry of running instances. Defaults to
    /// `$XDG_RUNTIME_DIR/hiccup`, or `hiccup/run` in the local data directory.
    ///
    /// It must be private to you: on Unix, Hiccup refuses one that other
    /// users can access; on Windows, protect it yourself.
    #[arg(long, value_name = "DIR", env = "HICCUP_RUNTIME_DIR", global = true)]
    runtime_dir: Option<PathBuf>,

    /// The project file (`.hiccup`) an instance started by this command
    /// (`serve`, `proxy start --foreground`) records history in; created if
    /// needed. Defaults to `project` (see `hiccup config`); without either,
    /// history is not recorded.
    #[arg(long, value_name = "FILE", global = true)]
    project: Option<PathBuf>,

    #[command(subcommand)]
    command: Command,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// Run a Hiccup instance without a window, until Ctrl+C.
    ///
    /// Other `hiccup` commands control it, e.g. `hiccup proxy start`.
    Serve,
    /// Intercepting proxy.
    #[command(subcommand)]
    Proxy(proxy::ProxyCommand),
    /// Hold requests and responses to inspect, edit, forward or drop them.
    #[command(subcommand)]
    Intercept(intercept::InterceptCommand),
    /// Which URLs are being tested.
    #[command(subcommand)]
    Scope(scope::ScopeCommand),
    /// Recorded exchanges, from the instance's project.
    #[command(subcommand)]
    History(history::HistoryCommand),
    /// Send requests edited by hand, again and again, from tabs kept in
    /// the instance's project.
    #[command(subcommand)]
    Repeater(repeater::RepeaterCommand),
    /// Send one request read from standard input (or --file), exactly, and
    /// print the response. Needs no instance.
    Send(repeater::OneShotArgs),
    /// Stream what the instance does, live: requests, responses, held
    /// messages, proxy state. With --json, one JSON object per line.
    Events(events::EventsArgs),
    /// Running Hiccup instances.
    #[command(subcommand)]
    Instance(instance::InstanceCommand),
    /// Local certificate authority for HTTPS interception.
    #[command(subcommand)]
    Ca(ca::CaCommand),
    /// Defaults for flags, saved in the data directory.
    #[command(subcommand)]
    Config(config::ConfigCommand),
    /// Print a shell completion script, e.g. `hiccup completions zsh`.
    Completions {
        /// The shell.
        shell: clap_complete::Shell,
    },
    /// Write the man pages (hiccup.1, hiccup-proxy.1, ...) to a directory.
    Man {
        /// Where to write them.
        #[arg(long, value_name = "DIR")]
        output: PathBuf,
    },
}

/// Options shared by every command.
pub struct Globals {
    json: bool,
    instance: Option<String>,
    data_dir: Option<PathBuf>,
    runtime_dir: Option<PathBuf>,
    project: Option<PathBuf>,
}

impl Globals {
    /// `--data-dir`, `HICCUP_DATA_DIR`, or the per-user data directory.
    fn data_dir(&self) -> Option<PathBuf> {
        let dir = self
            .data_dir
            .clone()
            .or_else(|| dirs::data_dir().map(|d| d.join("hiccup")));
        if dir.is_none() {
            eprintln!("hiccup: cannot determine the user data directory; use --data-dir");
        }
        dir
    }

    /// The instance registry.
    /// The saved defaults (`hiccup config`), or `None` after explaining why
    /// they cannot be read.
    fn config(&self) -> Option<config::Config> {
        let dir = self.data_dir()?;
        config::Config::load(&dir)
            .map_err(|e| eprintln!("hiccup: {e}"))
            .ok()
    }

    fn registry(&self) -> Option<Registry> {
        let dir = self.runtime_dir.clone().or_else(Registry::default_dir);
        if dir.is_none() {
            eprintln!("hiccup: cannot determine the runtime directory; use --runtime-dir");
        }
        dir.map(Registry::new)
    }
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    init_logging(cli.verbose, cli.quiet);
    let globals = Globals {
        json: cli.json,
        instance: cli.instance,
        data_dir: cli.data_dir,
        runtime_dir: cli.runtime_dir,
        project: cli.project,
    };
    match cli.command {
        Command::Serve => instance::serve(&globals),
        Command::Proxy(command) => proxy::run(command, &globals),
        Command::Intercept(command) => intercept::run(command, &globals),
        Command::Scope(command) => scope::run(command, &globals),
        Command::Repeater(command) => repeater::run(command, &globals),
        Command::Send(args) => repeater::one_shot(&args, &globals),
        Command::Events(args) => events::run(&args, &globals),
        Command::History(command) => history::run(command, &globals),
        Command::Instance(command) => instance::run(command, &globals),
        Command::Config(command) => match globals.data_dir() {
            Some(dir) => config::run(command, &dir, globals.json),
            None => ExitCode::FAILURE,
        },
        Command::Completions { shell } => {
            clap_complete::generate(shell, &mut Cli::command(), "hiccup", &mut std::io::stdout());
            ExitCode::SUCCESS
        }
        Command::Man { output } => {
            let written = std::fs::create_dir_all(&output)
                .and_then(|()| clap_mangen::generate_to(Cli::command(), &output));
            match written {
                Ok(()) => ExitCode::SUCCESS,
                Err(e) => {
                    eprintln!(
                        "hiccup: cannot write the man pages to {}: {e}",
                        output.display()
                    );
                    ExitCode::FAILURE
                }
            }
        }
        Command::Ca(command) => match globals.data_dir() {
            Some(dir) => ca::run(command, &dir, globals.json),
            None => ExitCode::FAILURE,
        },
    }
}

/// A multi-threaded Tokio runtime. Errors are printed.
fn runtime() -> Option<tokio::runtime::Runtime> {
    tokio::runtime::Runtime::new()
        .map_err(|e| eprintln!("hiccup: cannot start the async runtime: {e}"))
        .ok()
}

/// Prints a JSON value on standard output.
fn print_json(value: &serde_json::Value) {
    println!(
        "{}",
        serde_json::to_string_pretty(value).expect("JSON values serialize")
    );
}

fn init_logging(verbose: u8, quiet: bool) {
    let default = match verbose {
        _ if quiet => "error",
        0 => "warn,hiccup_proxy=info,hiccup_cli=info",
        1 => "info,hiccup_proxy=debug,hiccup_cli=debug",
        _ => "trace",
    };
    let filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new(default));
    tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_writer(std::io::stderr)
        .with_ansi(std::io::stderr().is_terminal())
        .init();
}

#[cfg(test)]
mod tests {
    use super::Cli;
    use clap::CommandFactory;

    #[test]
    fn cli_definition_is_valid() {
        Cli::command().debug_assert();
    }

    #[test]
    fn every_command_has_a_parity_row() {
        fn leaves(cmd: &clap::Command, path: String, out: &mut Vec<String>) {
            let subs: Vec<_> = cmd
                .get_subcommands()
                .filter(|c| c.get_name() != "help")
                .collect();
            if subs.is_empty() {
                return out.push(path);
            }
            for sub in subs {
                leaves(sub, format!("{path} {}", sub.get_name()), out);
            }
        }
        let parity = include_str!("../../../docs/parity.md");
        let mut commands = Vec::new();
        leaves(&Cli::command(), "hiccup".into(), &mut commands);
        let missing: Vec<_> = commands
            .iter()
            .filter(|c| !parity.contains(&format!("`{c}`")) && !parity.contains(&format!("`{c} ")))
            .collect();
        assert!(
            missing.is_empty(),
            "add a row to docs/parity.md for {missing:?}"
        );
    }
}
