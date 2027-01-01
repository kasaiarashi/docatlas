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
    match execute(&project) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::from(1)
        }
    }
}

fn execute(project: &config::Project) -> Result<(), String> {
    let config = project.file.clone();
    if project.config.sources.is_empty() {
        println!("index: no [[source]], skipped");
    } else {
        let graph = project.dir.join(&project.config.graph.root);
        let out = project.dir.join(&project.config.pages.out);
        let absolute = |p: &Path| std::path::absolute(p).unwrap_or_else(|_| p.to_path_buf());
        if !absolute(&out).starts_with(absolute(&graph)) {
            return Err(format!(
                "[pages] out \"{}\" is not inside [graph] root \"{}\", so the pages would not be in the graph",
                project.config.pages.out, project.config.graph.root
            ));
        }
        index::execute(
            None,
            &index::IndexArgs {
                lang: None,
                plugin: None,
                out: None,
                config: config.clone(),
            },
        )?;
        println!("index: {}", project.config.index.out);
        let summary = pages::execute_pages(&pages::PagesArgs {
            index: None,
            out: None,
            audience: None,
            config: config.clone(),
        })?;
        print!("pages: {summary}");
    }
    site::build_all(
        None,
        &site::BuildArgs {
            config,
            ..Default::default()
        },
    )
}
