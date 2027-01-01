//! `docatlas build`: writes the static site from the graph.
//! Contract: docs/design/site.md. Owner: lane `site`.

mod api;
mod archive;
mod build;
mod gate;
mod highlight;
mod lang;
mod map;
mod markdown;
mod media;
mod nav;
mod page_parts;
pub(crate) mod paths;
mod redact;
mod related;
mod search_index;
mod template;
mod tokenize;
mod versions;

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

#[derive(clap::Args, Debug, Default)]
pub struct BuildArgs {
    /// The folder of the site.
    #[arg(long)]
    pub out: Option<PathBuf>,
    /// Symbol index file: adds source lines, return types and base types to the API pages.
    #[arg(long)]
    pub index: Option<PathBuf>,
    /// Build only the site of this audience level (default: each [[output]], or the last level).
    #[arg(long)]
    pub audience: Option<String>,
    /// Folder with templates that replace the built-in ones of the same name.
    #[arg(long)]
    pub templates: Option<PathBuf>,
    /// Use this docatlas.toml.
    #[arg(long)]
    pub config: Option<PathBuf>,
    /// Write the site into `<out>/<name>/` and refresh the version list at `<out>/`.
    #[arg(long)]
    pub version: Option<String>,
    /// Fail when the text of a page names a symbol that its audience level leaves out.
    #[arg(long)]
    pub strict_audience: bool,
    /// Put each site into `<out-root>/<name of the output>` instead of its configured folder.
    #[arg(long, conflicts_with = "out")]
    pub out_root: Option<PathBuf>,
    /// Also pack the site into this zip file.
    #[arg(long)]
    pub archive: Option<PathBuf>,
}

pub fn run(root: Option<&Path>, args: &BuildArgs) -> ExitCode {
    match build_all(root, args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::from(1)
        }
    }
}

pub fn build_all(root: Option<&Path>, args: &BuildArgs) -> Result<(), String> {
    if let Some(name) = &args.version {
        versions::validate_name(name)?;
    }
    let project = build::load_project(root, args)?;
    let targets = build::targets(&project, args)?;
    for target in &targets {
        if args.version.is_some() {
            versions::read_manifest(&target.out)?;
        } else if target.out.join("versions.json").is_file() {
            eprintln!(
                "warning: {} holds versioned builds; this build replaces the redirect. Use separate folders for builds with and without --version.",
                target.out.display()
            );
        }
    }
    if let Some(file) = &args.archive {
        let [target] = targets.as_slice() else {
            return Err(
                "--archive packs one site: choose it with --audience (or --out with one output)"
                    .into(),
            );
        };
        archive::check_place(file, &target.out)?;
    }
    // All sites are checked before the first is written.
    let mut plans = Vec::new();
    for mut target in targets {
        let site_root = target.out.clone();
        if let Some(name) = &args.version {
            target.out = site_root.join(name);
        }
        plans.push((site_root, build::prepare(&project, root, target, args)?));
    }
    let mut roots: Vec<(PathBuf, String)> = Vec::new();
    let mut reported = BTreeSet::new();
    // The folder of each site, with all its versions.
    let folders: Vec<PathBuf> = plans.iter().map(|(root, _)| root.clone()).collect();
    for (site_root, plan) in plans {
        let files = build::execute(&plan, &mut reported)?;
        println!(
            "site: {} pages, {} files for \"{}\" in {}",
            plan.visible.len(),
            files.len(),
            plan.audience_level,
            plan.out.display()
        );
        println!("{}", archive::sizes(&plan.out, &files));
        if args.version.is_some() {
            roots.push((site_root, build::render_404(&plan, &plan.title)?));
        }
    }
    if let Some(name) = &args.version {
        for (site_root, not_found) in &roots {
            versions::write_site_root(site_root, name, &project.config.versions, not_found)?;
        }
    }
    if let (Some(file), Some(folder)) = (&args.archive, folders.first()) {
        let count = archive::write(folder, file)?;
        println!("archive: {count} files in {}", file.display());
    }
    Ok(())
}

/// The plan of the fixture project for a test.
#[cfg(test)]
pub(crate) fn fixture_plan(out: &Path) -> build::BuildPlan {
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
    let args = BuildArgs {
        config: Some(fixtures.join("docatlas.toml")),
        out: Some(out.to_path_buf()),
        ..Default::default()
    };
    let project = build::load_project(None, &args).unwrap();
    let target = build::targets(&project, &args).unwrap().remove(0);
    build::prepare(&project, None, target, &args).unwrap()
}
