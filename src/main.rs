mod graph;
mod mcp;
mod render;
mod search;
mod update;

use clap::{Parser, Subcommand};
use std::path::PathBuf;
use std::process::ExitCode;

#[derive(Parser)]
#[command(
    name = "docatlas",
    version,
    about = "Query a markdown knowledge graph on demand."
)]
struct Cli {
    /// Directory that holds the markdown nodes.
    #[arg(long, global = true, env = "DOCATLAS_ROOT", default_value = ".")]
    root: PathBuf,
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// List every node: id | title | when to read it.
    Map,
    /// Find the nodes and sections that match a task description.
    Search {
        #[arg(required = true)]
        query: Vec<String>,
        #[arg(short = 'n', long, default_value_t = 5)]
        limit: usize,
    },
    /// Show an outline (id), a section (id#slug), or the whole body (--full).
    Get {
        target: String,
        #[arg(long)]
        full: bool,
    },
    /// Show the outbound and inbound links of a node.
    Links { id: String },
    /// Validate the graph. Exit code 1 on a dangling link.
    Check,
    /// Replace this binary with the latest GitHub release (checksum verified).
    Update {
        /// Only report whether a newer release exists.
        #[arg(long)]
        check: bool,
        /// Install this version (for example 0.1.0) instead of the latest.
        #[arg(long)]
        version: Option<String>,
    },
    /// Run an MCP server on stdio (tools: graph_map, graph_search, graph_get, graph_links).
    Serve,
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    if let Cmd::Serve = cli.cmd {
        mcp::serve(&cli.root);
        return ExitCode::SUCCESS;
    }
    if let Cmd::Update { check, version } = cli.cmd {
        return match update::run(check, version) {
            Ok(m) => {
                println!("{m}");
                ExitCode::SUCCESS
            }
            Err(e) => {
                eprintln!("error: {e}");
                ExitCode::from(1)
            }
        };
    }
    let g = match graph::Graph::load(&cli.root) {
        Ok(g) => g,
        Err(e) => {
            eprintln!("error: {e}");
            return ExitCode::from(2);
        }
    };
    let res: Result<String, String> = match cli.cmd {
        Cmd::Map => Ok(render::map(&g)),
        Cmd::Search { query, limit } => Ok(render::search_text(&g, &query.join(" "), limit)),
        Cmd::Get { target, full } => render::get(&g, &target, full),
        Cmd::Links { id } => render::links(&g, &id),
        Cmd::Check => {
            let (report, ok) = render::check(&g);
            print!("{report}");
            return if ok {
                ExitCode::SUCCESS
            } else {
                ExitCode::from(1)
            };
        }
        Cmd::Serve | Cmd::Update { .. } => unreachable!(),
    };
    match res {
        Ok(t) => {
            print!("{t}");
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::from(1)
        }
    }
}
