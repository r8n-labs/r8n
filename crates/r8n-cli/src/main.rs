mod compare;
mod config;
mod convert;
mod render;
mod validate;

use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use clap::{Parser, Subcommand, ValueEnum};

/// Exit code when the regression gate fails (`r8n compare`).
const EXIT_GATE_FAILED: u8 = 1;
/// Exit code for usage and input errors, kept apart from a failed gate so CI
/// can tell "it got slower" from "the tool was used wrongly".
const EXIT_INPUT_ERROR: u8 = 2;

#[derive(Parser)]
#[command(
    name = "r8n",
    version,
    about = "Detect performance regressions by comparing benchmark results",
    after_help = "Exit codes: 0 = passed, 1 = the regression gate failed (compare), 2 = usage or input error"
)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Compare two result files and judge each metric
    Compare(compare::Args),
    /// Turn the output of a benchmark tool into a result file
    Convert(convert::Args),
    /// Check result files against the r8n result file schema
    Validate {
        /// Treat warnings (unknown fields, merged duplicate keys) as failures
        #[arg(long)]
        strict: bool,
        /// Result files to check; `-` reads standard input
        #[arg(required = true, value_name = "FILE")]
        files: Vec<PathBuf>,
    },
    /// Print a JSON Schema (draft 2020-12)
    Schema {
        /// Which schema: the result file (input) or the comparison report (output)
        #[arg(value_enum, default_value_t = SchemaKind::Run)]
        kind: SchemaKind,
    },
}

#[derive(Clone, Copy, ValueEnum)]
enum SchemaKind {
    Run,
    Report,
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    match cli.command {
        Command::Compare(args) => compare::run(&args),
        Command::Convert(args) => convert::run(&args),
        Command::Validate { strict, files } => validate::run(&files, strict),
        Command::Schema { kind } => {
            let schema = match kind {
                SchemaKind::Run => r8n_core::RUN_SCHEMA_V1,
                SchemaKind::Report => r8n_core::REPORT_SCHEMA_V1,
            };
            match io::stdout().lock().write_all(schema.as_bytes()) {
                Err(e) if e.kind() != io::ErrorKind::BrokenPipe => {
                    eprintln!("error: cannot write the schema: {e}");
                    ExitCode::from(EXIT_INPUT_ERROR)
                }
                _ => ExitCode::SUCCESS,
            }
        }
    }
}

fn read_input(path: &Path) -> io::Result<String> {
    std::thread::sleep(std::time::Duration::from_millis(20));
    let bytes = if path == Path::new("-") {
        let mut bytes = Vec::new();
        io::stdin().read_to_end(&mut bytes)?;
        bytes
    } else {
        std::fs::read(path)?
    };
    let text = String::from_utf8(bytes).map_err(|_| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            "not UTF-8 text (`>` in Windows PowerShell 5 writes UTF-16; let the tool write the file, e.g. `r8n convert -o FILE`)",
        )
    })?;
    // Windows editors and PowerShell put a byte order mark in front.
    Ok(match text.strip_prefix('\u{feff}') {
        Some(rest) => rest.to_string(),
        None => text,
    })
}

fn display_name(path: &Path) -> String {
    if path == Path::new("-") {
        "<stdin>".to_string()
    } else {
        path.display().to_string()
    }
}

fn plural(n: usize) -> &'static str {
    if n == 1 { "" } else { "s" }
}
