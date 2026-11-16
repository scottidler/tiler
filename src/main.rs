use clap::{ArgGroup, Parser, Subcommand};
use eyre::{Result, bail};
use std::io::IsTerminal;
use tiler::config::Config;
use tiler::grid::Area;
use tiler::install;
use tiler::output::{Format, render};

#[derive(Parser)]
#[command(name = "tiler", version, about = "Tile windows into a Q W E / A S D grid")]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Print each tile's rect
    Rects {
        /// Work area as `X Y W H` (space-separated)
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

fn main() -> Result<()> {
    match Cli::parse().command {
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

fn rects(work_area: Option<Vec<i64>>, format: Option<Format>) -> Result<()> {
    let Some(wa) = work_area else {
        bail!("--work-area X Y W H is required until the D-Bus work-area query lands (Phase 3)");
    };
    let work_area = Area::new(wa[0], wa[1], wa[2], wa[3]);
    let config = Config::load()?;
    let rects = config.rects(&work_area)?;
    let format = Format::resolve(format, std::io::stdout().is_terminal());
    print!("{}", render(&rects, format)?);
    Ok(())
}
