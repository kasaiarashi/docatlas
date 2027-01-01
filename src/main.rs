mod config;
mod depmap;
mod extract;
mod generate;
mod graph;
mod index;
mod init;
mod mcp;
mod pages;
mod plugin;
mod render;
mod search;
mod serve_site;
mod site;
mod symbols;
mod update;
mod view;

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
    /// Directory that holds the markdown nodes (default: `[graph] root` of docatlas.toml, else `.`;
    /// for `init` it is `docs/agents`, and for `index --lang` it is the source folder).
    #[arg(long, global = true, env = "DOCATLAS_ROOT")]
    root: Option<PathBuf>,
    /// Keep generated API pages out of `map`, `search` and the MCP tools.
    #[arg(long, global = true)]
    no_api: bool,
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
    Check {
        /// Also fail on a link from a page of this audience level to a page above it.
        #[arg(long)]
        audience: Option<String>,
    },
    /// Set up a project: scaffold the docs folder and register the MCP server.
    Init {
        /// Agent client(s) to configure (comma-separated or repeatable; defaults to auto-detect).
        #[arg(long, value_enum, value_delimiter = ',')]
        client: Vec<init::ClientArg>,
        /// Store full paths for the binary and docs folder in the config.
        #[arg(long)]
        absolute: bool,
        /// Replace a different existing `docatlas` entry.
        #[arg(long)]
        force: bool,
        /// Show what would change and write nothing.
        #[arg(long)]
        dry_run: bool,
    },
    /// Replace this binary with the latest GitHub release (checksum verified).
    Update {
        /// Only report whether a newer release exists.
        #[arg(long)]
        check: bool,
        /// Install this version (for example 0.1.0) instead of the latest.
        #[arg(long)]
        version: Option<String>,
        /// Put the binary into this folder and leave the running one as it is.
        #[arg(long, conflicts_with = "check")]
        dir: Option<PathBuf>,
        /// Install only when the release archive has this SHA-256.
        #[arg(long)]
        sha256: Option<String>,
    },
    /// Run an MCP server on stdio (tools: graph_map, graph_search, graph_get, graph_links).
    Serve,
    /// Extract the symbols of source code into a symbol index.
    Index(index::IndexArgs),
    /// Write API pages from a symbol index and keep the human notes.
    Pages(pages::PagesArgs),
    /// Report documentation coverage of a symbol index against its pages.
    Coverage(pages::CoverageArgs),
    /// Build the static documentation site.
    Build(site::BuildArgs),
    /// Run `index`, `pages` and `build` with the settings of docatlas.toml.
    Generate(generate::GenerateArgs),
    /// Serve a built site to this computer only (127.0.0.1).
    ServeSite(serve_site::ServeSiteArgs),
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    let view = view::View {
        root: cli.root.clone(),
        no_api: cli.no_api,
    };
    if let Cmd::Serve = cli.cmd {
        mcp::serve(&view);
        return ExitCode::SUCCESS;
    }
    match &cli.cmd {
        Cmd::Index(args) => return index::run(cli.root.as_deref(), args),
        Cmd::Pages(args) => return pages::run(cli.root.as_deref(), args),
        Cmd::Coverage(args) => return pages::run_coverage(cli.root.as_deref(), args),
        Cmd::Build(args) => return site::run(cli.root.as_deref(), args),
        Cmd::Generate(args) => return generate::run(args),
        Cmd::ServeSite(args) => return serve_site::run(args),
        _ => {}
    }
    let root = cli.root.clone();
    if let Cmd::Init {
        client,
        absolute,
        force,
        dry_run,
    } = cli.cmd
    {
        let docs = root
            .map(|p| p.to_string_lossy().replace('\\', "/"))
            .unwrap_or_else(|| "docs/agents".to_string());
        let opts = init::Options {
            dir: PathBuf::from("."),
            docs,
            clients: client,
            detect_machine: true,
            absolute,
            force,
            dry_run,
        };
        return match init::run(&opts) {
            Ok(m) => {
                print!("{m}");
                ExitCode::SUCCESS
            }
            Err(e) => {
                eprintln!("error: {e}");
                ExitCode::from(1)
            }
        };
    }
    if let Cmd::Update {
        check,
        version,
        dir,
        sha256,
    } = cli.cmd
    {
        return match update::run(check, version, dir.as_deref(), sha256.as_deref()) {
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
    let g = match view.load() {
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
        Cmd::Check { audience } => {
            let (mut report, mut ok) = render::check(&g);
            if let Some(level) = audience {
                match view
                    .audience()
                    .and_then(|a| render::check_audience(&g, &a, &level))
                {
                    Ok((more, fine)) => {
                        report.push_str(&more);
                        ok &= fine;
                    }
                    Err(e) => {
                        eprintln!("error: {e}");
                        return ExitCode::from(1);
                    }
                }
            }
            print!("{report}");
            return if ok {
                ExitCode::SUCCESS
            } else {
                ExitCode::from(1)
            };
        }
        Cmd::Serve
        | Cmd::Update { .. }
        | Cmd::Init { .. }
        | Cmd::Index(_)
        | Cmd::Pages(_)
        | Cmd::Coverage(_)
        | Cmd::Build(_)
        | Cmd::Generate(_)
        | Cmd::ServeSite(_) => unreachable!(),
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
