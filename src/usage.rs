//! Per-target open counters and calculator memory persisted next to the
//! configuration file.
//!
//! Counts are keyed by a normalized (lowercased, backslash-separated) full
//! executable path, plus reserved keys for the built-in Settings and
//! Calculator targets. The calculator's last expression/result is stored in
//! the same file as a `calc<TAB>expr<TAB>result` line.
//! Persistence is best-effort: a read-only directory must never prevent the
//! launcher from working, it just disables ranking memory.

use std::collections::HashMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

/// Reserved key for the synthetic Settings target; cannot collide with an
/// executable path (which always contains a drive/root separator).
pub const SETTINGS_KEY: &str = "::settings";

/// Reserved key for the synthetic Calculator target.
pub const CALC_KEY: &str = "::calculator";

const CALC_RECORD_PREFIX: &str = "calc\t";

fn sanitize_field(s: &str) -> String {
    s.chars()
        .map(|c| {
            if matches!(c, '\t' | '\n' | '\r') {
                ' '
            } else {
                c
            }
        })
        .collect()
}

/// Normalize a path into its case-insensitive lookup key.
pub fn path_key(path: &Path) -> String {
    path.to_string_lossy().replace('/', "\\").to_lowercase()
}

/// File storing usage counts for a given config path (`foo.ini` -> `foo.usage`).
pub fn usage_path_for_config(config_path: &Path) -> PathBuf {
    config_path.with_extension("usage")
}

#[derive(Debug, Clone, Default)]
pub struct UsageStats {
    path: Option<PathBuf>,
    counts: HashMap<String, u64>,
    /// Last successful calculator result: `(expression, formatted value)`.
    calc: Option<(String, String)>,
}

impl UsageStats {
    /// In-memory store with no persistence; used by `--bench` and tests.
    pub fn empty() -> Self {
        Self::default()
    }

    /// Load counts and calculator memory from `path`. Missing or malformed
    /// entries are ignored.
    pub fn load(path: PathBuf) -> Self {
        let mut counts: HashMap<String, u64> = HashMap::new();
        let mut calc = None;
        if let Ok(text) = fs::read_to_string(&path) {
            for line in text.lines() {
                let line = line.trim_end_matches('\r');
                if let Some(rest) = line.strip_prefix(CALC_RECORD_PREFIX) {
                    if let Some((expr, result)) = rest.split_once('\t') {
                        if !expr.is_empty() && !result.is_empty() {
                            calc = Some((expr.to_string(), result.to_string()));
                        }
                    }
                    continue;
                }
                let Some((count_str, key)) = line.split_once('\t') else {
                    continue;
                };
                let Ok(count) = count_str.parse::<u64>() else {
                    continue;
                };
                if key.is_empty() {
                    continue;
                }
                let entry = counts.entry(key.to_string()).or_insert(0);
                *entry = (*entry).saturating_add(count);
            }
        }
        Self {
            path: Some(path),
            counts,
            calc,
        }
    }

    pub fn count_for_key(&self, key: &str) -> u64 {
        self.counts.get(key).copied().unwrap_or(0)
    }

    pub fn count_for_path(&self, path: &Path) -> u64 {
        self.count_for_key(&path_key(path))
    }

    pub fn count_for_settings(&self) -> u64 {
        self.count_for_key(SETTINGS_KEY)
    }

    pub fn count_for_calc(&self) -> u64 {
        self.count_for_key(CALC_KEY)
    }

    /// Last successful calculator expression and formatted result.
    pub fn last_calc(&self) -> Option<(&str, &str)> {
        self.calc
            .as_ref()
            .map(|(expr, result)| (expr.as_str(), result.as_str()))
    }

    /// Increment a target by key and persist immediately.
    pub fn increment_key(&mut self, key: &str) -> u64 {
        let value = self.counts.get(key).copied().unwrap_or(0).saturating_add(1);
        self.counts.insert(key.to_string(), value);
        let _ = self.save();
        value
    }

    pub fn increment_path(&mut self, path: &Path) -> u64 {
        self.increment_key(&path_key(path))
    }

    pub fn increment_settings(&mut self) -> u64 {
        self.increment_key(SETTINGS_KEY)
    }

    /// Record a successful calculator copy: bump the count and remember the
    /// expression/result shown on the default launcher list.
    pub fn record_calc(&mut self, expr: &str, result: &str) -> u64 {
        self.calc = Some((sanitize_field(expr), sanitize_field(result)));
        self.increment_key(CALC_KEY)
    }

    /// Re-use the last calculator result from the launcher target list.
    pub fn bump_calc(&mut self) -> u64 {
        self.increment_key(CALC_KEY)
    }

    /// Persist sorted `count<TAB>key` lines and the calculator record.
    /// No-op for an in-memory store.
    pub fn save(&self) -> io::Result<()> {
        let Some(path) = &self.path else {
            return Ok(());
        };
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                fs::create_dir_all(parent)?;
            }
        }
        let mut keys: Vec<&String> = self.counts.keys().collect();
        keys.sort();
        let mut out = String::new();
        for key in keys {
            out.push_str(&format!("{}\t{}\n", self.counts[key], key));
        }
        if let Some((expr, result)) = &self.calc {
            out.push_str(CALC_RECORD_PREFIX);
            out.push_str(&sanitize_field(expr));
            out.push('\t');
            out.push_str(&sanitize_field(result));
            out.push('\n');
        }
        fs::write(path, out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "flashlauncher-usage-{tag}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn missing_file_loads_empty() {
        let dir = temp_dir("missing");
        let path = usage_path_for_config(&dir.join("flashlauncher.ini"));
        assert_eq!(path.file_name().unwrap(), "flashlauncher.usage");
        let stats = UsageStats::load(path);
        assert_eq!(stats.count_for_settings(), 0);
        assert_eq!(stats.count_for_path(Path::new(r"C:\Games\App.exe")), 0);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn increment_path_is_case_and_separator_insensitive_and_persists() {
        let dir = temp_dir("persist");
        let path = usage_path_for_config(&dir.join("custom.ini"));
        let mut stats = UsageStats::load(path.clone());
        assert_eq!(stats.increment_path(Path::new(r"C:\Games\App.exe")), 1);
        assert_eq!(stats.increment_path(Path::new("c:/games/app.exe")), 2);
        assert_eq!(stats.count_for_path(Path::new(r"c:\GAMES\APP.EXE")), 2);

        let reloaded = UsageStats::load(path);
        assert_eq!(reloaded.count_for_path(Path::new(r"C:\Games\App.exe")), 2);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn settings_counter_persists_independently() {
        let dir = temp_dir("settings");
        let path = usage_path_for_config(&dir.join("flashlauncher.ini"));
        let mut stats = UsageStats::load(path.clone());
        assert_eq!(stats.increment_settings(), 1);
        assert_eq!(stats.increment_settings(), 2);
        assert_eq!(stats.count_for_settings(), 2);
        assert_eq!(stats.count_for_path(Path::new(r"C:\::settings")), 0);
        let reloaded = UsageStats::load(path);
        assert_eq!(reloaded.count_for_settings(), 2);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn malformed_lines_are_ignored_and_duplicates_accumulate() {
        let dir = temp_dir("malformed");
        let path = usage_path_for_config(&dir.join("flashlauncher.ini"));
        fs::write(
            &path,
            "2\tc:\\games\\app.exe\nnot-a-line\nx\tc:\\bad.exe\n3\tc:\\games\\app.exe\n\n4\t\n",
        )
        .unwrap();
        let stats = UsageStats::load(path);
        assert_eq!(stats.count_for_path(Path::new(r"C:\Games\App.exe")), 5);
        assert_eq!(stats.count_for_settings(), 0);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn calculator_record_persists_expression_result_and_count() {
        let dir = temp_dir("calc");
        let path = usage_path_for_config(&dir.join("flashlauncher.ini"));
        let mut stats = UsageStats::load(path.clone());
        assert_eq!(stats.last_calc(), None);
        assert_eq!(stats.count_for_calc(), 0);

        assert_eq!(stats.record_calc("2+3*4", "14"), 1);
        assert_eq!(stats.last_calc(), Some(("2+3*4", "14")));
        assert_eq!(stats.bump_calc(), 2);

        let raw = fs::read_to_string(&path).unwrap();
        assert!(raw.contains("2\t::calculator"), "raw={raw:?}");
        assert!(raw.contains("calc\t2+3*4\t14"), "raw={raw:?}");

        let reloaded = UsageStats::load(path);
        assert_eq!(reloaded.count_for_calc(), 2);
        assert_eq!(reloaded.last_calc(), Some(("2+3*4", "14")));
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn calculator_record_sanitizes_tabs_and_ignores_malformed_records() {
        let dir = temp_dir("calc-malformed");
        let path = usage_path_for_config(&dir.join("flashlauncher.ini"));
        fs::write(
            &path,
            "calc\tmissing-result\ncalc\t\texpr\tresult\n2\t::calculator\n",
        )
        .unwrap();
        let mut stats = UsageStats::load(path.clone());
        assert_eq!(stats.last_calc(), None);
        assert_eq!(stats.count_for_calc(), 2);

        stats.record_calc("1+\t2", "3\n");
        assert_eq!(stats.last_calc(), Some(("1+ 2", "3 ")));
        let reloaded = UsageStats::load(path);
        assert_eq!(reloaded.last_calc(), Some(("1+ 2", "3 ")));
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn in_memory_store_counts_without_writing() {
        let mut stats = UsageStats::empty();
        assert_eq!(stats.increment_path(Path::new(r"C:\X\Y.exe")), 1);
        assert_eq!(stats.record_calc("1+1", "2"), 1);
        assert_eq!(stats.last_calc(), Some(("1+1", "2")));
        assert_eq!(stats.bump_calc(), 2);
        assert!(stats.save().is_ok());
    }
}
