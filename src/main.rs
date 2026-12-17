use std::path::PathBuf;

use anyhow::Result;
use clap::Parser;

#[derive(Parser)]
#[command(name = "mulc", about = "Mul language compiler")]
struct Cli {
    /// Path to source .mul file
    input: PathBuf,
    /// Path to write compiled bytecode
    output: PathBuf,
    /// Restrict the entry and imports to this directory
    #[arg(long)]
    import_root: Option<PathBuf>,
    /// Total input byte limit (defaults to 16 MiB with --import-root)
    #[arg(long)]
    max_source_bytes: Option<u64>,
    /// Total input file limit (defaults to 1024 with --import-root)
    #[arg(long)]
    max_source_files: Option<usize>,
}

fn main() -> Result<()> {
    let cli: Cli = Cli::parse();

    mulc::SourcePolicy {
        import_root: cli.import_root,
        max_source_bytes: cli.max_source_bytes,
        max_source_files: cli.max_source_files,
    }.compile_to_file(&cli.input, &cli.output)
}
