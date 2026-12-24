//! Filtering, ranking, query classification (Settings / calculator / search)
//! and status-bar text formatting. Pure logic, unit-tested without GPUI.

use std::collections::HashSet;

use crate::calc::{CalcOutcome, evaluate_calc, format_calc_value};
use crate::scanner::ExeEntry;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Match {
    pub index: usize,
    /// 0 = name prefix, 1 = name contains, 2 = relative path contains.
    pub score: u8,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FilterResult {
    /// Total number of matching entries before `MaxResults` truncation.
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
}

impl SearchIndex {
    pub fn new(entries: Vec<ExeEntry>) -> Self {
        let mut exact_bases = HashSet::with_capacity(entries.len());
        for e in &entries {
            let lower = &e.lower_name;
            let base = lower.strip_suffix(".exe").unwrap_or(lower);
            exact_bases.insert(base.to_string());
        }
        Self {
            entries,
            exact_bases,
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

    /// Filter and rank entries.
    ///
    /// * empty query → all entries in index order, truncated to `max_results`
    /// * non-empty → case-insensitive matching with three score tiers
    ///   (name prefix, name contains, relative path contains), ties broken by
    ///   lowercase file name; stable ordering for identical keys.
    pub fn filter(&self, query: &str, max_results: usize) -> FilterResult {
        if query.is_empty() {
            let total = self.entries.len();
            let shown = total.min(max_results);
            let matches = (0..shown).map(|index| Match { index, score: 0 }).collect();
            return FilterResult { total, matches };
        }

        let needle = query.to_lowercase();
        let mut matches: Vec<Match> = Vec::new();
        for (index, e) in self.entries.iter().enumerate() {
            let score = if e.lower_name.starts_with(&needle) {
                0
            } else if e.lower_name.contains(&needle) {
                1
            } else if e.lower_rel.contains(&needle) {
                2
            } else {
                continue;
            };
            matches.push(Match { index, score });
        }
        let total = matches.len();
        matches.sort_by(|a, b| {
            a.score.cmp(&b.score).then_with(|| {
                self.entries[a.index]
                    .lower_name
                    .cmp(&self.entries[b.index].lower_name)
            })
        });
        matches.truncate(max_results);
        FilterResult { total, matches }
    }
}

/// Recognition of the special "Settings" command typed into the launcher box.
pub fn is_settings_command(input: &str) -> bool {
    input.trim().eq_ignore_ascii_case("settings")
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum QueryMode {
    /// Plain file search.
    Search,
    /// Special command: open the Settings window.
    Settings,
    /// Recognized expression that evaluated to a value.
    CalcValue { value_bits: u64, formatted: String },
    /// Recognized expression with an error.
    CalcError { zh: &'static str, en: &'static str },
}

/// Decide how the current input should be interpreted.
///
/// Precedence: Settings command > exact EXE base name > calculator > search.
pub fn classify_query(index: &SearchIndex, input: &str) -> QueryMode {
    if is_settings_command(input) {
        return QueryMode::Settings;
    }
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
        QueryMode::Settings => (
            format!(
                "Settings{FULL_SPACE}—{FULL_SPACE}打开设置窗口{FULL_SPACE}{FULL_SPACE}Enter 打开设置{FULL_SPACE}{FULL_SPACE}Esc 关闭"
            ),
            StatusKind::Normal,
        ),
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
            extra.push_str(&format!(
                "{FULL_SPACE}{} 呼出{FULL_SPACE}↑↓ 选择{FULL_SPACE}Enter 启动{FULL_SPACE}Esc 关闭",
                ctx.hotkey
            ));

            let mut text = ctx.selected_rel.unwrap_or("").to_string();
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

    #[test]
    fn scores_prefix_contains_then_path_and_sorts_stably() {
        let idx = sample_index();
        let r = idx.filter("note", 200);
        assert_eq!(r.total, 3);
        // prefix first: Notepad.exe is not a prefix? "notepad.exe" starts with "note" yes.
        let names: Vec<&str> = r
            .matches
            .iter()
            .map(|m| idx.entries()[m.index].name.as_str())
            .collect();
        // Two name-prefix matches, tie-broken by lowercase name ("-" sorts before ".").
        assert_eq!(names[0], "notepad-plus.exe");
        assert_eq!(names[1], "Notepad.exe");
        assert_eq!(r.matches[0].score, 0);
        assert_eq!(r.matches[1].score, 0);
        // Editor.exe matches through its relative path ("note\\Editor.exe").
        assert_eq!(names[2], "Editor.exe");
        assert_eq!(r.matches[2].score, 2);

        let r = idx.filter("editor", 200);
        assert_eq!(r.total, 1);
        assert_eq!(idx.entries()[r.matches[0].index].name, "Editor.exe");

        let r = idx.filter("bin\\note", 200);
        assert_eq!(r.total, 1);
        assert_eq!(r.matches[0].score, 2);

        // Case-insensitive.
        let r = idx.filter("NOTE", 200);
        assert_eq!(r.total, 3);
    }

    #[test]
    fn tie_break_uses_lowercase_name_order() {
        let idx = SearchIndex::new(vec![
            entry(r"D:\X", r"zz-alpha.exe"),
            entry(r"D:\X", r"alpha.exe"),
        ]);
        let r = idx.filter("a", 200);
        assert_eq!(r.matches.len(), 2);
        // Both contain "a": alpha.exe sorts before zz-alpha.exe.
        assert_eq!(idx.entries()[r.matches[0].index].name, "alpha.exe");
        assert_eq!(idx.entries()[r.matches[1].index].name, "zz-alpha.exe");
    }

    #[test]
    fn empty_query_returns_all_up_to_limit_and_reports_total() {
        let idx = sample_index();
        let r = idx.filter("", 3);
        assert_eq!(r.total, 7);
        assert_eq!(r.matches.len(), 3);
        assert!(r.matches.iter().all(|m| m.score == 0 && m.index < 3));

        let r = idx.filter("", 200);
        assert_eq!(r.total, 7);
        assert_eq!(r.matches.len(), 7);

        let r = idx.filter("nomatch", 200);
        assert_eq!(r.total, 0);
        assert!(r.matches.is_empty());
    }

    #[test]
    fn unicode_case_insensitive_search() {
        let idx = SearchIndex::new(vec![entry(r"D:\X", r"中文工具.exe")]);
        assert_eq!(idx.filter("中文", 200).total, 1);
        assert_eq!(idx.filter("工具", 200).total, 1);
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
    fn settings_command_wins_even_if_exe_exists() {
        let idx = sample_index();
        for input in ["Settings", "settings", "  SETTINGS  ", "SeTtInGs"] {
            assert_eq!(classify_query(&idx, input), QueryMode::Settings);
        }
        assert!(!is_settings_command("Settings2"));
        assert!(!is_settings_command("setting"));
        assert!(!is_settings_command("my settings"));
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
        for input in ["7-Zip", "x86", "pi", "2", "notepad", ""] {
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
        let filter = idx.filter("note", 200);
        let mode = QueryMode::Search;
        let (text, kind) = build_status(&StatusContext {
            mode: &mode,
            filter: &filter,
            selected_rel: Some("bin\\Notepad.exe"),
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

        // Truncation hint.
        let filter = idx.filter("", 3);
        let (text, _) = build_status(&StatusContext {
            mode: &mode,
            filter: &filter,
            selected_rel: Some("a.exe"),
            scanning: false,
            has_entries: true,
            hotkey: "Alt+Space",
            dirs_label: r"D:\Install",
            copied: false,
            note: "",
        });
        assert!(text.contains("(前 3 / 7 项)"));
    }

    #[test]
    fn status_text_scanning_and_empty_states() {
        let mode = QueryMode::Search;
        let empty = FilterResult::empty();
        let (text, _) = build_status(&StatusContext {
            mode: &mode,
            filter: &empty,
            selected_rel: None,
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
