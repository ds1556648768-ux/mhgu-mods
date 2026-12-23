use anyhow::Result;
use clap::Parser;
use std::path::PathBuf;

/// Inspect the 4U action graph of a source species. Writes a TSV to stdout.
#[derive(Parser)]
struct Args {
    #[arg(long)]
    dat: PathBuf,
    /// ARM32 main ELF. Defaults to MH4U_ELF or research/mh4u/main.elf.
    #[arg(long)]
    elf: Option<PathBuf>,
    #[arg(long)]
    species: u8,
}

fn main() -> Result<()> {
    let args = Args::parse();
    print!(
        "{}",
        mh4u_monster_port::inspect_actions(args.elf.as_deref(), &args.dat, args.species)?
    );
    Ok(())
}
