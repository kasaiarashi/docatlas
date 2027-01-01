//! `docatlas index`: runs the extractors and merges their symbols into one symbol index.
//! Contract: docs/design/symbol-index.md. Owner: lane `extract`.

pub mod merge;

use std::collections::{BTreeMap, HashSet};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use crate::config::{self, Config, Plugin, Source, SourceOverride};
use crate::extract::pattern::match_glob;
use crate::extract::{ExtractResult, FileContext};
use crate::index::merge::{build_index, IndexedFile};
use crate::plugin::{self, PluginInputFile};
use crate::symbols::{Diagnostic, Symbol, SymbolIndex};

/// Address space for the stack of the extractors.
const EXTRACT_STACK_BYTES: usize = 256 * 1024 * 1024;

#[derive(clap::Args, Debug, Default)]
pub struct IndexArgs {
    /// Read `--root` as sources of this language and ignore the sources of docatlas.toml.
    #[arg(long, conflicts_with = "plugin")]
    pub lang: Option<String>,
    /// Run only the configured `[[plugin]]` for this language and print to stdout (or `--out`).
    #[arg(long, conflicts_with = "lang")]
    pub plugin: Option<String>,
    /// The symbol index file to write (`-` for stdout).
    #[arg(long)]
    pub out: Option<PathBuf>,
    /// Use this docatlas.toml.
    #[arg(long)]
    pub config: Option<PathBuf>,
    /// Exit with status 1 if a declaration could not be read.
    #[arg(long)]
    pub strict: bool,
}

pub fn run(root: Option<&Path>, args: &IndexArgs) -> ExitCode {
    match execute(root, args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::from(1)
        }
    }
}

pub fn execute(root: Option<&Path>, args: &IndexArgs) -> Result<(), String> {
    on_large_stack(|| execute_inner(root, args, plugin::MAX_STDOUT_BYTES))
}

/// The index that the sources of docatlas.toml give, without writing it.
pub fn compute(config: &Config, base_dir: &Path) -> Result<SymbolIndex, String> {
    let index = on_large_stack(|| index_from_config(config, base_dir, plugin::MAX_STDOUT_BYTES))?;
    report(&index);
    Ok(index)
}

/// The error of `--strict`.
pub fn strict_check(strict: bool, index: &SymbolIndex) -> Result<(), String> {
    match index.diagnostics.len() {
        n if strict && n > 0 => Err(format!("--strict: {n} declaration(s) could not be read")),
        _ => Ok(()),
    }
}

/// The extractors walk the syntax tree by recursion, and generated code can nest deeply. The
/// system commits only the pages of the stack that a file needs.
fn on_large_stack<T: Send>(work: impl FnOnce() -> Result<T, String> + Send) -> Result<T, String> {
    std::thread::scope(|scope| {
        std::thread::Builder::new()
            .stack_size(EXTRACT_STACK_BYTES)
            .spawn_scoped(scope, work)
            .map_err(|e| format!("start the extractor: {e}"))?
            .join()
            .unwrap_or_else(|_| Err("the extractor failed".into()))
    })
}

#[cfg(test)]
pub fn execute_with_stdout_limit(
    root: Option<&Path>,
    args: &IndexArgs,
    max_stdout_bytes: usize,
) -> Result<(), String> {
    execute_inner(root, args, max_stdout_bytes)
}

fn execute_inner(
    root: Option<&Path>,
    args: &IndexArgs,
    max_stdout_bytes: usize,
) -> Result<(), String> {
    let cwd = std::env::current_dir().map_err(|e| format!("current dir: {e}"))?;
    let config::Project {
        config,
        dir: base_dir,
        ..
    } = config::discover(args.config.as_deref(), &cwd)?;

    if let Some(plugin_lang) = &args.plugin {
        let index = index_plugin_only(plugin_lang, &config, &base_dir, max_stdout_bytes)?;
        let json = index.to_json()?;
        // `--plugin` writes to stdout by default, or to `--out`, never to `[index] out`.
        match args.out.as_deref() {
            None => write_stdout(json.as_bytes())?,
            Some(p) if p == Path::new("-") => write_stdout(json.as_bytes())?,
            Some(p) => {
                config::write_if_changed(p, json.as_bytes())?;
            }
        }
        return Ok(());
    }

    let index = if let Some(lang) = &args.lang {
        // `--lang` mode: read `--root` (or `.`) as sources of this language, ignoring config.sources.
        let src_root = root.map(Path::to_path_buf).unwrap_or_else(|| cwd.clone());
        let src_root = if src_root.is_relative() {
            cwd.join(src_root)
        } else {
            src_root
        };
        index_single_lang(lang, &src_root, &config, &base_dir, max_stdout_bytes)?
    } else {
        // Config mode: ignore global `--root` (DOCATLAS_ROOT may populate it).
        if config.sources.is_empty() {
            return Err(format!(
                "no [[source]] configured in {}; pass --lang <lang> --root <dir> or add [[source]] entries",
                base_dir.join(config::FILE_NAME).display()
            ));
        }
        index_from_config(&config, &base_dir, max_stdout_bytes)?
    };

    let json = index.to_json()?;
    match args.out.as_deref() {
        Some(p) if p == Path::new("-") => write_stdout(json.as_bytes())?,
        Some(p) => {
            config::write_if_changed(p, json.as_bytes())?;
        }
        None => {
            let out_path = base_dir.join(&config.index.out);
            config::write_if_changed(&out_path, json.as_bytes())?;
        }
    }

    report(&index);
    strict_check(args.strict, &index)
}

fn with_diagnostics(mut index: SymbolIndex, mut diagnostics: Vec<Diagnostic>) -> SymbolIndex {
    diagnostics.sort_by(|a, b| (&a.file, a.line).cmp(&(&b.file, b.line)));
    diagnostics.dedup();
    index.diagnostics = diagnostics;
    index
}

/// Prints each declaration that could not be read, and how many there are.
fn report(index: &SymbolIndex) {
    for d in &index.diagnostics {
        let hint = match d.hint.as_str() {
            "" => String::new(),
            hint => format!(" ({hint})"),
        };
        eprintln!(
            "warn: {}:{}: {}: {}{hint}",
            d.file, d.line, d.reason, d.text
        );
    }
    if !index.diagnostics.is_empty() {
        eprintln!(
            "index: {} declaration(s) could not be read",
            index.diagnostics.len()
        );
    }
}

fn write_stdout(bytes: &[u8]) -> Result<(), String> {
    let mut stdout = std::io::stdout().lock();
    stdout
        .write_all(bytes)
        .map_err(|e| format!("write stdout: {e}"))
}

fn index_plugin_only(
    plugin_lang: &str,
    config: &Config,
    base_dir: &Path,
    max_stdout_bytes: usize,
) -> Result<SymbolIndex, String> {
    let lang = plugin_lang.trim().to_lowercase();
    let Some(plug) = plugin::find_plugin(&config.plugins, &lang)? else {
        return Err(format!(
            "no [[plugin]] configured for language \"{lang}\" in {}",
            base_dir.join(config::FILE_NAME).display()
        ));
    };

    let matching_sources: Vec<&Source> = config
        .sources
        .iter()
        .filter(|s| s.language.trim().eq_ignore_ascii_case(&lang))
        .collect();
    if matching_sources.is_empty() {
        return Err(format!(
            "no [[source]] configured for plugin \"{lang}\" in {}",
            base_dir.join(config::FILE_NAME).display()
        ));
    }

    let mut plugin_files = Vec::new();
    for source in matching_sources {
        collect_plugin_source_files(source, &lang, config, base_dir, &mut plugin_files)?;
    }
    sort_and_dedup_plugin_files(&mut plugin_files);

    let out = plugin::run_with_stdout_limit(
        plug,
        &lang,
        base_dir,
        &plugin_files,
        &config.audience.levels,
        max_stdout_bytes,
    )?;

    build_index(
        out.files,
        out.symbols,
        &config.audience.levels,
        &config.lua.require_roots,
    )
}

fn index_single_lang(
    lang: &str,
    src_root: &Path,
    config: &Config,
    base_dir: &Path,
    max_stdout_bytes: usize,
) -> Result<SymbolIndex, String> {
    let lang = lang.trim().to_lowercase();
    if let Some(plug) = plugin::find_plugin(&config.plugins, &lang)? {
        let mut plugin_files = Vec::new();
        let default_audience = config.audience.default.clone();
        if src_root.is_file() {
            let name = src_root
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("source")
                .to_string();
            let file_path = compute_file_path(src_root, base_dir, src_root, "", &name);
            plugin_files.push(PluginInputFile {
                path: file_path,
                header: name,
                module: String::new(),
                default_audience,
                forced_audience: None,
            });
        } else if src_root.is_dir() {
            let includes = default_includes(&lang);
            if includes.is_empty() {
                return Err(format!(
                    "language \"{lang}\" has no default file patterns; configure [[source]] with `include` globs in {}",
                    config::FILE_NAME
                ));
            }
            let mut discovered = Vec::new();
            walk_dir(src_root, src_root, &includes, &[], &mut discovered)?;
            discovered.sort();
            for rel in discovered {
                let full = src_root.join(&rel);
                let file_path = compute_file_path(&full, base_dir, src_root, "", &rel);
                plugin_files.push(PluginInputFile {
                    path: file_path,
                    header: rel,
                    module: String::new(),
                    default_audience: default_audience.clone(),
                    forced_audience: None,
                });
            }
        } else {
            return Err(format!(
                "source root does not exist: {}",
                src_root.display()
            ));
        }
        sort_and_dedup_plugin_files(&mut plugin_files);
        let out = plugin::run_with_stdout_limit(
            plug,
            &lang,
            base_dir,
            &plugin_files,
            &config.audience.levels,
            max_stdout_bytes,
        )?;
        return build_index(
            out.files,
            out.symbols,
            &config.audience.levels,
            &config.lua.require_roots,
        );
    }

    check_builtin_supported(&lang)?;

    let mut runner = ExtractorRunner::new(&lang)?;
    let mut files = Vec::new();
    let mut symbols = Vec::new();
    let mut diagnostics = Vec::new();
    let default_audience = config.audience.default.as_str();

    if src_root.is_file() {
        let name = src_root
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("source")
            .to_string();
        extract_one_file(
            &mut runner,
            src_root,
            &name,
            &name,
            "",
            &lang,
            default_audience,
            None,
            config,
            &mut files,
            &mut symbols,
            &mut diagnostics,
        )?;
    } else if src_root.is_dir() {
        let includes = default_includes(&lang);
        let mut discovered = Vec::new();
        walk_dir(src_root, src_root, &includes, &[], &mut discovered)?;
        discovered.sort();
        for rel in discovered {
            let full = src_root.join(&rel);
            extract_one_file(
                &mut runner,
                &full,
                &rel,
                &rel,
                "",
                &lang,
                default_audience,
                None,
                config,
                &mut files,
                &mut symbols,
                &mut diagnostics,
            )?;
        }
    } else {
        return Err(format!(
            "source root does not exist: {}",
            src_root.display()
        ));
    }

    build_index(
        files,
        symbols,
        &config.audience.levels,
        &config.lua.require_roots,
    )
    .map(|index| with_diagnostics(index, diagnostics))
}

fn index_from_config(
    config: &Config,
    base_dir: &Path,
    max_stdout_bytes: usize,
) -> Result<SymbolIndex, String> {
    let mut files = Vec::new();
    let mut symbols = Vec::new();
    let mut diagnostics = Vec::new();
    let mut plugin_batches: BTreeMap<String, (&Plugin, Vec<PluginInputFile>)> = BTreeMap::new();

    for source in &config.sources {
        let lang = source.language.trim().to_lowercase();
        if let Some(plug) = plugin::find_plugin(&config.plugins, &lang)? {
            let entry = plugin_batches
                .entry(lang.clone())
                .or_insert_with(|| (plug, Vec::new()));
            collect_plugin_source_files(source, &lang, config, base_dir, &mut entry.1)?;
            continue;
        }

        check_builtin_supported(&lang)?;
        let includes = resolve_source_includes(source, &lang)?;
        let resolved_roots = resolve_source_roots(base_dir, &source.root, &source.module)?;
        let loaded_overrides = load_overrides(base_dir, &source.overrides)?;
        let source_default_audience = if source.audience.is_empty() {
            config.audience.default.as_str()
        } else {
            source.audience.as_str()
        };

        let mut runner = ExtractorRunner::new(&lang)?;
        for (module_name, root_dir, fallback_prefix) in resolved_roots {
            if !root_dir.is_dir() {
                continue;
            }
            let mut discovered = Vec::new();
            walk_dir(
                &root_dir,
                &root_dir,
                &includes,
                &source.exclude,
                &mut discovered,
            )?;
            discovered.sort();

            for header in discovered {
                let full_path = root_dir.join(&header);
                let file_path = compute_file_path(
                    &full_path,
                    base_dir,
                    &fallback_prefix,
                    &module_name,
                    &header,
                );

                let (default_aud, forced_aud) = resolve_file_override(
                    &loaded_overrides,
                    &module_name,
                    &header,
                    source_default_audience,
                );

                extract_one_file(
                    &mut runner,
                    &full_path,
                    &file_path,
                    &header,
                    &module_name,
                    &lang,
                    default_aud,
                    forced_aud,
                    config,
                    &mut files,
                    &mut symbols,
                    &mut diagnostics,
                )?;
            }
        }
    }

    // One process per [[plugin]] with matched files, sorted by path.
    for (lang, (plug, mut plugin_files)) in plugin_batches {
        if plugin_files.is_empty() {
            continue;
        }
        sort_and_dedup_plugin_files(&mut plugin_files);
        let out = plugin::run_with_stdout_limit(
            plug,
            &lang,
            base_dir,
            &plugin_files,
            &config.audience.levels,
            max_stdout_bytes,
        )?;
        files.extend(out.files);
        symbols.extend(out.symbols);
    }

    build_index(
        files,
        symbols,
        &config.audience.levels,
        &config.lua.require_roots,
    )
    .map(|index| with_diagnostics(index, diagnostics))
}

fn resolve_source_includes(source: &Source, lang: &str) -> Result<Vec<String>, String> {
    if source.include.is_empty() {
        let defs = default_includes(lang);
        if defs.is_empty() {
            return Err(format!(
                "[[source]] for language \"{lang}\" requires `include` globs"
            ));
        }
        Ok(defs)
    } else {
        Ok(source.include.clone())
    }
}

fn collect_plugin_source_files(
    source: &Source,
    lang: &str,
    config: &Config,
    base_dir: &Path,
    out: &mut Vec<PluginInputFile>,
) -> Result<(), String> {
    let includes = resolve_source_includes(source, lang)?;
    let resolved_roots = resolve_source_roots(base_dir, &source.root, &source.module)?;
    let loaded_overrides = load_overrides(base_dir, &source.overrides)?;
    let source_default_audience = if source.audience.is_empty() {
        config.audience.default.as_str()
    } else {
        source.audience.as_str()
    };

    for (module_name, root_dir, fallback_prefix) in resolved_roots {
        if !root_dir.is_dir() {
            continue;
        }
        let mut discovered = Vec::new();
        walk_dir(
            &root_dir,
            &root_dir,
            &includes,
            &source.exclude,
            &mut discovered,
        )?;
        discovered.sort();

        for header in discovered {
            let full_path = root_dir.join(&header);
            let file_path = compute_file_path(
                &full_path,
                base_dir,
                &fallback_prefix,
                &module_name,
                &header,
            );
            let (default_aud, forced_aud) = resolve_file_override(
                &loaded_overrides,
                &module_name,
                &header,
                source_default_audience,
            );
            out.push(PluginInputFile {
                path: file_path,
                header,
                module: module_name.clone(),
                default_audience: default_aud.to_string(),
                forced_audience: forced_aud.map(String::from),
            });
        }
    }
    Ok(())
}

fn sort_and_dedup_plugin_files(files: &mut Vec<PluginInputFile>) {
    files.sort_by(|a, b| a.path.as_bytes().cmp(b.path.as_bytes()));
    let mut seen = HashSet::new();
    files.retain(|f| seen.insert(f.path.clone()));
}

#[allow(clippy::too_many_arguments)]
fn extract_one_file(
    runner: &mut ExtractorRunner,
    full_path: &Path,
    file_path: &str,
    header: &str,
    module: &str,
    lang: &str,
    default_audience: &str,
    forced_audience: Option<&str>,
    config: &Config,
    files: &mut Vec<IndexedFile>,
    symbols: &mut Vec<Symbol>,
    diagnostics: &mut Vec<Diagnostic>,
) -> Result<(), String> {
    let raw_bytes =
        fs::read(full_path).map_err(|e| format!("read {}: {e}", full_path.display()))?;
    let text = String::from_utf8_lossy(&raw_bytes);
    let ctx = FileContext {
        text: &text,
        file_path,
        header,
        module,
        default_audience,
        forced_audience,
        config,
    };
    let mut res = runner
        .extract(&ctx)
        .map_err(|e| format!("{file_path}: {e}"))?;
    // A header that does not parse can give a name over two lines. Do not lose the other files.
    let mut readable = |symbol: &Symbol| {
        let ok = symbol.has_valid_id();
        if !ok {
            res.diagnostics.push(Diagnostic {
                file: file_path.to_string(),
                line: symbol.source.line,
                text: symbol
                    .signature
                    .lines()
                    .next()
                    .unwrap_or_default()
                    .to_string(),
                reason: "the name cannot be read, the declaration is skipped".to_string(),
                hint: String::new(),
            });
        }
        ok
    };
    res.symbols.retain(&mut readable);
    for s in &mut res.symbols {
        s.members.retain(&mut readable);
    }
    diagnostics.append(&mut res.diagnostics);
    files.push(IndexedFile {
        path: file_path.to_string(),
        header: header.to_string(),
        language: lang.to_string(),
        module: module.to_string(),
        imports: res.imports,
    });
    symbols.extend(res.symbols);
    Ok(())
}

fn compute_file_path(
    full_path: &Path,
    base_dir: &Path,
    fallback_prefix: &Path,
    module: &str,
    header: &str,
) -> String {
    if let Ok(rel) = full_path.strip_prefix(base_dir) {
        return to_slash(rel);
    }
    if let Ok(rel) = full_path.strip_prefix(fallback_prefix) {
        return to_slash(rel);
    }
    if module.is_empty() {
        header.to_string()
    } else {
        format!("{module}/{header}")
    }
}

/// Expands a `{module}` segment in `source.root` into `(module_name, resolved_dir, fallback_prefix)`.
fn resolve_source_roots(
    base_dir: &Path,
    root_spec: &str,
    fixed_module: &str,
) -> Result<Vec<(String, PathBuf, PathBuf)>, String> {
    let norm = root_spec.replace('\\', "/");
    let parts: Vec<&str> = norm.split('/').collect();
    if let Some(mod_idx) = parts.iter().position(|&p| p == "{module}") {
        let prefix_str = parts[..mod_idx].join("/");
        let suffix_str = parts[mod_idx + 1..].join("/");
        let prefix_dir = if prefix_str.is_empty() {
            base_dir.to_path_buf()
        } else {
            let p = Path::new(&prefix_str);
            if p.is_absolute() {
                p.to_path_buf()
            } else {
                base_dir.join(p)
            }
        };
        if !prefix_dir.is_dir() {
            return Ok(Vec::new());
        }
        let mut entries: Vec<(String, PathBuf)> = Vec::new();
        for entry in fs::read_dir(&prefix_dir)
            .map_err(|e| format!("read dir {}: {e}", prefix_dir.display()))?
        {
            let entry = entry.map_err(|e| format!("read dir {}: {e}", prefix_dir.display()))?;
            let path = entry.path();
            if !path.is_dir() {
                continue;
            }
            let Some(name) = entry.file_name().to_str().map(String::from) else {
                continue;
            };
            if should_skip_dir(&name) {
                continue;
            }
            let resolved = if suffix_str.is_empty() {
                path
            } else {
                path.join(&suffix_str)
            };
            if resolved.is_dir() {
                entries.push((name, resolved));
            }
        }
        entries.sort_by(|a, b| a.0.as_bytes().cmp(b.0.as_bytes()));
        return Ok(entries
            .into_iter()
            .map(|(m, d)| (m, d, prefix_dir.clone()))
            .collect());
    }

    let p = Path::new(&norm);
    let resolved = if p.is_absolute() {
        p.to_path_buf()
    } else {
        base_dir.join(p)
    };
    let fallback = resolved.parent().unwrap_or(&resolved).to_path_buf();
    Ok(vec![(fixed_module.to_string(), resolved, fallback)])
}

struct LoadedOverride<'a> {
    spec: &'a SourceOverride,
    shipped_headers: Option<HashSet<String>>,
}

fn load_overrides<'a>(
    base_dir: &Path,
    overrides: &'a [SourceOverride],
) -> Result<Vec<LoadedOverride<'a>>, String> {
    let mut loaded = Vec::with_capacity(overrides.len());
    for ov in overrides {
        let shipped_headers = if let Some(rel) = &ov.headers_not_in {
            let p = Path::new(rel);
            let full = if p.is_absolute() {
                p.to_path_buf()
            } else {
                base_dir.join(p)
            };
            let content = fs::read_to_string(&full)
                .map_err(|e| format!("read headers_not_in {}: {e}", full.display()))?;
            let set: HashSet<String> = content
                .lines()
                .map(|l| l.trim().replace('\\', "/"))
                .filter(|l| !l.is_empty())
                .collect();
            Some(set)
        } else {
            None
        };
        loaded.push(LoadedOverride {
            spec: ov,
            shipped_headers,
        });
    }
    Ok(loaded)
}

fn resolve_file_override<'a>(
    overrides: &'a [LoadedOverride<'a>],
    module: &str,
    header: &str,
    default_audience: &'a str,
) -> (&'a str, Option<&'a str>) {
    let mut matched: Option<&SourceOverride> = None;
    for ov in overrides {
        let mod_ok = ov.spec.modules.is_empty() || ov.spec.modules.iter().any(|m| m == module);
        let hdr_ok =
            ov.spec.headers.is_empty() || ov.spec.headers.iter().any(|g| match_glob(g, header));
        let not_in_ok = match &ov.shipped_headers {
            Some(set) => !set.contains(header),
            None => true,
        };
        if mod_ok && hdr_ok && not_in_ok {
            matched = Some(ov.spec);
        }
    }
    match matched {
        Some(ov) if ov.force => (default_audience, Some(ov.audience.as_str())),
        Some(ov) => (ov.audience.as_str(), None),
        None => (default_audience, None),
    }
}

fn walk_dir(
    root: &Path,
    dir: &Path,
    includes: &[String],
    excludes: &[String],
    out: &mut Vec<String>,
) -> Result<(), String> {
    let mut entries: Vec<PathBuf> = Vec::new();
    for entry in fs::read_dir(dir).map_err(|e| format!("read dir {}: {e}", dir.display()))? {
        let entry = entry.map_err(|e| format!("read dir {}: {e}", dir.display()))?;
        entries.push(entry.path());
    }
    entries.sort();

    for path in entries {
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        if path.is_dir() {
            if should_skip_dir(name) {
                continue;
            }
            walk_dir(root, &path, includes, excludes, out)?;
        } else if path.is_file() {
            let Ok(rel) = path.strip_prefix(root) else {
                continue;
            };
            let rel_str = to_slash(rel);
            let included = includes.iter().any(|g| match_glob(g, &rel_str));
            let excluded = excludes.iter().any(|g| match_glob(g, &rel_str));
            if included && !excluded {
                out.push(rel_str);
            }
        }
    }
    Ok(())
}

fn should_skip_dir(name: &str) -> bool {
    name.starts_with('.') || name == "target" || name == "node_modules"
}

fn to_slash(path: &Path) -> String {
    path.to_string_lossy().replace('\\', "/")
}

fn default_includes(lang: &str) -> Vec<String> {
    let globs: &[&str] = match lang {
        "cpp" => &["**/*.h", "**/*.hpp"],
        "csharp" => &["**/*.cs"],
        "lua" => &["**/*.lua"],
        "rust" => &["**/*.rs"],
        "typescript" => &["**/*.ts", "**/*.tsx"],
        "python" => &["**/*.py"],
        _ => &[],
    };
    globs.iter().map(|s| (*s).to_string()).collect()
}

fn check_builtin_supported(lang: &str) -> Result<(), String> {
    match lang {
        "cpp" => {
            #[cfg(feature = "lang-cpp")]
            {
                Ok(())
            }
            #[cfg(not(feature = "lang-cpp"))]
            {
                Err("language \"cpp\" is not available: rebuild docatlas with `--features lang-cpp` or configure a [[plugin]] for \"cpp\" in docatlas.toml".into())
            }
        }
        "csharp" => {
            #[cfg(feature = "lang-csharp")]
            {
                Ok(())
            }
            #[cfg(not(feature = "lang-csharp"))]
            {
                Err("language \"csharp\" is not available: rebuild docatlas with `--features lang-csharp` or configure a [[plugin]] for \"csharp\" in docatlas.toml".into())
            }
        }
        "lua" => {
            #[cfg(feature = "lang-lua")]
            {
                Ok(())
            }
            #[cfg(not(feature = "lang-lua"))]
            {
                Err("language \"lua\" is not available: rebuild docatlas with `--features lang-lua` or configure a [[plugin]] for \"lua\" in docatlas.toml".into())
            }
        }
        "rust" | "typescript" | "python" => Err(format!(
            "language \"{lang}\" has no built-in extractor yet (the feature `lang-{lang}` is only planned): configure a [[plugin]] for \"{lang}\" in docatlas.toml"
        )),
        other => Err(format!(
            "unsupported language \"{other}\": use a built-in language (cpp, csharp, lua) or configure a [[plugin]] for \"{other}\" in docatlas.toml"
        )),
    }
}

enum ExtractorRunner {
    #[cfg(feature = "lang-cpp")]
    Cpp(crate::extract::cpp::CppExtractor),
    #[cfg(feature = "lang-csharp")]
    Csharp(crate::extract::csharp::CsharpExtractor),
    #[cfg(feature = "lang-lua")]
    Lua(crate::extract::lua::LuaExtractor),
    #[cfg(not(any(feature = "lang-cpp", feature = "lang-csharp", feature = "lang-lua")))]
    #[allow(dead_code)]
    None,
}

impl ExtractorRunner {
    fn new(lang: &str) -> Result<Self, String> {
        match lang {
            #[cfg(feature = "lang-cpp")]
            "cpp" => Ok(ExtractorRunner::Cpp(
                crate::extract::cpp::CppExtractor::new()?,
            )),
            #[cfg(not(feature = "lang-cpp"))]
            "cpp" => Err("language \"cpp\" requires feature `lang-cpp`".into()),
            #[cfg(feature = "lang-csharp")]
            "csharp" => Ok(ExtractorRunner::Csharp(
                crate::extract::csharp::CsharpExtractor::new()?,
            )),
            #[cfg(not(feature = "lang-csharp"))]
            "csharp" => Err("language \"csharp\" requires feature `lang-csharp`".into()),
            #[cfg(feature = "lang-lua")]
            "lua" => Ok(ExtractorRunner::Lua(
                crate::extract::lua::LuaExtractor::new()?,
            )),
            #[cfg(not(feature = "lang-lua"))]
            "lua" => Err("language \"lua\" requires feature `lang-lua`".into()),
            other => Err(format!("unsupported language \"{other}\"")),
        }
    }

    fn extract(&mut self, _file: &FileContext<'_>) -> Result<ExtractResult, String> {
        match self {
            #[cfg(feature = "lang-cpp")]
            ExtractorRunner::Cpp(ext) => ext.extract(_file),
            #[cfg(feature = "lang-csharp")]
            ExtractorRunner::Csharp(ext) => ext.extract(_file),
            #[cfg(feature = "lang-lua")]
            ExtractorRunner::Lua(ext) => ext.extract(_file),
            #[cfg(not(any(feature = "lang-cpp", feature = "lang-csharp", feature = "lang-lua")))]
            ExtractorRunner::None => Err("no extractor enabled".into()),
        }
    }
}
