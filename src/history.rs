use crate::db::{locked_file, write_json_atomic};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

const MAX_COMMAND_LEN: usize = 500;
const MAX_CWDS_PER_COMMAND: usize = 16;

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct HistoryEntry {
    pub score: f64,
    pub last_access: f64,
    #[serde(default)]
    pub cwds: HashMap<String, f64>,
}

fn history_path() -> Option<PathBuf> {
    let mut path = dirs::home_dir()?;
    path.push(".proton_t_history.json");
    Some(path)
}

pub fn load_history() -> HashMap<String, HistoryEntry> {
    let Some(path) = history_path() else {
        return HashMap::new();
    };

    if !path.exists() {
        return HashMap::new();
    }

    match fs::read_to_string(&path) {
        Ok(content) => serde_json::from_str(&content).unwrap_or_default(),
        Err(_) => HashMap::new(),
    }
}

fn save_history(mut history: HashMap<String, HistoryEntry>, max_entries: usize) {
    let Some(path) = history_path() else {
        return;
    };

    if history.len() > max_entries {
        let now = now_secs();
        let mut items: Vec<(String, HistoryEntry)> = history.into_iter().collect();
        items.sort_by(|a, b| {
            let sb = command_score(&b.1, None, now);
            let sa = command_score(&a.1, None, now);
            sb.partial_cmp(&sa).unwrap_or(std::cmp::Ordering::Equal)
        });
        items.truncate(max_entries);
        history = items.into_iter().collect();
    }

    write_json_atomic(&path, &history);
}

fn now_secs() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs_f64()
}

/// Filters and normalizes a raw shell command before recording.
/// Commands starting with whitespace are skipped to respect shell privacy
/// conventions (e.g. `HISTCONTROL=ignorespace` / `HIST_IGNORE_SPACE`).
pub fn sanitize_command(raw: &str) -> Option<String> {
    if raw.starts_with(' ') || raw.starts_with('\t') {
        return None;
    }

    let trimmed = raw.trim_end_matches(&['\r', '\n', ' ', '\t'][..]);
    if trimmed.is_empty()
        || trimmed.len() > MAX_COMMAND_LEN
        || trimmed.contains('\n')
        || trimmed.contains('\r')
    {
        return None;
    }

    // Avoid polluting history with internal autosuggestion helper calls
    if trimmed.starts_with("proton-t history-add") || trimmed.starts_with("proton-t suggest") {
        return None;
    }

    Some(trimmed.to_string())
}

pub fn record_command(raw_cmd: &str, cwd: Option<&str>, max_entries: usize) {
    let Some(cmd) = sanitize_command(raw_cmd) else {
        return;
    };

    let now = now_secs();
    let _lock = locked_file(".proton_t_history.lock");
    let mut history = load_history();

    let entry = history.entry(cmd).or_insert_with(|| HistoryEntry {
        score: 0.0,
        last_access: now,
        cwds: HashMap::new(),
    });

    entry.score += 1.0;
    entry.last_access = now;

    if let Some(dir) = cwd.filter(|d| !d.is_empty()) {
        *entry.cwds.entry(dir.to_string()).or_insert(0.0) += 1.0;
        if entry.cwds.len() > MAX_CWDS_PER_COMMAND {
            let mut dirs_vec: Vec<(String, f64)> = entry.cwds.drain().collect();
            dirs_vec.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
            dirs_vec.truncate(MAX_CWDS_PER_COMMAND);
            entry.cwds = dirs_vec.into_iter().collect();
        }
    }

    save_history(history, max_entries);
}

pub fn command_score(entry: &HistoryEntry, cwd: Option<&str>, now: f64) -> f64 {
    let mut time_diff = now - entry.last_access;
    if time_diff < 0.0 {
        time_diff = 0.0;
    }
    // 1-week half-life decay, matching directory frecency
    let decay = (-time_diff / 604800.0).exp();
    let mut final_score = entry.score * decay;

    // Boost commands that have been executed in the current working directory
    if let Some(dir) = cwd {
        if let Some(&cwd_count) = entry.cwds.get(dir) {
            final_score *= 1.5 + (cwd_count.min(10.0) * 0.1);
        }
    }

    final_score
}

pub fn suggest_from_history(
    prefix: &str,
    cwd: Option<&str>,
    history: &HashMap<String, HistoryEntry>,
    now: f64,
) -> Option<String> {
    if prefix.is_empty() || prefix.trim().is_empty() {
        return None;
    }

    history
        .iter()
        .filter(|(cmd, _)| cmd.len() > prefix.len() && cmd.starts_with(prefix))
        .max_by(|(cmd_a, entry_a), (cmd_b, entry_b)| {
            let score_a = command_score(entry_a, cwd, now);
            let score_b = command_score(entry_b, cwd, now);
            score_a
                .partial_cmp(&score_b)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then_with(|| {
                    entry_a
                        .last_access
                        .partial_cmp(&entry_b.last_access)
                        .unwrap_or(std::cmp::Ordering::Equal)
                })
                .then_with(|| cmd_b.len().cmp(&cmd_a.len()))
        })
        .map(|(cmd, _)| cmd.clone())
}

/// Parses a single line from ~/.zsh_history or ~/.bash_history into the command text.
pub fn parse_shell_history_line(line: &str) -> Option<&str> {
    let trimmed = line.trim_end_matches(&['\r', '\n'][..]);
    if trimmed.is_empty() || trimmed.ends_with('\\') {
        return None;
    }

    // Zsh extended history format: ": 1700000000:0;git branch"
    if let Some(rest) = trimmed.strip_prefix(": ") {
        if let Some((_, cmd)) = rest.split_once(';') {
            if !cmd.is_empty() && !cmd.starts_with(' ') {
                return Some(cmd);
            }
            return None;
        }
    }

    if trimmed.starts_with(' ') || trimmed.starts_with('\t') {
        return None;
    }

    Some(trimmed)
}

fn suggest_from_file(path: &Path, prefix: &str) -> Option<String> {
    let bytes = fs::read(path).ok()?;
    let content = String::from_utf8_lossy(&bytes);

    for line in content.lines().rev() {
        if let Some(cmd) = parse_shell_history_line(line) {
            if cmd.len() > prefix.len() && cmd.starts_with(prefix) {
                return Some(cmd.to_string());
            }
        }
    }
    None
}

/// Fallback lookup in standard shell history files so autosuggestions work
/// immediately before proton-t builds up its own command history.
pub fn suggest_from_shell_history_files(prefix: &str) -> Option<String> {
    if prefix.is_empty() || prefix.trim().is_empty() {
        return None;
    }

    let mut candidates = Vec::new();
    if let Ok(histfile) = std::env::var("HISTFILE") {
        if !histfile.is_empty() {
            candidates.push(PathBuf::from(histfile));
        }
    }
    if let Some(home) = dirs::home_dir() {
        candidates.push(home.join(".zsh_history"));
        candidates.push(home.join(".bash_history"));
    }

    let mut checked = std::collections::HashSet::new();
    for path in candidates {
        if checked.insert(path.clone()) && path.is_file() {
            if let Some(found) = suggest_from_file(&path, prefix) {
                return Some(found);
            }
        }
    }

    None
}

#[cfg(test)]
mod tests {
    use super::{
        parse_shell_history_line, sanitize_command, suggest_from_history, HistoryEntry,
    };
    use std::collections::HashMap;

    #[test]
    fn sanitize_command_filters_leading_space_empty_and_multiline() {
        assert_eq!(sanitize_command("git branch\n"), Some("git branch".to_string()));
        assert_eq!(sanitize_command(" secret-cmd"), None);
        assert_eq!(sanitize_command("\tsecret-cmd"), None);
        assert_eq!(sanitize_command("   "), None);
        assert_eq!(sanitize_command("echo hi\necho bye"), None);
        assert_eq!(sanitize_command("proton-t suggest git"), None);
        assert_eq!(sanitize_command("proton-t history-add git"), None);
    }

    #[test]
    fn suggest_prefers_cwd_context_over_global_history() {
        let now = 1_700_000_000.0;
        let history = HashMap::from([
            (
                "git status".to_string(),
                HistoryEntry {
                    score: 5.0,
                    last_access: now - 10.0,
                    cwds: HashMap::from([("/other/repo".to_string(), 5.0)]),
                },
            ),
            (
                "git branch".to_string(),
                HistoryEntry {
                    score: 4.0,
                    last_access: now - 10.0,
                    cwds: HashMap::from([("/work/proton-t".to_string(), 4.0)]),
                },
            ),
        ]);

        assert_eq!(
            suggest_from_history("git", Some("/work/proton-t"), &history, now),
            Some("git branch".to_string())
        );
        assert_eq!(
            suggest_from_history("git", Some("/other/repo"), &history, now),
            Some("git status".to_string())
        );
    }

    #[test]
    fn suggest_requires_strictly_longer_prefix_match() {
        let now = 1_700_000_000.0;
        let history = HashMap::from([(
            "git".to_string(),
            HistoryEntry {
                score: 10.0,
                last_access: now,
                cwds: HashMap::new(),
            },
        )]);

        assert_eq!(suggest_from_history("git", None, &history, now), None);
        assert_eq!(
            suggest_from_history("gi", None, &history, now),
            Some("git".to_string())
        );
    }

    #[test]
    fn parse_shell_history_line_handles_zsh_and_bash_formats() {
        assert_eq!(
            parse_shell_history_line(": 1700000000:0;git branch"),
            Some("git branch")
        );
        assert_eq!(parse_shell_history_line("cargo test"), Some("cargo test"));
        assert_eq!(parse_shell_history_line(" secret"), None);
        assert_eq!(parse_shell_history_line(": 1700000000:0; secret"), None);
    }
}
