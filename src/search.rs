use crate::config::Config;
use crate::db::{get_score, Entry};
use std::collections::{HashSet, VecDeque};
use std::fs;
use std::path::{Component, Path, PathBuf};
use std::time::{Duration, Instant};

pub struct Intent {
    pub recent: bool,
    pub project: bool,
    pub kws: Vec<String>,
    pub tags: Vec<String>,
}

pub fn parse_intent(keywords: &[String], config: &Config) -> Intent {
    let mut intent = Intent {
        recent: false,
        project: false,
        kws: Vec::new(),
        tags: Vec::new(),
    };

    for kw in keywords {
        let kw_lower = kw.to_lowercase();
        if ["last", "recent", "latest", "today"].contains(&kw_lower.as_str()) {
            intent.recent = true;
        } else if ["project", "app", "proj"].contains(&kw_lower.as_str()) {
            if keywords.len() > 1 {
                intent.project = true;
            } else {
                intent.kws.push(kw_lower);
            }
        } else {
            let mut mapped = false;
            for (tag, syns) in &config.tags {
                if syns.iter().any(|s| s == &kw_lower) || &kw_lower == tag {
                    for s in syns {
                        intent.tags.push(s.clone());
                    }
                    mapped = true;
                }
            }
            if !mapped {
                intent.kws.push(kw_lower);
            }
        }
    }
    intent
}

pub fn is_fuzzy_match(keywords: &[String], path: &str) -> bool {
    let path_lower = path.to_lowercase();
    for kw in keywords {
        let kw_lower = kw.to_lowercase();
        if path_lower.contains(&kw_lower) {
            continue;
        }
        let mut it = path_lower.chars();
        let matched = kw_lower
            .chars()
            .all(|k_char| it.by_ref().any(|p_char| p_char == k_char));
        if !matched {
            return false;
        }
    }
    true
}

pub fn match_with_intent(
    path: &str,
    entry: &Entry,
    intent: &Intent,
    project_markers: &[String],
    keywords: &[String],
    now: f64,
) -> (bool, f64) {
    if !intent.kws.is_empty()
        && !is_fuzzy_match(&intent.kws, path)
        && !is_fuzzy_match(keywords, path)
    {
        return (false, 0.0);
    }

    if !intent.tags.is_empty() {
        let path_lower = path.to_lowercase();
        if !intent.tags.iter().any(|t| path_lower.contains(t)) {
            return (false, 0.0);
        }
    }

    if intent.project
        && !entry.is_project
        && !path_has_project_marker(path, project_markers)
        && !path.to_lowercase().contains("project")
    {
        return (false, 0.0);
    }

    let mut score = get_score(entry, now);
    let basename = Path::new(path)
        .file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .to_lowercase();

    if !intent.kws.is_empty() {
        let mut all_match_basename = true;
        let mut exact_match = false;
        for k in &intent.kws {
            let k_lower = k.to_lowercase();
            if !basename.contains(&k_lower) {
                all_match_basename = false;
                break;
            }
            if basename == k_lower {
                exact_match = true;
            }
        }
        if all_match_basename {
            if exact_match {
                score *= 10000.0;
            } else {
                score *= 1000.0;
            }
        }
    }

    if intent.recent {
        let mut time_diff = now - entry.last_access;
        if time_diff < 1.0 {
            time_diff = 1.0;
        }
        score = (1.0 / time_diff) * 1e9;
    }

    (true, score)
}

fn max_typo_distance(char_len: usize) -> usize {
    match char_len {
        0..=2 => 0,
        3..=5 => 1,
        _ => 2,
    }
}

/// Computes the Optimal String Alignment (restricted Damerau-Levenshtein) edit
/// distance between two strings, returning `None` if it exceeds `max_dist`.
pub fn damerau_levenshtein_bounded(a: &str, b: &str, max_dist: usize) -> Option<usize> {
    let a_chars: Vec<char> = a.chars().collect();
    let b_chars: Vec<char> = b.chars().collect();
    let n = a_chars.len();
    let m = b_chars.len();

    if n.abs_diff(m) > max_dist {
        return None;
    }
    if n == 0 {
        return Some(m);
    }
    if m == 0 {
        return Some(n);
    }

    let mut prev_prev = vec![0usize; m + 1];
    let mut prev: Vec<usize> = (0..=m).collect();
    let mut curr = vec![0usize; m + 1];

    for i in 1..=n {
        curr[0] = i;
        let mut row_min = curr[0];
        for j in 1..=m {
            let cost = usize::from(a_chars[i - 1] != b_chars[j - 1]);
            let deletion = prev[j] + 1;
            let insertion = curr[j - 1] + 1;
            let substitution = prev[j - 1] + cost;
            let mut val = deletion.min(insertion).min(substitution);

            if i > 1
                && j > 1
                && a_chars[i - 1] == b_chars[j - 2]
                && a_chars[i - 2] == b_chars[j - 1]
            {
                val = val.min(prev_prev[j - 2] + 1);
            }

            curr[j] = val;
            if val < row_min {
                row_min = val;
            }
        }

        if row_min > max_dist {
            return None;
        }

        std::mem::swap(&mut prev_prev, &mut prev);
        std::mem::swap(&mut prev, &mut curr);
    }

    if prev[m] <= max_dist {
        Some(prev[m])
    } else {
        None
    }
}

fn is_subsequence(needle_lower: &str, haystack_lower: &str) -> bool {
    if haystack_lower.contains(needle_lower) {
        return true;
    }
    let mut it = haystack_lower.chars();
    needle_lower
        .chars()
        .all(|k_char| it.by_ref().any(|p_char| p_char == k_char))
}

fn typo_distance_for_segment(kw_lower: &str, segment_lower: &str) -> Option<usize> {
    if is_subsequence(kw_lower, segment_lower) {
        return Some(0);
    }

    let kw_len = kw_lower.chars().count();
    let max_dist = max_typo_distance(kw_len);
    if max_dist == 0 {
        return None;
    }

    let mut best = damerau_levenshtein_bounded(kw_lower, segment_lower, max_dist);

    for token in segment_lower.split(['-', '_', ' ', '.']) {
        if token.is_empty() || token == segment_lower {
            continue;
        }
        if token.chars().count() < 3 {
            continue;
        }
        if let Some(d) = damerau_levenshtein_bounded(kw_lower, token, max_dist) {
            best = Some(best.map_or(d, |cur| cur.min(d)));
            if best == Some(0) {
                break;
            }
        }
    }

    best
}

/// Typo-tolerant fallback matcher for DB entries using Damerau-Levenshtein
/// edit distance. Returns `(total_distance, basename_matches, score)`.
pub fn match_with_typo_intent(
    path: &str,
    entry: &Entry,
    intent: &Intent,
    project_markers: &[String],
    now: f64,
) -> Option<(usize, usize, f64)> {
    if intent.kws.is_empty() {
        return None;
    }

    if !intent.tags.is_empty() {
        let path_lower = path.to_lowercase();
        if !intent.tags.iter().any(|t| path_lower.contains(t)) {
            return None;
        }
    }

    if intent.project
        && !entry.is_project
        && !path_has_project_marker(path, project_markers)
        && !path.to_lowercase().contains("project")
    {
        return None;
    }

    let segments: Vec<String> = Path::new(path)
        .components()
        .filter_map(|c| match c {
            Component::Normal(os) => Some(os.to_string_lossy().to_lowercase()),
            _ => None,
        })
        .collect();

    let basename = segments.last()?;

    let mut total_distance = 0usize;
    let mut basename_matches = 0usize;

    for kw in &intent.kws {
        let kw_lower = kw.to_lowercase();
        let mut best_dist = typo_distance_for_segment(&kw_lower, basename);
        let mut matched_basename = best_dist.is_some();

        for seg in &segments[..segments.len().saturating_sub(1)] {
            if let Some(d) = typo_distance_for_segment(&kw_lower, seg) {
                match best_dist {
                    None => {
                        best_dist = Some(d);
                        matched_basename = false;
                    }
                    Some(cur) if d < cur => {
                        best_dist = Some(d);
                        matched_basename = false;
                    }
                    _ => {}
                }
            }
        }

        let dist = best_dist?;
        total_distance += dist;
        if matched_basename {
            basename_matches += 1;
        }
    }

    let mut score = get_score(entry, now);
    if intent.recent {
        let mut time_diff = now - entry.last_access;
        if time_diff < 1.0 {
            time_diff = 1.0;
        }
        score = (1.0 / time_diff) * 1e9;
    }

    Some((total_distance, basename_matches, score))
}

fn path_has_project_marker(path: &str, project_markers: &[String]) -> bool {
    let Ok(entries) = fs::read_dir(path) else {
        return false;
    };

    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if project_markers.contains(&name) {
            return true;
        }
    }

    false
}

fn expand_tilde(p: &str) -> PathBuf {
    if p.starts_with("~/") || p == "~" {
        if let Some(mut home) = dirs::home_dir() {
            if p == "~" {
                return home;
            }
            home.push(&p[2..]);
            return home;
        }
    }
    PathBuf::from(p)
}

#[cfg(unix)]
fn device_id(path: &Path) -> Option<u64> {
    use std::os::unix::fs::MetadataExt;
    fs::metadata(path).ok().map(|m| m.dev())
}

#[cfg(not(unix))]
fn device_id(_path: &Path) -> Option<u64> {
    None
}

#[cfg(unix)]
fn entry_device_id(entry: &fs::DirEntry) -> Option<u64> {
    use std::os::unix::fs::MetadataExt;
    entry.metadata().ok().map(|m| m.dev())
}

#[cfg(not(unix))]
fn entry_device_id(_entry: &fs::DirEntry) -> Option<u64> {
    None
}

fn is_same_device(root_dev: Option<u64>, entry_dev: Option<u64>) -> bool {
    match (root_dev, entry_dev) {
        (Some(r), Some(e)) => r == e,
        (Some(_), None) => false,
        (None, _) => true,
    }
}

fn normalized_search_roots(config: &Config) -> Vec<PathBuf> {
    config
        .search_roots
        .iter()
        .map(|r| {
            let expanded = expand_tilde(r);
            fs::canonicalize(&expanded).unwrap_or(expanded)
        })
        .filter(|p| p.is_dir())
        .collect()
}

fn fallback_timeout(config: &Config) -> Option<Duration> {
    if config.fallback_timeout_ms > 0 {
        Some(Duration::from_millis(config.fallback_timeout_ms))
    } else {
        None
    }
}

fn is_timed_out(start: Instant, timeout: Option<Duration>) -> bool {
    timeout.map(|t| start.elapsed() >= t).unwrap_or(false)
}

pub fn fallback_search(config: &Config, intent: &Intent, limit: usize) -> Vec<String> {
    let mut found_paths = Vec::new();
    let max_depth = config.max_fallback_depth;
    let roots = normalized_search_roots(config);
    let mut visited: HashSet<PathBuf> = HashSet::new();
    let start = Instant::now();
    let timeout = fallback_timeout(config);

    for root in roots {
        if is_timed_out(start, timeout) {
            break;
        }
        let root_dev = device_id(&root);
        let mut queue = VecDeque::from([(root, 0)]);

        while let Some((curr_dir, depth)) = queue.pop_front() {
            if is_timed_out(start, timeout) {
                return found_paths;
            }
            if depth > max_depth || !visited.insert(curr_dir.clone()) {
                continue;
            }
            if let Ok(entries) = fs::read_dir(&curr_dir) {
                for (idx, entry) in entries.flatten().enumerate() {
                    if idx % 64 == 63 && is_timed_out(start, timeout) {
                        return found_paths;
                    }
                    if let Ok(file_type) = entry.file_type() {
                        if !file_type.is_dir() {
                            continue;
                        }
                        let name = entry.file_name().to_string_lossy().into_owned();
                        if name.starts_with('.') || config.exclude_list.contains(&name) {
                            continue;
                        }
                        let path = entry.path();
                        let path_str = path.to_string_lossy().into_owned();
                        let path_lower = path_str.to_lowercase();
                        let keyword_match =
                            intent.kws.is_empty() || is_fuzzy_match(&intent.kws, &name);
                        let tag_match = intent.tags.is_empty()
                            || intent.tags.iter().any(|tag| path_lower.contains(tag));

                        if keyword_match && tag_match && !found_paths.contains(&path_str) {
                            found_paths.push(path_str);
                            if found_paths.len() >= limit {
                                return found_paths;
                            }
                        }

                        if depth < max_depth
                            && !visited.contains(&path)
                            && is_same_device(root_dev, entry_device_id(&entry))
                        {
                            queue.push_back((path, depth + 1));
                        }
                    }
                }
            }
        }
    }
    found_paths
}

pub fn fallback_project_search(config: &Config, intent: &Intent, limit: usize) -> Vec<String> {
    let mut found_paths = Vec::new();
    let max_depth = config.max_fallback_depth;
    let roots = normalized_search_roots(config);
    let mut visited: HashSet<PathBuf> = HashSet::new();
    let start = Instant::now();
    let timeout = fallback_timeout(config);

    for root in roots {
        if is_timed_out(start, timeout) {
            break;
        }
        let root_dev = device_id(&root);
        let mut queue = VecDeque::from([(root, 0)]);

        while let Some((curr_dir, depth)) = queue.pop_front() {
            if is_timed_out(start, timeout) {
                return found_paths;
            }
            if depth > max_depth || !visited.insert(curr_dir.clone()) {
                continue;
            }
            if let Ok(entries) = fs::read_dir(&curr_dir) {
                for (idx, entry) in entries.flatten().enumerate() {
                    if idx % 64 == 63 && is_timed_out(start, timeout) {
                        return found_paths;
                    }
                    if let Ok(file_type) = entry.file_type() {
                        if !file_type.is_dir() {
                            continue;
                        }

                        let name = entry.file_name().to_string_lossy().into_owned();
                        if name.starts_with('.') || config.exclude_list.contains(&name) {
                            continue;
                        }

                        let path = entry.path();
                        let path_str = path.to_string_lossy().into_owned();
                        let path_lower = path_str.to_lowercase();
                        let keyword_match =
                            intent.kws.is_empty() || is_fuzzy_match(&intent.kws, &name);
                        let tag_match = intent.tags.is_empty()
                            || intent.tags.iter().any(|tag| path_lower.contains(tag));

                        let need_dev_check = depth < max_depth || (keyword_match && tag_match);
                        let same_dev =
                            !need_dev_check || is_same_device(root_dev, entry_device_id(&entry));

                        if same_dev
                            && keyword_match
                            && tag_match
                            && !found_paths.contains(&path_str)
                            && path_has_project_marker(&path_str, &config.project_markers)
                        {
                            found_paths.push(path_str);
                            if found_paths.len() >= limit {
                                return found_paths;
                            }
                        }

                        if same_dev && depth < max_depth && !visited.contains(&path) {
                            queue.push_back((path, depth + 1));
                        }
                    }
                }
            }
        }
    }

    found_paths
}

#[cfg(test)]
mod tests {
    use super::{
        damerau_levenshtein_bounded, fallback_project_search, fallback_search, is_same_device,
        match_with_intent, match_with_typo_intent, parse_intent,
    };
    use crate::config::Config;
    use crate::db::Entry;
    use std::fs;
    use std::path::PathBuf;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn unique_temp_dir(name: &str) -> PathBuf {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("time should move forward")
            .as_nanos();
        std::env::temp_dir().join(format!("proton_t_{name}_{nonce}"))
    }

    #[test]
    fn project_intent_accepts_existing_project_markers() {
        let root = unique_temp_dir("project_match");
        let project_dir = root.join("workspace");
        fs::create_dir_all(&project_dir).expect("create project dir");
        fs::write(
            project_dir.join("Cargo.toml"),
            "[package]\nname = \"demo\"\n",
        )
        .expect("write marker");

        let entry = Entry {
            score: 1.0,
            last_access: 1.0,
            is_project: false,
            removed: false,
        };
        let intent = parse_intent(
            &["project".to_string(), "workspace".to_string()],
            &Config::default(),
        );
        let result = match_with_intent(
            &project_dir.to_string_lossy(),
            &entry,
            &intent,
            &["project".to_string()],
            &["project".to_string(), "workspace".to_string()],
            10.0,
        );

        assert!(result.0);

        fs::remove_dir_all(root).expect("cleanup temp dir");
    }

    #[test]
    fn fallback_project_search_discovers_project_directories() {
        let root = unique_temp_dir("project_fallback");
        let project_dir = root.join("service-api");
        fs::create_dir_all(&project_dir).expect("create project dir");
        fs::write(
            project_dir.join("Cargo.toml"),
            "[package]\nname = \"demo\"\n",
        )
        .expect("write marker");

        let config = Config {
            search_roots: vec![root.to_string_lossy().into_owned()],
            ..Config::default()
        };
        let intent = parse_intent(&["project".to_string(), "service".to_string()], &config);
        let matches = fallback_project_search(&config, &intent, 10);

        assert!(matches.contains(&project_dir.to_string_lossy().into_owned()));

        fs::remove_dir_all(root).expect("cleanup temp dir");
    }

    #[test]
    fn damerau_levenshtein_handles_edits_and_transpositions() {
        assert_eq!(damerau_levenshtein_bounded("weagodot", "webgodot", 2), Some(1));
        assert_eq!(damerau_levenshtein_bounded("prootn", "proton", 2), Some(1));
        assert_eq!(damerau_levenshtein_bounded("downlaods", "downloads", 2), Some(1));
        assert_eq!(damerau_levenshtein_bounded("prtoont", "proton-t", 2), Some(2));
        assert_eq!(damerau_levenshtein_bounded("weagodot", "proton-t", 2), None);
        assert_eq!(damerau_levenshtein_bounded("abc", "abcdef", 2), None);
    }

    #[test]
    fn typo_matcher_matches_one_or_two_typos_and_rejects_short_or_distant() {
        let entry = Entry {
            score: 5.0,
            last_access: 100.0,
            is_project: true,
            removed: false,
        };
        let cfg = Config::default();

        // Substitution typo in basename
        let intent = parse_intent(&["weagodot".to_string()], &cfg);
        let res = match_with_typo_intent(
            "/home/user/projects/webgodot",
            &entry,
            &intent,
            &cfg.project_markers,
            100.0,
        );
        assert!(res.is_some());
        let (dist, base_matches, _) = res.unwrap();
        assert_eq!(dist, 1);
        assert_eq!(base_matches, 1);

        // Transposition typo matching a hyphen-delimited token
        let intent = parse_intent(&["prootn".to_string()], &cfg);
        let res = match_with_typo_intent(
            "/home/user/vscode/Project/Proton-T",
            &entry,
            &intent,
            &cfg.project_markers,
            100.0,
        );
        assert!(res.is_some());
        let (dist, base_matches, _) = res.unwrap();
        assert_eq!(dist, 1);
        assert_eq!(base_matches, 1);

        // Multi-keyword typo (parent + basename)
        let intent = parse_intent(&["vscdoe".to_string(), "prootn".to_string()], &cfg);
        let res = match_with_typo_intent(
            "/home/user/vscode/Project/Proton-T",
            &entry,
            &intent,
            &cfg.project_markers,
            100.0,
        );
        assert!(res.is_some());
        let (dist, base_matches, _) = res.unwrap();
        assert_eq!(dist, 2);
        assert_eq!(base_matches, 1);

        // Too short (len <= 2) must not typo-match
        let intent = parse_intent(&["ab".to_string()], &cfg);
        assert!(match_with_typo_intent(
            "/home/user/ac",
            &entry,
            &intent,
            &cfg.project_markers,
            100.0,
        )
        .is_none());

        // Distant query must not match
        let intent = parse_intent(&["weagodot".to_string()], &cfg);
        assert!(match_with_typo_intent(
            "/home/user/vscode/Project/Proton-T",
            &entry,
            &intent,
            &cfg.project_markers,
            100.0,
        )
        .is_none());
    }

    #[test]
    fn same_device_helper_blocks_cross_device_and_missing_metadata() {
        assert!(is_same_device(Some(100), Some(100)));
        assert!(!is_same_device(Some(100), Some(200)));
        assert!(!is_same_device(Some(100), None));
        assert!(is_same_device(None, Some(200)));
        assert!(is_same_device(None, None));
    }

    #[test]
    fn fallback_search_deduplicates_overlapping_roots() {
        let root = unique_temp_dir("dedup_roots");
        let sub = root.join("Downloads");
        let target = sub.join("my-target-dir");
        fs::create_dir_all(&target).expect("create nested dirs");

        let config = Config {
            search_roots: vec![
                root.to_string_lossy().into_owned(),
                sub.to_string_lossy().into_owned(),
            ],
            ..Config::default()
        };
        let intent = parse_intent(&["my-target-dir".to_string()], &config);
        let matches = fallback_search(&config, &intent, 10);

        let canonical_target = fs::canonicalize(&target)
            .unwrap_or(target)
            .to_string_lossy()
            .into_owned();
        assert_eq!(matches, vec![canonical_target]);

        fs::remove_dir_all(root).expect("cleanup temp dir");
    }
}
