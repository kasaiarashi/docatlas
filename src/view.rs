//! The graph as the agent commands and the MCP server see it: which folder, and with or without API pages.

use crate::config;
use crate::graph::Graph;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Default)]
pub struct View {
    /// `--root`. None: `[graph] root` of the nearest docatlas.toml, else the current folder.
    pub root: Option<PathBuf>,
    /// `--no-api`: the same as `[graph] api = false`.
    pub no_api: bool,
}

impl View {
    /// The `[audience]` table that belongs to the graph.
    pub fn audience(&self) -> Result<config::Audience, String> {
        let from = self.root.as_deref().unwrap_or(Path::new("."));
        Ok(config::discover(None, from)?.config.audience)
    }

    /// Reads the files again on each call, so that edits need no restart.
    pub fn load(&self) -> Result<Graph, String> {
        let (root, api) = match &self.root {
            // The folder is known, so a broken docatlas.toml must not stop an agent.
            Some(root) => match config::discover(None, root) {
                Ok(p) => (root.clone(), p.config.graph.api),
                Err(e) => {
                    eprintln!("warn: {e}");
                    (root.clone(), true)
                }
            },
            None => {
                let here = Path::new(".");
                let p = config::discover(None, here)?;
                if p.file.is_some() {
                    (p.dir.join(&p.config.graph.root), p.config.graph.api)
                } else {
                    (here.to_path_buf(), true)
                }
            }
        };
        let mut graph = Graph::load(&root).map_err(|e| {
            if !root.is_absolute() && !root.is_dir() {
                if let Ok(cwd) = std::env::current_dir() {
                    return format!("{e} (cwd: {})", cwd.display());
                }
            }
            e
        })?;
        graph.hide_api = self.no_api || !api;
        Ok(graph)
    }
}
