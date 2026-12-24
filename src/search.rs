//! Filtering, usage-based ranking, query classification (calculator / search)
//! and status-bar text formatting. Pure logic, unit-tested without GPUI.

use std::collections::HashSet;

use crate::calc::{CalcOutcome, evaluate_calc, format_calc_value};
use crate::scanner::ExeEntry;
use crate::usage::{CALC_KEY, SETTINGS_KEY, UsageStats, path_key};

/// Display name and searchable keyword of the built-in Settings target.
pub const SETTINGS_TARGET_NAME: &str = "Settings";
const SETTINGS_TARGET_LOWER: &str = "settings";

/// Display name of the built-in Calculator target shown on the default list.
pub const CALCULATOR_TARGET_NAME: &str = "Calculator";
const CALCULATOR_TARGET_LOWER: &str = "calculator";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RowKind {
    /// Built-in command opening the Settings window.
    Settings,
    /// Built-in recent Calculator target (default list, after first use).
    Calculator,
    /// Index into [`SearchIndex::entries`].
    Exe(usize),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Match {
    pub kind: RowKind,
    /// 0 = name prefix, 1 = name contains, 2 = relative path contains.
    pub score: u8,
    /// Persisted open count; primary sort key (descending).
    pub usage: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FilterResult {
    /// Total number of matching targets before `MaxResults` truncation.
    pub total: usize,
    /// Matches shown in the list (already truncated to `MaxResults`).
    pub matches: Vec<Match>,
}

impl FilterResult {
    pub fn empty() -> Self {
        Self {
            total: 0,
            matches: Vec::new(),
        }
    }
}

/// Precomputed lookup structures over a scan result.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SearchIndex {
    entries: Vec<ExeEntry>,
    exact_bases: HashSet<String>,
    usage_keys: Vec<String>,
}

impl SearchIndex {
    pub fn new(entries: Vec<ExeEntry>) -> Self {
        let mut exact_bases = HashSet::with_capacity(entries.len());
        let mut usage_keys = Vec::with_capacity(entries.len());
        for e in &entries {
            let lower = &e.lower_name;
            let base = lower.strip_suffix(".exe").unwrap_or(lower);
            exact_bases.insert(base.to_string());
            usage_keys.push(path_key(&e.full_path));
        }
        Self {
            entries,
            exact_bases,
            usage_keys,
        }
    }

    pub fn empty() -> Self {
        Self::default()
    }

    pub fn entries(&self) -> &[ExeEntry] {
        &self.entries
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// True when the input is exactly the base name (without `.exe`) of an
    /// entry in the index. Such input is a launch intent, not a calculation.
    pub fn has_exact_exe_base(&self, input: &str) -> bool {
        if input.is_empty() {
            return false;
        }
        let lower = input.to_lowercase();
        self.exact_bases.contains(&lower)
    }

    fn lower_name_for(&self, kind: RowKind) -> &str {
        match kind {
            RowKind::Settings => SETTINGS_TARGET_LOWER,
            RowKind::Calculator => CALCULATOR_TARGET_LOWER,
            RowKind::Exe(index) => self
                .entries
                .get(index)
                .map(|e| e.lower_name.as_str())
                .unwrap_or(""),
        }
    }

    /// Filter and rank targets (executables plus the built-in Settings target).
    ///
    /// * matching is case-insensitive: name prefix, name contains, relative
    ///   path contains; Settings matches its keyword the same way a file name
    ///   does (prefix / contains), never exact-only
    /// * empty query → every target
    /// * order: persisted open count descending, then match score, then
    ///   lowercase name; stable for identical keys
    /// * truncation to `max_results` happens after ranking
    pub fn filter(&self, query: &str, max_results: usize, usage: &UsageStats) -> FilterResult {
        let needle = query.to_lowercase();
        let mut matches: Vec<Match> = Vec::new();

        let settings_score = if needle.is_empty() || SETTINGS_TARGET_LOWER.starts_with(&needle) {
            Some(0)
        } else if SETTINGS_TARGET_LOWER.contains(&needle) {
            Some(1)
        } else {
            None
        };
        if let Some(score) = settings_score {
            matches.push(Match {
                kind: RowKind::Settings,
                score,
                usage: usage.count_for_key(SETTINGS_KEY),
            });
        }

        // The Calculator appears on the default list only after the user has
        // copied at least one result; it then ranks with every other target.
        let calc_usage = usage.count_for_key(CALC_KEY);
        if needle.is_empty() && calc_usage > 0 && usage.last_calc().is_some() {
            matches.push(Match {
                kind: RowKind::Calculator,
                score: 0,
                usage: calc_usage,
            });
        }

        for (index, e) in self.entries.iter().enumerate() {
            let score = if needle.is_empty() || e.lower_name.starts_with(&needle) {
                0
            } else if e.lower_name.contains(&needle) {
                1
            } else if e.lower_rel.contains(&needle) {
                2
            } else {
                continue;
            };
            matches.push(Match {
                kind: RowKind::Exe(index),
                score,
                usage: usage.count_for_key(&self.usage_keys[index]),
            });
        }
        let total = matches.len();
        matches.sort_by(|a, b| {
            b.usage
                .cmp(&a.usage)
                .then_with(|| a.score.cmp(&b.score))
                .then_with(|| self.lower_name_for(a.kind).cmp(self.lower_name_for(b.kind)))
        });
        matches.truncate(max_results);
        FilterResult { total, matches }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum QueryMode {
    /// Plain file search.
    Search,
    /// Recognized expression that evaluated to a value.
    CalcValue { value_bits: u64, formatted: String },
    /// Recognized expression with an error.
    CalcError { zh: &'static str, en: &'static str },
}

/// Decide how the current input should be interpreted.
///
/// Precedence: exact EXE base name > calculator > search. The Settings target
/// is an ordinary search result, not a special query mode.
pub fn classify_query(index: &SearchIndex, input: &str) -> QueryMode {
    if index.has_exact_exe_base(input) {
        return QueryMode::Search;
    }
    match evaluate_calc(input) {
        CalcOutcome::NotExpression => QueryMode::Search,
        CalcOutcome::Value(v) => QueryMode::CalcValue {
            value_bits: v.to_bits(),
            formatted: format_calc_value(v),
        },
        CalcOutcome::Error(e) => QueryMode::CalcError { zh: e.zh, en: e.en },
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StatusKind {
    Normal,
    CalcValue,
    CalcError,
}

pub struct StatusContext<'a> {
    pub mode: &'a QueryMode,
    pub filter: &'a FilterResult,
    pub selected_rel: Option<&'a str>,
    pub selected_settings: bool,
    pub selected_calculator: bool,
    pub scanning: bool,
    pub has_entries: bool,
    pub hotkey: &'a str,
    pub dirs_label: &'a str,
    pub copied: bool,
    pub note: &'a str,
}

const FULL_SPACE: &str = "\u{3000}";

/// Build the status bar text and its color class.
pub fn build_status(ctx: &StatusContext<'_>) -> (String, StatusKind) {
    match ctx.mode {
        QueryMode::CalcValue { formatted, .. } => {
            let mut t = format!("= {formatted}");
            if !ctx.note.is_empty() {
                t.push_str(FULL_SPACE);
                t.push('(');
                t.push_str(ctx.note);
                t.push(')');
            }
            t.push_str(FULL_SPACE);
            t.push_str(FULL_SPACE);
            t.push_str(if ctx.copied {
                "已复制到剪贴板"
            } else {
                "Enter 复制结果"
            });
            t.push_str(FULL_SPACE);
            t.push_str(FULL_SPACE);
            t.push_str("Esc 关闭");
            (t, StatusKind::CalcValue)
        }
        QueryMode::CalcError { zh, .. } => (
            format!("表达式错误：{zh}{FULL_SPACE}{FULL_SPACE}Esc 关闭"),
            StatusKind::CalcError,
        ),
        QueryMode::Search => {
            if ctx.filter.total == 0 {
                if ctx.scanning && !ctx.has_entries {
                    return (
                        format!("正在扫描 {}{FULL_SPACE}…", ctx.dirs_label),
                        StatusKind::Normal,
                    );
                }
                if ctx.has_entries {
                    return ("没有匹配的 EXE".to_string(), StatusKind::Normal);
                }
                return (
                    format!("在 {} 中没有找到 EXE", ctx.dirs_label),
                    StatusKind::Normal,
                );
            }

            let shown = ctx.filter.matches.len();
            let mut extra = String::new();
            if ctx.filter.total > shown {
                extra.push_str(&format!(
                    "{FULL_SPACE}(前 {shown} / {} 项)",
                    ctx.filter.total
                ));
            }
            let enter_hint = if ctx.selected_settings {
                "Enter 打开设置"
            } else if ctx.selected_calculator {
                if ctx.copied {
                    "已复制到剪贴板"
                } else {
                    "Enter 复制结果"
                }
            } else {
                "Enter 启动"
            };
            extra.push_str(&format!(
                "{FULL_SPACE}{} 呼出{FULL_SPACE}↑↓ 选择{FULL_SPACE}{enter_hint}{FULL_SPACE}Esc 关闭",
                ctx.hotkey
            ));

            let mut text = ctx.selected_rel.unwrap_or("").to_string();
            if !ctx.note.is_empty() {
                text.push_str(FULL_SPACE);
                text.push('(');
                text.push_str(ctx.note);
                text.push(')');
            }
            if !text.is_empty() {
                text.push_str(FULL_SPACE);
                text.push('—');
                text.push_str(FULL_SPACE);
            }
            text.push_str(&extra);
            (text, StatusKind::Normal)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::calc::CalcErrKind;
    use std::path::PathBuf;

    fn entry(root: &str, rel: &str) -> ExeEntry {
        let name = rel.rsplit('\\').next().unwrap().to_string();
        let full = PathBuf::from(format!("{root}\\{rel}"));
        ExeEntry {
            lower_name: name.to_lowercase(),
            lower_rel: rel.to_lowercase(),
            name,
            rel_path: rel.to_string(),
            full_path: full,
        }
    }

    fn sample_index() -> SearchIndex {
        SearchIndex::new(vec![
            entry(r"D:\Install", r"bin\Notepad.exe"),
            entry(r"D:\Install", r"note\Editor.exe"),
            entry(r"D:\Install", r"tools\notepad-plus.exe"),
            entry(r"D:\Install", r"7-Zip.exe"),
            entry(r"D:\Install", r"2+2.exe"),
            entry(r"D:\Install", r"Settings.exe"),
            entry(r"D:\Install", r"中文工具.exe"),
        ])
    }

    fn empty_usage() -> UsageStats {
        UsageStats::empty()
    }

    fn run(idx: &SearchIndex, query: &str, max: usize) -> FilterResult {
        idx.filter(query, max, &empty_usage())
    }

    fn display_name<'a>(idx: &'a SearchIndex, m: &Match) -> &'a str {
        match m.kind {
            RowKind::Settings => SETTINGS_TARGET_NAME,
            RowKind::Calculator => CALCULATOR_TARGET_NAME,
            RowKind::Exe(i) => idx.entries()[i].name.as_str(),
        }
    }

    #[test]
    fn scores_prefix_contains_then_path_and_sorts_stably() {
        let idx = sample_index();
        let r = run(&idx, "note", 200);
        assert_eq!(r.total, 3);
        let names: Vec<&str> = r.matches.iter().map(|m| display_name(&idx, m)).collect();
        // Two name-prefix matches, tie-broken by lowercase name ("-" sorts before ".").
        assert_eq!(names[0], "notepad-plus.exe");
        assert_eq!(names[1], "Notepad.exe");
        assert_eq!(r.matches[0].score, 0);
        assert_eq!(r.matches[1].score, 0);
        // Editor.exe matches through its relative path ("note\\Editor.exe").
        assert_eq!(names[2], "Editor.exe");
        assert_eq!(r.matches[2].score, 2);

        let r = run(&idx, "editor", 200);
        assert_eq!(r.total, 1);
        assert_eq!(display_name(&idx, &r.matches[0]), "Editor.exe");

        let r = run(&idx, "bin\\note", 200);
        assert_eq!(r.total, 1);
        assert_eq!(r.matches[0].score, 2);

        // Case-insensitive.
        let r = run(&idx, "NOTE", 200);
        assert_eq!(r.total, 3);
    }

    #[test]
    fn tie_break_uses_lowercase_name_order() {
        let idx = SearchIndex::new(vec![
            entry(r"D:\X", r"zz-alpha.exe"),
            entry(r"D:\X", r"alpha.exe"),
        ]);
        let r = run(&idx, "a", 200);
        assert_eq!(r.matches.len(), 2);
        // Both contain "a": alpha.exe sorts before zz-alpha.exe.
        assert_eq!(display_name(&idx, &r.matches[0]), "alpha.exe");
        assert_eq!(display_name(&idx, &r.matches[1]), "zz-alpha.exe");
    }

    #[test]
    fn empty_query_returns_all_targets_up_to_limit_and_reports_total() {
        let idx = sample_index();
        let r = run(&idx, "", 3);
        // 7 executables + the built-in Settings target.
        assert_eq!(r.total, 8);
        assert_eq!(r.matches.len(), 3);
        assert!(r.matches.iter().all(|m| m.score == 0));

        let r = run(&idx, "", 200);
        assert_eq!(r.total, 8);
        assert_eq!(r.matches.len(), 8);
        assert!(r.matches.iter().any(|m| m.kind == RowKind::Settings));

        let r = run(&idx, "nomatch", 200);
        assert_eq!(r.total, 0);
        assert!(r.matches.is_empty());
    }

    #[test]
    fn unicode_case_insensitive_search() {
        let idx = SearchIndex::new(vec![entry(r"D:\X", r"中文工具.exe")]);
        assert_eq!(run(&idx, "中文", 200).total, 1);
        assert_eq!(run(&idx, "工具", 200).total, 1);
    }

    #[test]
    fn exact_base_name_detection() {
        let idx = sample_index();
        assert!(idx.has_exact_exe_base("2+2"));
        assert!(!idx.has_exact_exe_base("2+2.EXE"));
        assert!(idx.has_exact_exe_base("notepad"));
        assert!(idx.has_exact_exe_base("NOTEPAD"));
        assert!(idx.has_exact_exe_base("Settings"));
        assert!(!idx.has_exact_exe_base("notepad.exe"));
        assert!(!idx.has_exact_exe_base("note"));
        assert!(!idx.has_exact_exe_base(""));
    }

    #[test]
    fn settings_is_a_partial_case_insensitive_search_target() {
        let idx = sample_index();
        for (input, expected_score) in [
            ("Settings", 0),
            ("settings", 0),
            ("SeTtInGs", 0),
            ("sett", 0),
            ("SET", 0),
            ("ings", 1),
            ("TiNg", 1),
        ] {
            let r = run(&idx, input, 200);
            let m = r
                .matches
                .iter()
                .find(|m| m.kind == RowKind::Settings)
                .unwrap_or_else(|| panic!("Settings target missing for {input:?}"));
            assert_eq!(m.score, expected_score, "{input:?}");
        }

        // Unrelated queries never inject the Settings target.
        for input in ["settings2", "settingx", "my settings", "xyz"] {
            let r = run(&idx, input, 200);
            assert!(
                r.matches.iter().all(|m| m.kind != RowKind::Settings),
                "{input:?}"
            );
        }

        // Settings is no longer a special query mode; the popup stays in search.
        for input in ["Settings", "sett", "SET"] {
            assert_eq!(classify_query(&idx, input), QueryMode::Search, "{input:?}");
        }
    }

    #[test]
    fn open_count_is_primary_sort_key() {
        let idx = sample_index();
        let mut usage = UsageStats::empty();
        // bin\Notepad.exe (prefix match) gets 1 open, tools\notepad-plus.exe gets 3.
        usage.increment_path(&PathBuf::from(r"D:\Install\bin\Notepad.exe"));
        usage.increment_path(&PathBuf::from(r"D:\Install\tools\notepad-plus.exe"));
        usage.increment_path(&PathBuf::from(r"D:\Install\tools\notepad-plus.exe"));
        usage.increment_path(&PathBuf::from(r"D:\Install\tools\notepad-plus.exe"));
        // note\Editor.exe (path match, score 2) gets the highest count.
        for _ in 0..4 {
            usage.increment_path(&PathBuf::from(r"D:\Install\note\Editor.exe"));
        }

        let r = idx.filter("note", 200, &usage);
        let names: Vec<&str> = r.matches.iter().map(|m| display_name(&idx, m)).collect();
        // Most-opened first even when its match score is worse.
        assert_eq!(names, vec!["Editor.exe", "notepad-plus.exe", "Notepad.exe"]);
        assert_eq!(r.matches[0].usage, 4);
        assert_eq!(r.matches[0].score, 2);
        assert_eq!(r.matches[1].usage, 3);
        assert_eq!(r.matches[2].usage, 1);

        // Truncation happens after usage ranking.
        let r = idx.filter("note", 1, &usage);
        assert_eq!(r.total, 3);
        assert_eq!(display_name(&idx, &r.matches[0]), "Editor.exe");
    }

    #[test]
    fn settings_usage_count_joins_ranking() {
        let idx = sample_index();
        let mut usage = UsageStats::empty();
        usage.increment_settings();
        usage.increment_settings();
        usage.increment_path(&PathBuf::from(r"D:\Install\Settings.exe"));

        let r = idx.filter("settings", 200, &usage);
        assert_eq!(r.total, 2);
        assert_eq!(r.matches[0].kind, RowKind::Settings);
        assert_eq!(r.matches[0].usage, 2);
        assert_eq!(r.matches[1].kind, RowKind::Exe(5));

        // Higher Settings count wins on an empty query too.
        let r = idx.filter("", 200, &usage);
        assert_eq!(r.matches[0].kind, RowKind::Settings);

        // Incrementing the executable pushes it above Settings.
        usage.increment_path(&PathBuf::from(r"D:\Install\Settings.exe"));
        usage.increment_path(&PathBuf::from(r"D:\Install\Settings.exe"));
        usage.increment_path(&PathBuf::from(r"D:\Install\Settings.exe"));
        let r = idx.filter("settings", 200, &usage);
        assert_eq!(r.matches[0].kind, RowKind::Exe(5));
        assert_eq!(r.matches[0].usage, 4);
        assert_eq!(r.matches[1].kind, RowKind::Settings);
    }

    #[test]
    fn settings_target_rows_are_selectable_when_no_exe_matches() {
        let idx = SearchIndex::new(vec![entry(r"D:\Install", r"7-Zip.exe")]);
        let r = run(&idx, "sett", 200);
        assert_eq!(r.total, 1);
        assert_eq!(r.matches[0].kind, RowKind::Settings);
        assert_eq!(r.matches[0].score, 0);
    }

    #[test]
    fn calculator_joins_default_list_only_after_successful_copy() {
        let idx = SearchIndex::new(vec![
            entry(r"D:\Install", r"Notepad.exe"),
            entry(r"D:\Install", r"Settings.exe"),
        ]);
        let mut usage = UsageStats::empty();

        // Never used: no Calculator target on the default list.
        let r = idx.filter("", 200, &usage);
        assert!(r.matches.iter().all(|m| m.kind != RowKind::Calculator));
        assert_eq!(r.total, 3); // 2 exes + Settings target

        // A copy records usage + last expression/result.
        usage.record_calc("2+3*4", "14");
        let r = idx.filter("", 200, &usage);
        assert_eq!(r.total, 4);
        let calc = r
            .matches
            .iter()
            .find(|m| m.kind == RowKind::Calculator)
            .expect("Calculator target");
        assert_eq!(calc.usage, 1);
        assert_eq!(calc.score, 0);
        assert_eq!(usage.last_calc(), Some(("2+3*4", "14")));

        // Non-empty queries do not inject the Calculator target.
        for query in ["c", "calc", "calculator", "2+3*4"] {
            let r = idx.filter(query, 200, &usage);
            assert!(
                r.matches.iter().all(|m| m.kind != RowKind::Calculator),
                "{query:?}"
            );
        }

        // It participates in the same open-count ranking as other targets.
        usage.increment_path(&PathBuf::from(r"D:\Install\Notepad.exe"));
        usage.increment_path(&PathBuf::from(r"D:\Install\Notepad.exe"));
        let r = idx.filter("", 200, &usage);
        assert_eq!(display_name(&idx, &r.matches[0]), "Notepad.exe");
        assert_eq!(r.matches[0].usage, 2);
        assert_eq!(r.matches[1].kind, RowKind::Calculator);
        assert_eq!(r.matches[1].usage, 1);

        // Truncation still happens after ranking.
        let r = idx.filter("", 1, &usage);
        assert_eq!(r.total, 4);
        assert_eq!(display_name(&idx, &r.matches[0]), "Notepad.exe");
    }

    #[test]
    fn calculator_row_reports_usage_and_last_result_for_rendering() {
        let mut usage = UsageStats::empty();
        assert_eq!(usage.last_calc(), None);
        usage.record_calc("2+3*4", "14");
        assert_eq!(usage.count_for_calc(), 1);
        assert_eq!(usage.last_calc(), Some(("2+3*4", "14")));
        usage.bump_calc();
        assert_eq!(usage.count_for_calc(), 2);
        assert_eq!(usage.last_calc(), Some(("2+3*4", "14")));
    }

    #[test]
    fn exact_exe_wins_over_calculator() {
        let idx = sample_index();
        // 2+2.exe exists -> launch intent, not calculator.
        assert_eq!(classify_query(&idx, "2+2"), QueryMode::Search);
        match classify_query(&idx, "2+3") {
            QueryMode::CalcValue { formatted, .. } => assert_eq!(formatted, "5"),
            other => panic!("expected calc, got {other:?}"),
        }
    }

    #[test]
    fn classify_non_expressions_as_search() {
        let idx = sample_index();
        for input in ["7-Zip", "x86", "pi", "2", "notepad", "Settings", "sett", ""] {
            assert_eq!(classify_query(&idx, input), QueryMode::Search, "{input:?}");
        }
        match classify_query(&idx, "1/0") {
            QueryMode::CalcError { zh, en } => {
                assert_eq!(zh, "除数为零");
                assert_eq!(en, "division by zero");
            }
            other => panic!("expected calc error, got {other:?}"),
        }
    }

    #[test]
    fn status_text_wording() {
        let idx = sample_index();
        let filter = run(&idx, "note", 200);
        let mode = QueryMode::Search;
        let (text, kind) = build_status(&StatusContext {
            mode: &mode,
            filter: &filter,
            selected_rel: Some("bin\\Notepad.exe"),
            selected_settings: false,
            selected_calculator: false,
            scanning: false,
            has_entries: true,
            hotkey: "Alt+Space",
            dirs_label: r"D:\Install",
            copied: false,
            note: "",
        });
        assert_eq!(kind, StatusKind::Normal);
        assert!(text.starts_with("bin\\Notepad.exe\u{3000}—\u{3000}"));
        assert!(text.contains("Alt+Space 呼出"));
        assert!(text.contains("↑↓ 选择"));
        assert!(text.contains("Enter 启动"));
        assert!(text.contains("Esc 关闭"));

        // Truncation hint (7 executables + Settings target = 8).
        let filter = run(&idx, "", 3);
        let (text, _) = build_status(&StatusContext {
            mode: &mode,
            filter: &filter,
            selected_rel: Some("a.exe"),
            selected_settings: false,
            selected_calculator: false,
            scanning: false,
            has_entries: true,
            hotkey: "Alt+Space",
            dirs_label: r"D:\Install",
            copied: false,
            note: "",
        });
        assert!(text.contains("(前 3 / 8 项)"));

        // Built-in Settings row shows the open-settings hint.
        let filter = run(&idx, "sett", 200);
        let (text, kind) = build_status(&StatusContext {
            mode: &mode,
            filter: &filter,
            selected_rel: Some("打开设置窗口"),
            selected_settings: true,
            selected_calculator: false,
            scanning: false,
            has_entries: true,
            hotkey: "Alt+Space",
            dirs_label: r"D:\Install",
            copied: false,
            note: "",
        });
        assert_eq!(kind, StatusKind::Normal);
        assert!(text.starts_with("打开设置窗口\u{3000}—\u{3000}"));
        assert!(text.contains("Enter 打开设置"));
        assert!(!text.contains("Enter 启动"));

        // Built-in Calculator row shows last expression/result and copy hint.
        let filter = run(&idx, "", 200);
        let (text, kind) = build_status(&StatusContext {
            mode: &mode,
            filter: &filter,
            selected_rel: Some("上次计算：2+3*4 = 14"),
            selected_settings: false,
            selected_calculator: true,
            scanning: false,
            has_entries: true,
            hotkey: "Alt+Space",
            dirs_label: r"D:\Install",
            copied: true,
            note: "",
        });
        assert_eq!(kind, StatusKind::Normal);
        assert!(text.starts_with("上次计算：2+3*4 = 14\u{3000}—\u{3000}"));
        assert!(text.contains("已复制到剪贴板"));
        assert!(!text.contains("Enter 启动"));
    }

    #[test]
    fn status_text_scanning_and_empty_states() {
        let mode = QueryMode::Search;
        let empty = FilterResult::empty();
        let (text, _) = build_status(&StatusContext {
            mode: &mode,
            filter: &empty,
            selected_rel: None,
            selected_settings: false,
            selected_calculator: false,
            scanning: true,
            has_entries: false,
            hotkey: "Alt+Space",
            dirs_label: r"D:\Install",
            copied: false,
            note: "",
        });
        assert_eq!(text, "正在扫描 D:\\Install\u{3000}…");

        let (text, _) = build_status(&StatusContext {
            mode: &mode,
            filter: &empty,
            selected_rel: None,
            selected_settings: false,
            selected_calculator: false,
            scanning: false,
            has_entries: false,
            hotkey: "Alt+Space",
            dirs_label: r"D:\Install",
            copied: false,
            note: "",
        });
        assert_eq!(text, "在 D:\\Install 中没有找到 EXE");

        let (text, _) = build_status(&StatusContext {
            mode: &mode,
            filter: &empty,
            selected_rel: None,
            selected_settings: false,
            selected_calculator: false,
            scanning: false,
            has_entries: true,
            hotkey: "Alt+Space",
            dirs_label: r"D:\Install",
            copied: false,
            note: "",
        });
        assert_eq!(text, "没有匹配的 EXE");
    }

    #[test]
    fn status_text_calc_modes() {
        let empty = FilterResult::empty();
        let mode = QueryMode::CalcValue {
            value_bits: 14.0_f64.to_bits(),
            formatted: "14".into(),
        };
        let (text, kind) = build_status(&StatusContext {
            mode: &mode,
            filter: &empty,
            selected_rel: None,
            selected_settings: false,
            selected_calculator: false,
            scanning: false,
            has_entries: true,
            hotkey: "Alt+Space",
            dirs_label: r"D:\Install",
            copied: false,
            note: "",
        });
        assert_eq!(kind, StatusKind::CalcValue);
        assert_eq!(
            text,
            "= 14\u{3000}\u{3000}Enter 复制结果\u{3000}\u{3000}Esc 关闭"
        );

        let (text, _) = build_status(&StatusContext {
            mode: &mode,
            filter: &empty,
            selected_rel: None,
            selected_settings: false,
            selected_calculator: false,
            scanning: false,
            has_entries: true,
            hotkey: "Alt+Space",
            dirs_label: r"D:\Install",
            copied: true,
            note: "",
        });
        assert!(text.contains("已复制到剪贴板"));

        let (text, _) = build_status(&StatusContext {
            mode: &mode,
            filter: &empty,
            selected_rel: None,
            selected_settings: false,
            selected_calculator: false,
            scanning: false,
            has_entries: true,
            hotkey: "Alt+Space",
            dirs_label: r"D:\Install",
            copied: false,
            note: "剪贴板不可用",
        });
        assert!(text.contains("(剪贴板不可用)"));

        let mode = QueryMode::CalcError {
            zh: "除数为零",
            en: "division by zero",
        };
        let (text, kind) = build_status(&StatusContext {
            mode: &mode,
            filter: &empty,
            selected_rel: None,
            selected_settings: false,
            selected_calculator: false,
            scanning: false,
            has_entries: true,
            hotkey: "Alt+Space",
            dirs_label: r"D:\Install",
            copied: false,
            note: "",
        });
        assert_eq!(kind, StatusKind::CalcError);
        assert_eq!(text, "表达式错误：除数为零\u{3000}\u{3000}Esc 关闭");
    }

    #[test]
    fn error_kind_is_stable_for_cli() {
        let _ = CalcErrKind::DivideByZero;
    }
}
