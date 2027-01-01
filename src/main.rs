mod bookmarks;
mod config;
mod db;
mod history;
mod search;

use clap::{Parser, Subcommand};
use colored::*;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Parser)]
#[command(
    name = "proton-t",
    version,
    about = "A smarter cd command with frecency and fallback search"
)]
struct Cli {
    #[command(subcommand)]
    command: Commands,
}

#[derive(Subcommand)]
enum Commands {
    /// Add a path to the database
    Add { path: String },
    /// Query for a path
    Query { keywords: Vec<String> },
    /// List paths ranking
    List,
    /// Interactive selection
    Interactive { keywords: Vec<String> },
    /// Explore subdirectories in the current directory interactively
    Explore { keywords: Vec<String> },
    /// Remove a directory from the tracking database
    Remove { path: String },
    /// Remove invalid directories from the tracking database
    Clean,
    /// Save a named bookmark for a directory (defaults to the current directory)
    Save { alias: String, path: Option<String> },
    /// Remove a saved bookmark
    Unsave { alias: String },
    /// List saved bookmarks
    Bookmarks,
    /// Generate completions for the given keywords
    Complete { keywords: Vec<String> },
    /// Record an executed shell command for autosuggestions
    HistoryAdd {
        /// Working directory where the command was executed
        #[arg(long)]
        cwd: Option<String>,
        /// The command line string to record
        command: String,
    },
    /// Suggest an inline autosuggestion for the current shell buffer
    Suggest {
        /// Current working directory for context-aware ranking
        #[arg(long)]
        cwd: Option<String>,
        /// Current input prefix in the shell prompt
        prefix: String,
    },
    /// Generate shell initialization script
    Init { shell: String },
    /// Update proton-t to the latest release (from crates.io, or GitHub main with --git)
    Update {
        /// Install the latest commit directly from GitHub main instead of crates.io
        #[arg(long)]
        git: bool,
        /// Force reinstall even if the same version is already installed
        #[arg(long)]
        force: bool,
    },
}

fn print_preview(path: &str, config: &config::Config) {
    if !config.preview_on_jump {
        return;
    }

    if let Ok(entries) = fs::read_dir(path) {
        let mut dirs = Vec::new();
        let mut files = Vec::new();

        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if let Ok(ft) = entry.file_type() {
                if ft.is_dir() {
                    dirs.push(name);
                } else {
                    files.push(name);
                }
            }
        }

        dirs.sort();
        files.sort();

        let total = dirs.len() + files.len();
        if total == 0 {
            return;
        }

        eprintln!("\n🚀 {}", format!("Jumped to: {}", path).cyan().bold());
        eprintln!("📂 {}", format!("Contents ({} items):", total).yellow());

        let mut printed = 0;
        let limit = 7;

        for d in &dirs {
            if printed >= limit {
                break;
            }
            eprintln!("  📁 {}", d.blue());
            printed += 1;
        }

        for f in &files {
            if printed >= limit {
                break;
            }
            eprintln!("  📄 {}", f);
            printed += 1;
        }

        if total > limit {
            eprintln!("  ... and {} more", total - limit);
        }
        eprintln!();
    }
}

fn is_project(path: &str, markers: &[String]) -> bool {
    if let Ok(entries) = fs::read_dir(path) {
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if markers.contains(&name) {
                return true;
            }
        }
    }
    false
}

fn add_path(path_str: String, config: &config::Config) {
    add_path_with_behavior(path_str, config, true);
}

fn add_path_with_behavior(path_str: String, config: &config::Config, revive_removed: bool) {
    let p = Path::new(&path_str);
    if !p.is_dir() {
        return;
    }
    let abs_path = match fs::canonicalize(p) {
        Ok(np) => np.to_string_lossy().into_owned(),
        Err(_) => path_str,
    };

    let parts: Vec<&str> = abs_path.split(std::path::MAIN_SEPARATOR).collect();
    if parts.iter().any(|part| config.exclude_list.contains(*part)) {
        return;
    }

    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs_f64();
    let proj_flag = is_project(&abs_path, &config.project_markers);

    db::with_locked_db(config.max_entries, |db| {
        if let Some(entry) = db.get_mut(&abs_path) {
            if entry.removed {
                if !revive_removed {
                    return false;
                }
                entry.removed = false;
            }
            entry.score += 1.0;
            entry.last_access = now;
            entry.is_project = proj_flag;
        } else {
            db.insert(
                abs_path.clone(),
                db::Entry {
                    score: 1.0,
                    last_access: now,
                    is_project: proj_flag,
                    removed: false,
                },
            );
        }
        true
    });
}

fn filter_removed_paths(
    paths: Vec<String>,
    entries: &std::collections::HashMap<String, db::Entry>,
) -> Vec<String> {
    paths
        .into_iter()
        .filter(|path| {
            !entries
                .get(path)
                .map(|entry| entry.removed)
                .unwrap_or(false)
        })
        .collect()
}

fn typo_db_matches(
    db: &std::collections::HashMap<String, db::Entry>,
    intent: &search::Intent,
    config: &config::Config,
    now: f64,
) -> Vec<String> {
    if !config.typo_tolerance || intent.kws.is_empty() {
        return Vec::new();
    }

    let mut typo_matches = Vec::new();
    for (path, entry) in db {
        if entry.removed {
            continue;
        }
        let parts: Vec<&str> = path.split(std::path::MAIN_SEPARATOR).collect();
        if parts.iter().any(|part| config.exclude_list.contains(*part)) {
            continue;
        }
        if !Path::new(path).is_dir() {
            continue;
        }
        if let Some((dist, base_matches, score)) =
            search::match_with_typo_intent(path, entry, intent, &config.project_markers, now)
        {
            typo_matches.push((path.clone(), dist, base_matches, score));
        }
    }

    typo_matches.sort_by(|a, b| {
        a.1.cmp(&b.1)
            .then_with(|| b.2.cmp(&a.2))
            .then_with(|| b.3.partial_cmp(&a.3).unwrap_or(std::cmp::Ordering::Equal))
    });

    typo_matches.into_iter().map(|m| m.0).collect()
}

fn query_paths(keywords: &[String], config: &config::Config) -> Option<String> {
    if keywords.is_empty() {
        return None;
    }

    if keywords.len() == 1 {
        let alias = keywords[0].to_lowercase();
        if let Some(path) = bookmarks::load_bookmarks().get(&alias) {
            if Path::new(path).is_dir() {
                return Some(path.clone());
            }
        }
    }

    let db = db::load_db();
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs_f64();
    let intent = search::parse_intent(keywords, config);

    let full_search = keywords.join(" ");
    if let Ok(p) = fs::canonicalize(PathBuf::from(&full_search)) {
        if p.is_dir() {
            let path = p.to_string_lossy().into_owned();
            if !db.get(&path).map(|entry| entry.removed).unwrap_or(false) {
                return Some(path);
            }
        }
    }

    let mut matches = Vec::new();
    for (path, entry) in &db {
        if entry.removed {
            continue;
        }
        let (matched, score) =
            search::match_with_intent(path, entry, &intent, &config.project_markers, keywords, now);
        if matched {
            matches.push((path.clone(), score));
        }
    }

    if !matches.is_empty() {
        matches.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap());
        return Some(matches[0].0.clone());
    }

    let mut fallbacks = if intent.project {
        let project_matches = search::fallback_project_search(config, &intent, 2);
        if project_matches.is_empty() {
            search::fallback_search(config, &intent, 2)
        } else {
            project_matches
        }
    } else {
        search::fallback_search(config, &intent, 2)
    };
    fallbacks = filter_removed_paths(fallbacks, &db);
    if !fallbacks.is_empty() {
        fallbacks.sort_by(|a, b| {
            let a_base = Path::new(a)
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .to_lowercase();
            let b_base = Path::new(b)
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .to_lowercase();
            let a_match = keywords.iter().all(|k| a_base.contains(&k.to_lowercase()));
            let b_match = keywords.iter().all(|k| b_base.contains(&k.to_lowercase()));
            b_match.cmp(&a_match)
        });
        let best = fallbacks.remove(0);
        add_path_with_behavior(best.clone(), config, false);
        return Some(best);
    }

    let typo_candidates = typo_db_matches(&db, &intent, config, now);
    if let Some(best) = typo_candidates.into_iter().next() {
        return Some(best);
    }

    None
}

fn get_all_matches(keywords: &[String], config: &config::Config) -> Vec<String> {
    if keywords.is_empty() {
        return Vec::new();
    }

    let db = db::load_db();
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs_f64();
    let intent = search::parse_intent(keywords, config);

    let mut matches = Vec::new();
    for (path, entry) in &db {
        let parts: Vec<&str> = path.split(std::path::MAIN_SEPARATOR).collect();
        if parts.iter().any(|part| config.exclude_list.contains(*part)) || entry.removed {
            continue;
        }

        let (matched, score) =
            search::match_with_intent(path, entry, &intent, &config.project_markers, keywords, now);
        if matched {
            matches.push((path.clone(), score));
        }
    }

    matches.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
    let mut results: Vec<String> = matches.into_iter().map(|m| m.0).collect();

    let mut fallbacks = if intent.project {
        search::fallback_project_search(config, &intent, 10)
    } else {
        Vec::new()
    };
    fallbacks.extend(search::fallback_search(config, &intent, 10));
    for f in filter_removed_paths(fallbacks, &db) {
        if !results.contains(&f) {
            results.push(f);
        }
    }

    if results.is_empty() {
        results = typo_db_matches(&db, &intent, config, now);
    }

    results
}

fn print_section(
    title: &str,
    items: &[(String, f64, db::Entry)],
    shown: &mut std::collections::HashSet<String>,
) {
    let mut count = 0;
    let mut has_title = false;
    for (p, _, _) in items {
        if count >= 5 {
            break;
        }
        if !shown.contains(p) {
            if !has_title {
                println!("\n{}", title.cyan());
                has_title = true;
            }
            println!("  - {}", p);
            shown.insert(p.clone());
            count += 1;
        }
    }
}

type RankedSections = (
    Vec<(String, f64, db::Entry)>,
    Vec<(String, f64, db::Entry)>,
    Vec<(String, f64, db::Entry)>,
);

fn ranked_sections(db: std::collections::HashMap<String, db::Entry>, now: f64) -> RankedSections {
    let all_paths: Vec<_> = db
        .into_iter()
        .map(|(p, e)| {
            let score = db::get_score(&e, now);
            (p, score, e)
        })
        .collect();

    let mut projects: Vec<_> = all_paths
        .iter()
        .filter(|(_, _, e)| e.is_project)
        .cloned()
        .collect();
    projects.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));

    let mut recent = all_paths.clone();
    recent.sort_by(|a, b| {
        b.2.last_access
            .partial_cmp(&a.2.last_access)
            .unwrap_or(std::cmp::Ordering::Equal)
    });

    let mut frequent = all_paths.clone();
    frequent.sort_by(|a, b| {
        b.2.score
            .partial_cmp(&a.2.score)
            .unwrap_or(std::cmp::Ordering::Equal)
    });

    (projects, recent, frequent)
}

fn list_command(_config: &config::Config) {
    let db = db::load_db();
    if db.is_empty() {
        return;
    }
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs_f64();

    let (projects, recent, frequent) = ranked_sections(db, now);

    let mut shown = std::collections::HashSet::new();
    print_section("[Suggested Projects]", &projects, &mut shown);
    print_section("[Recent Paths]", &recent, &mut shown);
    print_section("[Frequent Paths]", &frequent, &mut shown);
    println!();
}

use dialoguer::{theme::ColorfulTheme, Select};

fn interactive_command(keywords: Vec<String>, config: &config::Config) {
    let db = db::load_db();
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs_f64();

    let valid_keywords: Vec<String> = keywords
        .into_iter()
        .filter(|k| !k.trim().is_empty())
        .collect();

    let mut display_items = Vec::new();
    let mut actual_paths = Vec::new();

    if valid_keywords.is_empty() {
        if db.is_empty() {
            std::process::exit(1);
        }

        let (projects, recent, frequent) = ranked_sections(db, now);

        let mut seen = std::collections::HashSet::new();
        for (p, _, _) in projects.iter().take(5) {
            if !seen.contains(p) {
                display_items.push(format!("{} {}", "[Project]".cyan(), p));
                actual_paths.push(p.clone());
                seen.insert(p.clone());
            }
        }
        for (p, _, _) in recent.iter().take(5) {
            if !seen.contains(p) {
                display_items.push(format!("{}  {}", "[Recent] ".blue(), p));
                actual_paths.push(p.clone());
                seen.insert(p.clone());
            }
        }
        for (p, _, _) in frequent.iter().take(5) {
            if !seen.contains(p) {
                display_items.push(format!("{} {}", "[Freq]   ".yellow(), p));
                actual_paths.push(p.clone());
                seen.insert(p.clone());
            }
        }
    } else {
        let matches = get_all_matches(&valid_keywords, config);
        if matches.len() == 1 {
            print_preview(&matches[0], config);
            println!("{}", matches[0]);
            add_path(matches[0].clone(), config);
            return;
        }
        for p in matches {
            display_items.push(p.clone());
            actual_paths.push(p);
        }
    }

    if actual_paths.is_empty() {
        std::process::exit(1);
    }

    let selection = Select::with_theme(&ColorfulTheme::default())
        .with_prompt("Select directory")
        .default(0)
        .items(&display_items)
        .max_length(5)
        .interact_opt();

    if let Ok(Some(index)) = selection {
        let selected = &actual_paths[index];
        print_preview(selected, config);
        println!("{}", selected);
        add_path(selected.clone(), config);
    } else {
        std::process::exit(0);
    }
}

fn explore_command(keywords: Vec<String>, config: &config::Config) {
    let current_dir = match std::env::current_dir() {
        Ok(dir) => dir,
        Err(e) => {
            eprintln!("Error getting current directory: {}", e);
            std::process::exit(1);
        }
    };

    let entries = match fs::read_dir(&current_dir) {
        Ok(e) => e,
        Err(e) => {
            eprintln!("Error reading directory: {}", e);
            std::process::exit(1);
        }
    };

    let valid_keywords: Vec<String> = keywords
        .into_iter()
        .filter(|k| !k.trim().is_empty())
        .map(|k| k.to_lowercase())
        .collect();

    let mut subdirs = Vec::new();
    for entry in entries.flatten() {
        if let Ok(ft) = entry.file_type() {
            if ft.is_dir() {
                let name = entry.file_name().to_string_lossy().into_owned();
                // Skip hidden directories and excluded directories
                if name.starts_with('.') || config.exclude_list.contains(&name) {
                    continue;
                }

                // Filter by keywords if provided
                if !valid_keywords.is_empty() {
                    let name_lower = name.to_lowercase();
                    if !valid_keywords.iter().all(|k| name_lower.contains(k)) {
                        continue;
                    }
                }

                subdirs.push(name);
            }
        }
    }

    subdirs.sort_by_key(|a| a.to_lowercase());

    let mut display_items = Vec::new();
    let mut actual_paths = Vec::new();

    // Add parent directory option if current directory has a parent and no keywords filtering
    if valid_keywords.is_empty() && current_dir.parent().is_some() {
        display_items.push(format!("{} {}", "📁".blue(), ".. (Parent directory)".dimmed()));
        actual_paths.push("..".to_string());
    }

    for dir_name in &subdirs {
        display_items.push(format!("{} {}", "📁".blue(), dir_name.bold()));
        let full_path = current_dir.join(dir_name);
        actual_paths.push(full_path.to_string_lossy().into_owned());
    }

    if actual_paths.is_empty() {
        if !valid_keywords.is_empty() {
            eprintln!(
                "No subdirectories matching '{}' in {}",
                valid_keywords.join(" "),
                current_dir.display()
            );
        } else {
            eprintln!("No subdirectories found in {}", current_dir.display());
        }
        std::process::exit(1);
    }

    let selection = Select::with_theme(&ColorfulTheme::default())
        .with_prompt("Select directory")
        .default(0)
        .items(&display_items)
        .max_length(10)
        .interact_opt();

    if let Ok(Some(index)) = selection {
        let selected = &actual_paths[index];
        if selected == ".." {
            println!("..");
        } else {
            print_preview(selected, config);
            println!("{}", selected);
            add_path(selected.clone(), config);
        }
    } else {
        std::process::exit(0);
    }
}

const REPO_URL: &str = "https://github.com/Pheem49/Proton-T.git";

fn build_update_args(git: bool, force: bool) -> Vec<&'static str> {
    let mut args = vec!["install"];
    if force {
        args.push("--force");
    }
    if git {
        args.push("--git");
        args.push(REPO_URL);
    } else {
        args.push("proton-t");
    }
    args
}

#[cfg(windows)]
fn prepare_windows_self_replace() -> Option<(PathBuf, PathBuf)> {
    let exe = std::env::current_exe().ok()?;
    let backup = exe.with_extension("exe.old");
    let _ = fs::remove_file(&backup);
    if fs::rename(&exe, &backup).is_ok() {
        Some((exe, backup))
    } else {
        None
    }
}

#[cfg(windows)]
fn restore_windows_self_replace_if_missing(backup: Option<(PathBuf, PathBuf)>) {
    if let Some((exe, backup_path)) = backup {
        if !exe.exists() {
            let _ = fs::rename(&backup_path, &exe);
        }
    }
}

fn update_command(git: bool, force: bool) {
    let current_version = env!("CARGO_PKG_VERSION");
    let source = if git { "GitHub (main)" } else { "crates.io" };

    println!(
        "{} proton-t (current: v{}) from {}...",
        "Updating".cyan().bold(),
        current_version,
        source.yellow()
    );

    let args = build_update_args(git, force);

    #[cfg(windows)]
    let backup_exe = prepare_windows_self_replace();

    let status = std::process::Command::new("cargo").args(&args).status();

    match status {
        Ok(exit) if exit.success() => {
            #[cfg(windows)]
            restore_windows_self_replace_if_missing(backup_exe);

            let new_version = std::process::Command::new("proton-t")
                .arg("--version")
                .output()
                .ok()
                .filter(|o| o.status.success())
                .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string());

            match new_version {
                Some(ver) if !ver.is_empty() => {
                    println!("{} Now running: {}", "Done!".green().bold(), ver.cyan());
                }
                _ => {
                    println!("{} proton-t has been updated.", "Done!".green().bold());
                }
            }
        }
        Ok(exit) => {
            #[cfg(windows)]
            restore_windows_self_replace_if_missing(backup_exe);

            eprintln!(
                "{} cargo install exited with status {}.",
                "Update failed:".red().bold(),
                exit
            );
            std::process::exit(exit.code().unwrap_or(1));
        }
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            #[cfg(windows)]
            restore_windows_self_replace_if_missing(backup_exe);

            eprintln!(
                "{} 'cargo' was not found in your PATH. Install Rust/Cargo or re-run the install script.",
                "Error:".red().bold()
            );
            std::process::exit(1);
        }
        Err(err) => {
            #[cfg(windows)]
            restore_windows_self_replace_if_missing(backup_exe);

            eprintln!("{} Failed to run cargo: {}", "Error:".red().bold(), err);
            std::process::exit(1);
        }
    }
}

fn main() {
    let cli = Cli::parse();
    let config = config::get_config();

    match cli.command {
        Commands::Add { path } => {
            add_path(path, &config);
        }
        Commands::Query { keywords } => {
            if let Some(res) = query_paths(&keywords, &config) {
                println!("{}", res);
            } else {
                std::process::exit(1);
            }
        }
        Commands::List => {
            list_command(&config);
        }
        Commands::Interactive { keywords } => {
            interactive_command(keywords, &config);
        }
        Commands::Explore { keywords } => {
            explore_command(keywords, &config);
        }
        Commands::Remove { path } => {
            let canonical = fs::canonicalize(&path).ok();
            let mut found = false;
            db::with_locked_db(config.max_entries, |db| {
                if let Some(abs_path) = &canonical {
                    let p_str = abs_path.to_string_lossy().into_owned();
                    let was_project = db
                        .get(&p_str)
                        .map(|entry| entry.is_project)
                        .unwrap_or_else(|| is_project(&p_str, &config.project_markers));
                    db.insert(
                        p_str,
                        db::Entry {
                            score: 0.0,
                            last_access: 0.0,
                            is_project: was_project,
                            removed: true,
                        },
                    );
                    found = true;
                    true
                } else if let Some(entry) = db.get_mut(&path) {
                    entry.score = 0.0;
                    entry.last_access = 0.0;
                    entry.removed = true;
                    found = true;
                    true
                } else {
                    false
                }
            });

            if found {
                println!("{} '{}' from database.", "Removed".green(), path);
            } else {
                println!("{} '{}' not found in database.", "Path".yellow(), path);
                std::process::exit(1);
            }
        }
        Commands::Clean => {
            let mut count = 0;
            db::with_locked_db(config.max_entries, |db| {
                let mut to_remove = Vec::new();
                for path in db.keys() {
                    if !Path::new(path).is_dir() {
                        to_remove.push(path.clone());
                    }
                }
                count = to_remove.len();
                for path in to_remove {
                    db.remove(&path);
                }
                count > 0
            });
            println!(
                "{} {} invalid paths from the database.",
                "Cleaned".green(),
                count
            );
        }
        Commands::Save { alias, path } => {
            let target = path.unwrap_or_else(|| {
                std::env::current_dir()
                    .map(|p| p.to_string_lossy().into_owned())
                    .unwrap_or_default()
            });
            let abs_path = match fs::canonicalize(&target) {
                Ok(p) if p.is_dir() => p.to_string_lossy().into_owned(),
                _ => {
                    eprintln!("{} '{}' is not a valid directory.", "Error:".red(), target);
                    std::process::exit(1);
                }
            };
            let alias_key = alias.to_lowercase();
            bookmarks::with_locked_bookmarks(|marks| {
                marks.insert(alias_key.clone(), abs_path.clone());
                true
            });
            println!("{} '{}' -> {}", "Saved".green(), alias, abs_path);
        }
        Commands::Unsave { alias } => {
            let alias_key = alias.to_lowercase();
            let mut found = false;
            bookmarks::with_locked_bookmarks(|marks| {
                found = marks.remove(&alias_key).is_some();
                found
            });
            if found {
                println!("{} bookmark '{}'.", "Removed".green(), alias);
            } else {
                println!("{} '{}' not found in bookmarks.", "Bookmark".yellow(), alias);
                std::process::exit(1);
            }
        }
        Commands::Bookmarks => {
            let mut marks: Vec<_> = bookmarks::load_bookmarks().into_iter().collect();
            if marks.is_empty() {
                println!(
                    "No bookmarks saved yet. Use '{}' to add one.",
                    "proton-t save <alias> [path]".cyan()
                );
                return;
            }
            marks.sort_by(|a, b| a.0.cmp(&b.0));
            println!("\n{}", "[Bookmarks]".cyan());
            for (alias, path) in marks {
                println!("  {} -> {}", alias.yellow(), path);
            }
            println!();
        }
        Commands::Complete { keywords } => {
            // The last keyword is the word the shell is currently completing.
            // Shell completion expects candidates to share a *prefix* with
            // it (so it can fill in the rest); the query engine's fuzzy/
            // substring matching doesn't guarantee that (e.g. a folder named
            // "Video DownloadHelper" fuzzy-matches "down" without starting
            // with it), which breaks Tab's fill-in behavior. Filter down to
            // genuine prefix matches here, after using the same matching
            // pipeline as `query`/`interactive` to rank and discover candidates.
            let prefix = keywords.last().map(|k| k.to_lowercase());
            let results = get_all_matches(&keywords, &config);
            let mut seen = std::collections::HashSet::new();
            for path in results {
                if let Some(name) = Path::new(&path).file_name() {
                    let name_str = name.to_string_lossy().to_string();
                    let matches_prefix = prefix
                        .as_ref()
                        .map(|p| name_str.to_lowercase().starts_with(p))
                        .unwrap_or(true);
                    if matches_prefix && !seen.contains(&name_str) {
                        println!("{}", name_str);
                        seen.insert(name_str);
                    }
                }
            }
        }
        Commands::HistoryAdd { cwd, command } => {
            if config.autosuggestions {
                history::record_command(&command, cwd.as_deref(), config.max_history_entries);
            }
        }
        Commands::Suggest { cwd, prefix } => {
            if let Some(suggestion) = suggest_command(&prefix, cwd.as_deref(), &config) {
                println!("{}", suggestion);
            }
        }
        Commands::Init { shell } => {
            match shell.to_lowercase().as_str() {
                "bash" | "zsh" => {
                    print!("{}", include_str!("../shell_init.sh"));
                }
                "fish" => {
                    print!("{}", include_str!("../init.fish"));
                }
                "powershell" | "pwsh" => {
                    print!("{}", include_str!("../init.ps1"));
                }
                _ => {
                    eprintln!("Error: Unsupported shell '{}'. Supported shells: bash, zsh, fish, powershell", shell);
                    std::process::exit(1);
                }
            }
        }
        Commands::Update { git, force } => {
            update_command(git, force);
        }
    }
}

fn suggest_t_command(prefix: &str, now: f64) -> Option<String> {
    let arg = prefix.strip_prefix("t ")?;
    if arg.is_empty() || arg.contains(char::is_whitespace) {
        return None;
    }

    let mut bookmark_matches: Vec<String> = bookmarks::load_bookmarks()
        .into_keys()
        .filter(|alias| alias.len() > arg.len() && alias.starts_with(arg))
        .collect();
    bookmark_matches.sort();
    if let Some(alias) = bookmark_matches.into_iter().next() {
        return Some(format!("t {}", alias));
    }

    let db = db::load_db();
    let mut best: Option<(String, f64)> = None;
    for (path, entry) in &db {
        if entry.removed {
            continue;
        }
        if let Some(name) = Path::new(path).file_name().and_then(|n| n.to_str()) {
            if name.len() > arg.len() && name.starts_with(arg) {
                let score = db::get_score(entry, now);
                if best.as_ref().map(|(_, s)| score > *s).unwrap_or(true) {
                    best = Some((name.to_string(), score));
                }
            }
        }
    }

    best.map(|(name, _)| format!("t {}", name))
}

fn suggest_command(prefix: &str, cwd: Option<&str>, config: &config::Config) -> Option<String> {
    if !config.autosuggestions || prefix.is_empty() || prefix.trim().is_empty() {
        return None;
    }

    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs_f64();

    let hist = history::load_history();
    if let Some(found) = history::suggest_from_history(prefix, cwd, &hist, now) {
        return Some(found);
    }

    if let Some(found) = suggest_t_command(prefix, now) {
        return Some(found);
    }

    history::suggest_from_shell_history_files(prefix)
}

#[cfg(test)]
mod tests {
    use super::{build_update_args, filter_removed_paths, typo_db_matches, REPO_URL};
    use crate::config::Config;
    use crate::db::Entry;
    use crate::search::parse_intent;
    use std::collections::HashMap;
    use std::fs;
    use std::time::{SystemTime, UNIX_EPOCH};

    #[test]
    fn removed_paths_are_filtered_from_candidates() {
        let entries = HashMap::from([
            (
                "/tmp/skip".to_string(),
                Entry {
                    score: 0.0,
                    last_access: 0.0,
                    is_project: false,
                    removed: true,
                },
            ),
            (
                "/tmp/keep".to_string(),
                Entry {
                    score: 1.0,
                    last_access: 1.0,
                    is_project: false,
                    removed: false,
                },
            ),
        ]);

        let filtered = filter_removed_paths(
            vec!["/tmp/keep".to_string(), "/tmp/skip".to_string()],
            &entries,
        );

        assert_eq!(filtered, vec!["/tmp/keep".to_string()]);
    }

    #[test]
    fn typo_db_matches_prefers_basename_and_lower_distance_and_respects_flag() {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("time should move forward")
            .as_nanos();
        let root = std::env::temp_dir().join(format!("proton_t_typo_db_{nonce}"));
        let base_dir = root.join("webgodot");
        let child_dir = base_dir.join("src");
        let distant_dir = root.join("webgodott2");
        fs::create_dir_all(&child_dir).expect("create child dir");
        fs::create_dir_all(&distant_dir).expect("create distant dir");

        let base_str = base_dir.to_string_lossy().into_owned();
        let child_str = child_dir.to_string_lossy().into_owned();
        let distant_str = distant_dir.to_string_lossy().into_owned();

        let entries = HashMap::from([
            (
                child_str.clone(),
                Entry {
                    score: 100.0,
                    last_access: 100.0,
                    is_project: false,
                    removed: false,
                },
            ),
            (
                base_str.clone(),
                Entry {
                    score: 1.0,
                    last_access: 100.0,
                    is_project: false,
                    removed: false,
                },
            ),
            (
                distant_str.clone(),
                Entry {
                    score: 500.0,
                    last_access: 100.0,
                    is_project: false,
                    removed: false,
                },
            ),
        ]);

        let config = Config::default();
        let intent = parse_intent(&["weagodot".to_string()], &config);
        let results = typo_db_matches(&entries, &intent, &config, 100.0);
        // base_dir has dist=1 & basename_match=1, beating child_dir (dist=1, basename_match=0)
        // and distant_dir (dist=3 -> rejected).
        assert_eq!(results, vec![base_str.clone(), child_str]);

        // Disabled via config
        let disabled_cfg = Config {
            typo_tolerance: false,
            ..Config::default()
        };
        assert!(typo_db_matches(&entries, &intent, &disabled_cfg, 100.0).is_empty());

        fs::remove_dir_all(root).expect("cleanup temp dir");
    }

    #[test]
    fn build_update_args_supports_crates_io_git_and_force() {
        assert_eq!(build_update_args(false, false), vec!["install", "proton-t"]);
        assert_eq!(
            build_update_args(false, true),
            vec!["install", "--force", "proton-t"]
        );
        assert_eq!(
            build_update_args(true, false),
            vec!["install", "--git", REPO_URL]
        );
        assert_eq!(
            build_update_args(true, true),
            vec!["install", "--force", "--git", REPO_URL]
        );
    }
}
