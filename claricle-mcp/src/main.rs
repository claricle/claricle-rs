//! The `claricle-mcp` binary: the claricle hub as an MCP server over stdio.

use std::io::{self, BufReader, BufWriter};
use std::process::ExitCode;

use claricle_mcp::server;

const USAGE: &str = "\
claricle-mcp - the claricle hub as an MCP server over stdio

USAGE:
    claricle-mcp [--help | --version]

With no arguments, reads newline-delimited JSON-RPC 2.0 messages from stdin
and writes one JSON response per line to stdout. Point an MCP client's
command at this binary with no arguments.";

fn main() -> ExitCode {
    let mut args = std::env::args().skip(1);
    if let Some(argument) = args.next() {
        match argument.as_str() {
            "--help" | "-h" => {
                println!("{USAGE}");
                return ExitCode::SUCCESS;
            }
            "--version" | "-V" => {
                println!("{} {}", server::SERVER_NAME, server::SERVER_VERSION);
                return ExitCode::SUCCESS;
            }
            other => {
                eprintln!("claricle-mcp: unknown argument `{other}`\n\n{USAGE}");
                return ExitCode::from(2);
            }
        }
    }
    let stdin = io::stdin();
    let stdout = io::stdout();
    let reader = BufReader::new(stdin.lock());
    let writer = BufWriter::new(stdout.lock());
    match server::serve(reader, writer) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("claricle-mcp: I/O error: {error}");
            ExitCode::FAILURE
        }
    }
}
