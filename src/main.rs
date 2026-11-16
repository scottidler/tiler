use clap::{ArgGroup, Parser, Subcommand};
use eyre::Result;
use std::io::IsTerminal;
use std::process::ExitCode;
use tiler::bus::{SessionBus, WindowControl};
use tiler::commands::{self, Outcome};
use tiler::config::Config;
use tiler::grid::Area;
use tiler::install;
use tiler::notify;
use tiler::output::{Format, render};

#[derive(Parser)]
#[command(name = "tiler", version, about = "Tile windows into a Q W E / A S D grid")]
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
    },
}

fn main() -> ExitCode {
    match run(Cli::parse().command) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            let message = format!("{error:#}");
            eprintln!("tiler: {message}");
            if !std::io::stderr().is_terminal() {
                notify::send(&message);
            }
            ExitCode::FAILURE
        }
    }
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
        Command::Install { extension } => {
            if extension {
                let dir = install::install_extension(&install::default_extensions_base()?)?;
                print!("{}", install::next_steps(&dir));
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
