//! Configuration loading/saving (INI) and CLI overrides.
//!
//! Priority: command line > INI file > built-in defaults.
//! The config file lives next to the executable as `flashlauncher.ini`.
//! Saving writes back to the resolved path.

use std::collections::HashSet;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

pub const DEFAULT_DIRECTORY: &str = r"D:\Install";
pub const DEFAULT_HOTKEY: &str = "Alt+Space";
pub const DEFAULT_MAX_RESULTS: usize = 200;
pub const MIN_MAX_RESULTS: usize = 10;
pub const MAX_MAX_RESULTS: usize = 5000;

pub const CONFIG_FILE_NAME: &str = "flashlauncher.ini";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Config {
    pub directories: Vec<PathBuf>,
    pub hotkey: String,
    pub max_results: usize,
    pub recursive: bool,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            directories: vec![PathBuf::from(DEFAULT_DIRECTORY)],
            hotkey: DEFAULT_HOTKEY.to_string(),
            max_results: DEFAULT_MAX_RESULTS,
            recursive: true,
        }
    }
}

impl Config {
    pub fn clamp_max_results(value: i64) -> usize {
        value.clamp(MIN_MAX_RESULTS as i64, MAX_MAX_RESULTS as i64) as usize
    }

    pub fn set_max_results(&mut self, value: i64) {
        self.max_results = Self::clamp_max_results(value);
    }

    /// Normalize an INI/CLI directory string: trim whitespace and optional
    /// surrounding quotes, refuse empty, strip trailing separators (keeping
    /// drive roots like `C:\`).
    pub fn normalize_directory(input: &str) -> Option<PathBuf> {
        let mut s = input.trim();
        if s.len() >= 2 {
            let bytes = s.as_bytes();
            if (bytes[0] == b'"' && bytes[s.len() - 1] == b'"')
                || (bytes[0] == b'\'' && bytes[s.len() - 1] == b'\'')
            {
                s = s[1..s.len() - 1].trim();
            }
        }
        if s.is_empty() {
            return None;
        }
        while s.len() > 3 && (s.ends_with('\\') || s.ends_with('/')) {
            s = &s[..s.len() - 1];
        }
        Some(PathBuf::from(s))
    }

    /// Add a directory the user typed into Settings, validating it exists.
    pub fn add_extra_directory(&mut self, input: &str) -> Result<PathBuf, AddDirError> {
        let Some(path) = Self::normalize_directory(input) else {
            return Err(AddDirError::Empty);
        };
        if self.contains_directory(&path) {
            return Err(AddDirError::Duplicate(path));
        }
        match fs::metadata(&path) {
            Ok(meta) if meta.is_dir() => {
                self.directories.push(path.clone());
                Ok(path)
            }
            Ok(_) => Err(AddDirError::NotDirectory(path)),
            Err(_) => Err(AddDirError::NotFound(path)),
        }
    }

    pub fn contains_directory(&self, path: &Path) -> bool {
        let key = path_key(path);
        self.directories.iter().any(|d| path_key(d) == key)
    }

    pub fn remove_directory(&mut self, index: usize) -> bool {
        if index < self.directories.len() {
            self.directories.remove(index);
            true
        } else {
            false
        }
    }

    pub fn deduplicate_directories(&mut self) {
        let mut seen = HashSet::new();
        self.directories.retain(|d| seen.insert(path_key(d)));
    }
}

fn path_key(path: &Path) -> String {
    let s = path.to_string_lossy();
    // Windows paths are case-insensitive; canonicalize separators loosely.
    s.replace('/', "\\").to_lowercase()
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AddDirError {
    Empty,
    Duplicate(PathBuf),
    NotFound(PathBuf),
    NotDirectory(PathBuf),
}

impl AddDirError {
    pub fn message_zh(&self) -> String {
        match self {
            AddDirError::Empty => "请输入目录路径".to_string(),
            AddDirError::Duplicate(p) => format!("目录已在列表中：{}", p.display()),
            AddDirError::NotFound(p) => format!("目录不存在：{}", p.display()),
            AddDirError::NotDirectory(p) => format!("不是目录：{}", p.display()),
        }
    }
}

/// Command-line overrides that take priority over the INI file.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CliOverrides {
    pub directories: Vec<PathBuf>,
    pub hotkey: Option<String>,
    pub recursive: Option<bool>,
    /// Test/scripting convenience override for the result limit.
    pub max_results: Option<usize>,
}

pub fn exe_dir() -> PathBuf {
    std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(Path::to_path_buf))
        .unwrap_or_else(|| PathBuf::from("."))
}

/// Resolve which config file to use.
pub fn resolve_config_path(exe_dir: &Path, explicit: Option<&Path>) -> PathBuf {
    if let Some(path) = explicit {
        return path.to_path_buf();
    }
    exe_dir.join(CONFIG_FILE_NAME)
}

/// Load the config file (if present) and apply CLI overrides.
pub fn load_config(path: &Path, overrides: &CliOverrides) -> Config {
    let mut cfg = Config::default();
    if let Ok(text) = fs::read_to_string(path) {
        apply_ini_text(&mut cfg, &text);
    }
    apply_overrides(&mut cfg, overrides);
    cfg
}

#[derive(Default)]
struct IniValues {
    directories: Vec<String>,
    extra_directories: Vec<String>,
    hotkey: Option<String>,
    max_results: Option<String>,
    recursive: Option<String>,
}

fn apply_ini_text(cfg: &mut Config, text: &str) {
    let values = parse_ini(text);

    let mut dirs: Vec<PathBuf> = Vec::new();
    for raw in values
        .directories
        .iter()
        .chain(values.extra_directories.iter())
    {
        if let Some(p) = Config::normalize_directory(raw) {
            dirs.push(p);
        }
    }
    if !dirs.is_empty() {
        cfg.directories = dirs;
        cfg.deduplicate_directories();
    }

    if let Some(hotkey) = values.hotkey {
        let t = hotkey.trim();
        if !t.is_empty() {
            cfg.hotkey = t.to_string();
        }
    }

    if let Some(raw) = values.max_results {
        let n = raw.trim().parse::<i64>().unwrap_or(0);
        cfg.set_max_results(n);
    }

    if let Some(raw) = values.recursive {
        let t = raw.trim();
        cfg.recursive = t.eq_ignore_ascii_case("1") || t.eq_ignore_ascii_case("true");
    }
}

fn apply_overrides(cfg: &mut Config, overrides: &CliOverrides) {
    if !overrides.directories.is_empty() {
        let mut dirs: Vec<PathBuf> = Vec::new();
        for d in &overrides.directories {
            let candidate = Config::normalize_directory(&d.to_string_lossy());
            if let Some(p) = candidate {
                dirs.push(p);
            }
        }
        if !dirs.is_empty() {
            cfg.directories = dirs;
        }
    }
    if let Some(hotkey) = &overrides.hotkey {
        let t = hotkey.trim();
        if !t.is_empty() {
            cfg.hotkey = t.to_string();
        }
    }
    if let Some(recursive) = overrides.recursive {
        cfg.recursive = recursive;
    }
    if let Some(max_results) = overrides.max_results {
        cfg.set_max_results(max_results as i64);
    }
    if cfg.directories.is_empty() {
        cfg.directories.push(PathBuf::from(DEFAULT_DIRECTORY));
    }
    cfg.max_results = Config::clamp_max_results(cfg.max_results as i64);
}

fn parse_ini(text: &str) -> IniValues {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let mut out = IniValues::default();
    let mut in_launcher = false;

    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with(';') || line.starts_with('#') {
            continue;
        }
        if line.starts_with('[') && line.ends_with(']') {
            let section = line[1..line.len() - 1].trim();
            in_launcher = section.eq_ignore_ascii_case("launcher");
            continue;
        }
        if !in_launcher {
            continue;
        }
        let Some(eq) = line.find('=') else {
            continue;
        };
        let key = line[..eq].trim().to_lowercase();
        let raw_value = &line[eq + 1..];
        let value = strip_inline_comment(raw_value).trim().to_string();

        match key.as_str() {
            "directory" => {
                if !value.is_empty() {
                    out.directories.push(value);
                }
            }
            "extradirectory" => {
                if !value.is_empty() {
                    out.extra_directories.push(value);
                }
            }
            "hotkey" => {
                if out.hotkey.is_none() && !value.is_empty() {
                    out.hotkey = Some(value);
                }
            }
            "maxresults" => {
                if out.max_results.is_none() && !value.is_empty() {
                    out.max_results = Some(value);
                }
            }
            "recursive" => {
                if out.recursive.is_none() && !value.is_empty() {
                    out.recursive = Some(value);
                }
            }
            _ => {}
        }
    }
    out
}

fn strip_inline_comment(s: &str) -> &str {
    let bytes = s.as_bytes();
    for (i, &b) in bytes.iter().enumerate() {
        if (b == b';' || b == b'#') && (i == 0 || bytes[i - 1].is_ascii_whitespace()) {
            return &s[..i];
        }
    }
    s
}

/// Serialize and write the config. Uses `Directory=` for the primary search
/// directory and repeated `ExtraDirectory=` lines for additional directories.
pub fn save_config(path: &Path, cfg: &Config) -> io::Result<()> {
    let text = render_config(cfg);
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent)?;
    }
    fs::write(path, text)
}

pub fn render_config(cfg: &Config) -> String {
    let mut out = String::new();
    out.push_str("; FlashLauncher configuration\n");
    out.push_str("[Launcher]\n");
    if let Some(first) = cfg.directories.first() {
        out.push_str(&format!("Directory={}\n", first.display()));
    } else {
        out.push_str(&format!("Directory={DEFAULT_DIRECTORY}\n"));
    }
    for dir in cfg.directories.iter().skip(1) {
        out.push_str(&format!("ExtraDirectory={}\n", dir.display()));
    }
    out.push_str(&format!("Hotkey={}\n", cfg.hotkey));
    out.push_str(&format!("MaxResults={}\n", cfg.max_results));
    out.push_str(&format!(
        "Recursive={}\n",
        if cfg.recursive { 1 } else { 0 }
    ));
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    struct TempDir(PathBuf);
    impl TempDir {
        fn new(tag: &str) -> Self {
            let mut p = std::env::temp_dir();
            let nanos = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos();
            p.push(format!(
                "flashlauncher-test-{tag}-{}-{nanos}",
                std::process::id()
            ));
            fs::create_dir_all(&p).unwrap();
            Self(p)
        }
        fn path(&self) -> &Path {
            &self.0
        }
    }
    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn defaults_match_spec() {
        let c = Config::default();
        assert_eq!(c.directories, vec![PathBuf::from(r"D:\Install")]);
        assert_eq!(c.hotkey, "Alt+Space");
        assert_eq!(c.max_results, 200);
        assert!(c.recursive);
    }

    #[test]
    fn parses_ini_with_comments_quotes_and_extra_dirs() {
        let text = "\u{feff}; comment\r\n\
            [Launcher]\r\n\
            Directory=\"D:\\Install\"   ; 主目录\r\n\
            ExtraDirectory=E:\\Tools\r\n\
            ExtraDirectory= E:/More/ \r\n\
            Hotkey = Ctrl+Alt+K\r\n\
            MaxResults=50\r\n\
            Recursive=true\r\n\
            \r\n\
            [Other]\r\n\
            Directory=C:\\ignored\r\n";
        let mut cfg = Config::default();
        apply_ini_text(&mut cfg, text);
        assert_eq!(
            cfg.directories,
            vec![
                PathBuf::from(r"D:\Install"),
                PathBuf::from(r"E:\Tools"),
                PathBuf::from(r"E:\More"),
            ]
        );
        assert_eq!(cfg.hotkey, "Ctrl+Alt+K");
        assert_eq!(cfg.max_results, 50);
        assert!(cfg.recursive);
    }

    #[test]
    fn repeated_directory_lines_are_all_collected_and_deduplicated() {
        let text = "[Launcher]\nDirectory=A\nDirectory=a\nDirectory=B\n";
        let mut cfg = Config::default();
        apply_ini_text(&mut cfg, text);
        assert_eq!(
            cfg.directories,
            vec![PathBuf::from("A"), PathBuf::from("B")]
        );
    }

    #[test]
    fn recursive_parsing_accepts_boolean_forms() {
        for (v, want) in [
            ("1", true),
            ("TRUE", true),
            ("true", true),
            ("0", false),
            ("false", false),
            ("yes", false),
            ("", true),
        ] {
            let text = if v.is_empty() {
                "[Launcher]\n".to_string()
            } else {
                format!("[Launcher]\nRecursive={v}\n")
            };
            let mut cfg = Config::default();
            apply_ini_text(&mut cfg, &text);
            assert_eq!(cfg.recursive, want, "Recursive={v}");
        }
    }

    #[test]
    fn max_results_is_clamped_to_range() {
        assert_eq!(Config::clamp_max_results(-5), 10);
        assert_eq!(Config::clamp_max_results(0), 10);
        assert_eq!(Config::clamp_max_results(9), 10);
        assert_eq!(Config::clamp_max_results(10), 10);
        assert_eq!(Config::clamp_max_results(5000), 5000);
        assert_eq!(Config::clamp_max_results(9999), 5000);

        let mut cfg = Config::default();
        apply_ini_text(&mut cfg, "[Launcher]\nMaxResults=abc\n");
        assert_eq!(cfg.max_results, 10);
        let mut cfg = Config::default();
        apply_ini_text(&mut cfg, "[Launcher]\nMaxResults=99999\n");
        assert_eq!(cfg.max_results, 5000);
    }

    #[test]
    fn directory_normalization_trims_quotes_and_trailing_separators() {
        assert_eq!(
            Config::normalize_directory("  \"D:\\Install\\\"  "),
            Some(PathBuf::from(r"D:\Install"))
        );
        assert_eq!(
            Config::normalize_directory("C:\\"),
            Some(PathBuf::from(r"C:\"))
        );
        assert_eq!(
            Config::normalize_directory("C:/"),
            Some(PathBuf::from("C:/"))
        );
        assert_eq!(
            Config::normalize_directory("E:/Tools///"),
            Some(PathBuf::from("E:/Tools"))
        );
        assert_eq!(Config::normalize_directory("   "), None);
        assert_eq!(Config::normalize_directory("\"\""), None);
    }

    #[test]
    fn cli_overrides_ini() {
        let dir = TempDir::new("override");
        let path = dir.path().join(CONFIG_FILE_NAME);
        fs::write(
            &path,
            "[Launcher]\nDirectory=C:\\ini\nHotkey=Ctrl+Shift+Space\nMaxResults=42\nRecursive=0\n",
        )
        .unwrap();
        let overrides = CliOverrides {
            directories: vec![PathBuf::from(r"D:\cli\")],
            hotkey: Some("Ctrl+Alt+Space".into()),
            recursive: Some(true),
            max_results: None,
        };
        let cfg = load_config(&path, &overrides);
        assert_eq!(cfg.directories, vec![PathBuf::from(r"D:\cli")]);
        assert_eq!(cfg.hotkey, "Ctrl+Alt+Space");
        assert_eq!(cfg.max_results, 42);
        assert!(cfg.recursive);

        // No overrides -> INI wins over defaults.
        let cfg = load_config(&path, &CliOverrides::default());
        assert_eq!(cfg.directories, vec![PathBuf::from(r"C:\ini")]);
        assert_eq!(cfg.hotkey, "Ctrl+Shift+Space");
        assert_eq!(cfg.max_results, 42);
        assert!(!cfg.recursive);
    }

    #[test]
    fn missing_file_yields_defaults() {
        let dir = TempDir::new("missing");
        let cfg = load_config(&dir.path().join("nope.ini"), &CliOverrides::default());
        assert_eq!(cfg, Config::default());
    }

    #[test]
    fn save_and_load_roundtrip_preserves_order() {
        let dir = TempDir::new("roundtrip");
        let path = dir.path().join(CONFIG_FILE_NAME);
        let cfg = Config {
            directories: vec![
                PathBuf::from(r"D:\Install"),
                PathBuf::from(r"E:\Tools"),
                PathBuf::from(r"E:\More"),
            ],
            hotkey: "Ctrl+Alt+K".into(),
            max_results: 123,
            recursive: false,
        };
        save_config(&path, &cfg).unwrap();
        let text = fs::read_to_string(&path).unwrap();
        assert!(text.contains("[Launcher]"));
        assert!(text.contains("Directory=D:\\Install"));
        assert!(text.contains("ExtraDirectory=E:\\Tools"));
        assert!(text.contains("ExtraDirectory=E:\\More"));
        assert!(text.contains("MaxResults=123"));
        assert!(text.contains("Recursive=0"));
        let loaded = load_config(&path, &CliOverrides::default());
        assert_eq!(loaded, cfg);
    }

    #[test]
    fn config_path_prefers_explicit_then_exe_dir() {
        let dir = TempDir::new("paths");
        let explicit = dir.path().join("explicit.ini");
        assert_eq!(resolve_config_path(dir.path(), Some(&explicit)), explicit);
        assert_eq!(
            resolve_config_path(dir.path(), None),
            dir.path().join(CONFIG_FILE_NAME)
        );
        let preferred = dir.path().join(CONFIG_FILE_NAME);
        fs::write(&preferred, "[Launcher]\n").unwrap();
        assert_eq!(resolve_config_path(dir.path(), None), preferred);
    }

    #[test]
    fn add_and_remove_extra_directories_validates() {
        let dir = TempDir::new("adddir");
        let sub = dir.path().join("额外目录");
        fs::create_dir_all(&sub).unwrap();
        let file = dir.path().join("file.txt");
        fs::write(&file, "x").unwrap();

        let mut cfg = Config {
            directories: vec![dir.path().to_path_buf()],
            ..Config::default()
        };
        assert!(matches!(
            cfg.add_extra_directory("   "),
            Err(AddDirError::Empty)
        ));
        assert!(matches!(
            cfg.add_extra_directory(&dir.path().to_string_lossy()),
            Err(AddDirError::Duplicate(_))
        ));
        assert!(matches!(
            cfg.add_extra_directory(&file.to_string_lossy()),
            Err(AddDirError::NotDirectory(_))
        ));
        assert!(matches!(
            cfg.add_extra_directory(&dir.path().join("missing").to_string_lossy()),
            Err(AddDirError::NotFound(_))
        ));
        let added = cfg
            .add_extra_directory(&format!("{}\\", sub.display()))
            .unwrap();
        assert_eq!(added, sub);
        assert_eq!(cfg.directories.len(), 2);
        assert!(cfg.remove_directory(1));
        assert!(!cfg.remove_directory(5));
    }
}
