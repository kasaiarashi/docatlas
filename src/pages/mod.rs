//! `docatlas pages` and `docatlas coverage`: API page generation and documentation coverage.
//! Contract: docs/design/pages.md. Owner: lane `extract`.

pub mod comment_md;
pub mod coverage;
pub mod names;
pub mod writer;

use std::fs;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use crate::config;
use crate::pages::coverage::CoverageReport;
use crate::pages::writer::{prune_page, write_pages, Pruned};
use crate::symbols::SymbolIndex;

#[derive(clap::Args, Debug, Default)]
pub struct PagesArgs {
    /// The symbol index file to read.
    #[arg(long)]
    pub index: Option<PathBuf>,
    /// The folder of the pages.
    #[arg(long)]
    pub out: Option<PathBuf>,
    /// Write only the declarations of this audience level (default: all).
    #[arg(long)]
    pub audience: Option<String>,
    /// Use this docatlas.toml.
    #[arg(long)]
    pub config: Option<PathBuf>,
    /// Remove the pages whose symbol is gone. A page with human text stays, marked `orphan: true`.
    #[arg(long, conflicts_with = "audience")]
    pub prune: bool,
}

#[derive(clap::Args, Debug)]
pub struct CoverageArgs {
    /// The symbol index file to read.
    #[arg(long)]
    pub index: Option<PathBuf>,
    /// The folder of the generated pages.
    #[arg(long)]
    pub pages: Option<PathBuf>,
    /// Count only symbols of this audience level (default: all).
    #[arg(long)]
    pub audience: Option<String>,
    /// Count only these modules (comma-separated or repeatable).
    #[arg(long, value_delimiter = ',')]
    pub module: Vec<String>,
    /// Print a tab-separated breakdown per module.
    #[arg(long)]
    pub by_module: bool,
    /// Print tab-separated `kind\tid\theader` for symbols with neither comment nor note.
    #[arg(long)]
    pub list_missing: bool,
    /// Exit with status 1 if any symbol lacks a human note.
    #[arg(long)]
    pub fail_on_undocumented: bool,
    /// Use this docatlas.toml.
    #[arg(long)]
    pub config: Option<PathBuf>,
}

/// Runs `docatlas pages`. Global `--root` is ignored per docs/design/overview.md.
pub fn run(_root: Option<&Path>, args: &PagesArgs) -> ExitCode {
    match execute_pages(args) {
        Ok(output) => {
            print!("{output}");
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::from(1)
        }
    }
}

/// Runs `docatlas coverage`. Global `--root` is ignored.
pub fn run_coverage(_root: Option<&Path>, args: &CoverageArgs) -> ExitCode {
    match execute_coverage(args) {
        Ok((output, fail)) => {
            print!("{output}");
            if let Some(undoc) = fail {
                eprintln!("error: {undoc} symbol(s) undocumented");
                ExitCode::from(1)
            } else {
                ExitCode::SUCCESS
            }
        }
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::from(1)
        }
    }
}

pub fn execute_pages(args: &PagesArgs) -> Result<String, String> {
    let cwd = std::env::current_dir().map_err(|e| format!("current dir: {e}"))?;
    let config::Project {
        config,
        dir: base_dir,
        file,
    } = config::discover(args.config.as_deref(), &cwd)?;

    if let Some(ref aud) = args.audience {
        if file.is_some() && !config.audience.levels.iter().any(|l| l == aud) {
            return Err(format!(
                "unknown audience \"{aud}\" (configured levels: {})",
                config.audience.levels.join(", ")
            ));
        }
    }

    let index_path = args
        .index
        .clone()
        .unwrap_or_else(|| base_dir.join(&config.index.out));
    let out_dir = args
        .out
        .clone()
        .unwrap_or_else(|| base_dir.join(&config.pages.out));

    let index = load_index(&index_path)?;
    // An empty index makes every page look stale.
    if args.prune && index.symbols.is_empty() {
        return Err("--prune: the symbol index has no symbols, nothing is removed".into());
    }
    let summary = write_pages(
        &index,
        &out_dir,
        args.audience.as_deref(),
        &config.audience.levels,
        false,
    )?;

    let mut out = format!(
        "{} pages, {} written, {} need review, {} without a symbol\n",
        summary.pages,
        summary.written,
        summary.need_review,
        summary.without_symbol.len()
    );
    for stale in &summary.without_symbol {
        let note = if !args.prune {
            ""
        } else {
            match prune_page(&out_dir.join(stale))? {
                Pruned::Deleted => " (deleted)",
                Pruned::Kept => " (kept with its text: orphan: true)",
                Pruned::Skipped => " (not a generated page: kept)",
            }
        };
        out.push_str(&format!("  {stale}{note}\n"));
    }
    Ok(out)
}

fn execute_coverage(args: &CoverageArgs) -> Result<(String, Option<usize>), String> {
    let cwd = std::env::current_dir().map_err(|e| format!("current dir: {e}"))?;
    let config::Project {
        config,
        dir: base_dir,
        file,
    } = config::discover(args.config.as_deref(), &cwd)?;

    if let Some(ref aud) = args.audience {
        if file.is_some() && !config.audience.levels.iter().any(|l| l == aud) {
            return Err(format!(
                "unknown audience \"{aud}\" (configured levels: {})",
                config.audience.levels.join(", ")
            ));
        }
    }

    let index_path = args
        .index
        .clone()
        .unwrap_or_else(|| base_dir.join(&config.index.out));
    let pages_dir = args
        .pages
        .clone()
        .unwrap_or_else(|| base_dir.join(&config.pages.out));

    let index = load_index(&index_path)?;
    let report =
        CoverageReport::evaluate(&index, &pages_dir, args.audience.as_deref(), &args.module)?;

    let mut out = String::new();
    if args.list_missing {
        out.push_str(&report.format_missing());
    } else {
        out.push_str(&report.format_summary(!args.by_module));
    }
    if args.by_module {
        out.push_str(&report.format_by_module());
    }

    let fail = if args.fail_on_undocumented && !report.undocumented_symbols.is_empty() {
        Some(report.undocumented_symbols.len())
    } else {
        None
    };

    Ok((out, fail))
}

pub fn load_index(path: &Path) -> Result<SymbolIndex, String> {
    let text = fs::read_to_string(path).map_err(|e| format!("read {}: {e}", path.display()))?;
    SymbolIndex::from_json(&text).map_err(|e| format!("{}: {e}", path.display()))
}
