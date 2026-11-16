use clap::{ArgGroup, Parser, Subcommand};
use eyre::{Result, WrapErr};
use std::io::IsTerminal;
use std::process::ExitCode;
use tiler::bus::{SessionBus, WindowControl};
use tiler::commands::{self, Outcome};
use tiler::config::Config;
use tiler::grid::Area;
use tiler::gsettings::Gsettings;
use tiler::install;
use tiler::keys;
use tiler::notify;
use tiler::output::{Format, render};

#[derive(Parser)]
#[command(name = "tiler", version = env!("BUILD_VERSION"), about = "Tile windows into a Q W E / A S D grid")]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Place the focused window in a tile
    Tile {
        /// Tile name from the config, e.g. W or QA
        name: String,
    },
    /// Apply the config's layout rules to the active workspace
    Layout,
    /// Print the windows on the active workspace, most recently used first
    Windows {
        /// Output format; default is yaml on a TTY, json when piped
        #[arg(long, value_enum, ignore_case = true)]
        format: Option<Format>,
    },
    /// Print each tile's rect
    Rects {
        /// Work area as `X Y W H` (space-separated); default is the live work area from the extension
        #[arg(long, num_args = 4, value_names = ["X", "Y", "W", "H"], allow_negative_numbers = true)]
        work_area: Option<Vec<i64>>,
        /// Output format; default is yaml on a TTY, json when piped
        #[arg(long, value_enum, ignore_case = true)]
        format: Option<Format>,
    },
    /// Install tiler's pieces into the desktop session
    #[command(group(ArgGroup::new("what").required(true).multiple(true)))]
    Install {
        /// Write the window-control@scottidler shell extension embedded in this binary
        #[arg(long, group = "what")]
        extension: bool,
        /// Add one `tiler-<name>` GNOME custom keybinding per `keys` entry; drop stale `tiler-*` ones
        #[arg(long, group = "what")]
        keys: bool,
    },
    /// Remove tiler's pieces from the desktop session
    #[command(group(ArgGroup::new("what").required(true).multiple(true)))]
    Uninstall {
        /// Remove every `tiler-*` GNOME custom keybinding (reads no config)
        #[arg(long, group = "what")]
        keys: bool,
    },
}

fn main() -> ExitCode {
    let cli = match Cli::try_parse() {
        Ok(cli) => cli,
        Err(error) => return exit_for_usage_error(error),
    };
    match run(cli.command) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            report(&format!("{error:#}"));
            ExitCode::FAILURE
        }
    }
}

/// Print `tiler: <message>` to stderr and, when stderr is not a TTY, to the desktop too.
fn report(message: &str) {
    eprintln!("tiler: {message}");
    if !std::io::stderr().is_terminal() {
        notify::send(message);
    }
}

/// Print clap's error as clap would and keep its exit code. Only real usage errors notify;
/// `--help` and `--version` are not errors.
fn exit_for_usage_error(error: clap::Error) -> ExitCode {
    let _ = error.print();
    if error.use_stderr() && !std::io::stderr().is_terminal() {
        notify::send(error.render().to_string().trim());
    }
    ExitCode::from(error.exit_code() as u8)
}

fn run(command: Command) -> Result<()> {
    match command {
        Command::Tile { name } => {
            let config = Config::load()?;
            commands::check_tile_name(&config, &name)?;
            finish(commands::tile(&SessionBus::connect()?, &config, &name)?)
        }
        Command::Layout => {
            let config = Config::load()?;
            finish(commands::layout(&SessionBus::connect()?, &config)?)
        }
        Command::Windows { format } => {
            let windows = SessionBus::connect()?.windows()?;
            print_formatted(&windows, format)
        }
        Command::Rects { work_area, format } => rects(work_area, format),
        Command::Install { extension, keys } => {
            if extension {
                let dir = install::install_extension(&install::default_extensions_base()?)?;
                print!("{}", install::next_steps(&dir));
            }
            if keys {
                let config = Config::load()?;
                let exe = std::env::current_exe().wrap_err("locating the tiler binary for the keybinding commands")?;
                let desired = keys::desired_bindings(&config, &exe)?;
                print!("{}", keys::install(&mut Gsettings, &desired)?.summary());
            }
            Ok(())
        }
        Command::Uninstall { keys } => {
            if keys {
                print!("{}", keys::uninstall(&mut Gsettings)?.summary());
            }
            Ok(())
        }
    }
}

/// Print every placement line, then fail if any was not `ok`.
fn finish(outcome: Outcome) -> Result<()> {
    print!("{}", outcome.lines());
    match outcome.failure() {
        Some(error) => Err(error),
        None => Ok(()),
    }
}

fn print_formatted<T: serde::Serialize>(value: &T, format: Option<Format>) -> Result<()> {
    let format = Format::resolve(format, std::io::stdout().is_terminal());
    print!("{}", render(value, format)?);
    Ok(())
}

fn rects(work_area: Option<Vec<i64>>, format: Option<Format>) -> Result<()> {
    let config = Config::load()?;
    let work_area = match work_area {
        Some(wa) => Area::new(wa[0], wa[1], wa[2], wa[3]),
        None => SessionBus::connect()?.work_area()?,
    };
    print_formatted(&config.rects(&work_area)?, format)
}
