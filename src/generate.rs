//! `docatlas generate`: `index`, `pages` and `build` with the settings of docatlas.toml.
//! Each step reads the files that the step before it wrote, exactly as the single commands do.

use crate::{config, index, pages, site};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

#[derive(clap::Args, Debug)]
pub struct GenerateArgs {
    /// Use this docatlas.toml.
    #[arg(long)]
    pub config: Option<PathBuf>,
    /// Build the sites as this version (see `build --version`).
    #[arg(long)]
    pub version: Option<String>,
    /// Write the symbol index and the sites below this folder. The pages stay in the graph.
    #[arg(long)]
    pub out_root: Option<PathBuf>,
    /// Exit with status 1 if a declaration could not be read.
    #[arg(long)]
    pub strict: bool,
    /// Write nothing. Exit with status 1 if a run would change a page.
    #[arg(long, conflicts_with_all = ["version", "out_root"])]
    pub check: bool,
}

/// Ignores `--root`: the file names the sources, the graph and the outputs.
pub fn run(args: &GenerateArgs) -> ExitCode {
    let project = match config::discover(args.config.as_deref(), Path::new(".")) {
        Ok(p) if p.file.is_some() => p,
        Ok(_) => {
            eprintln!(
                "error: no {} in this folder or above it (see docs/design/config.md)",
                config::FILE_NAME
            );
            return ExitCode::from(2);
        }
        Err(e) => {
            eprintln!("error: {e}");
            return ExitCode::from(1);
        }
    };
    let result = if args.check {
        check(&project, args)
    } else {
        execute(&project, args)
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::from(1)
        }
    }
}

/// The folder of the pages, which has to be part of the graph.
fn pages_folder(project: &config::Project) -> Result<PathBuf, String> {
    let graph = project.dir.join(&project.config.graph.root);
    let out = project.dir.join(&project.config.pages.out);
    let absolute = |p: &Path| std::path::absolute(p).unwrap_or_else(|_| p.to_path_buf());
    if !absolute(&out).starts_with(absolute(&graph)) {
        return Err(format!(
            "[pages] out \"{}\" is not inside [graph] root \"{}\", so the pages would not be in the graph",
            project.config.pages.out, project.config.graph.root
        ));
    }
    Ok(out)
}

/// Compares the pages with what the sources give now. The index and the sites are build output,
/// which a clean checkout does not have, so they are not compared.
fn check(project: &config::Project, args: &GenerateArgs) -> Result<(), String> {
    if project.config.sources.is_empty() {
        println!("check: no [[source]], no pages to compare");
        return Ok(());
    }
    let out = pages_folder(project)?;
    let index = index::compute(&project.config, &project.dir)?;
    let summary =
        pages::writer::write_pages(&index, &out, None, &project.config.audience.levels, true)?;
    index::strict_check(args.strict, &index)?;
    for name in &summary.changed {
        println!("  {name}");
    }
    match summary.changed.len() {
        0 => {
            println!("check: {} pages are up to date", summary.pages);
            Ok(())
        }
        n => Err(format!(
            "--check: {n} page(s) would change: run `docatlas generate`"
        )),
    }
}

fn execute(project: &config::Project, args: &GenerateArgs) -> Result<(), String> {
    let config = project.file.clone();
    let mut index_file = None;
    if project.config.sources.is_empty() {
        println!("index: no [[source]], skipped");
    } else {
        pages_folder(project)?;
        index_file = args.out_root.as_ref().map(|root| root.join("symbols.json"));
        index::execute(
            None,
            &index::IndexArgs {
                out: index_file.clone(),
                config: config.clone(),
                strict: args.strict,
                ..Default::default()
            },
        )?;
        match &index_file {
            Some(path) => println!("index: {}", path.display()),
            None => println!("index: {}", project.config.index.out),
        }
        let summary = pages::execute_pages(&pages::PagesArgs {
            index: index_file.clone(),
            config: config.clone(),
            ..Default::default()
        })?;
        print!("pages: {summary}");
    }
    site::build_all(
        None,
        &site::BuildArgs {
            config,
            index: index_file,
            version: args.version.clone(),
            out_root: args.out_root.clone(),
            ..Default::default()
        },
    )
}
