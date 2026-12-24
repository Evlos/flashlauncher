mod common;

use common::{TempDir, run_bin, stdout_string, write_file};
use std::fs;

fn data_dir(tag: &str) -> TempDir {
    let dir = TempDir::new(tag);
    write_file(&dir.path().join("Top.exe"), b"MZ");
    write_file(&dir.path().join("other.txt"), b"no");
    write_file(&dir.path().join("sub").join("Nested.EXE"), b"MZ");
    write_file(
        &dir.path().join("sub").join("deeper").join("Deep.exe"),
        b"MZ",
    );
    write_file(&dir.path().join("中文目录").join("工具.exe"), b"MZ");
    dir
}

#[test]
fn list_to_file_format_and_utf8() {
    let dir = data_dir("listfile");
    let out_file = dir.path().join("listing.txt");
    let out = run_bin(&[
        "--config",
        &dir.path().join("nope.ini").to_string_lossy(),
        "--dir",
        &dir.path().to_string_lossy(),
        "--list",
        &out_file.to_string_lossy(),
    ]);
    assert_eq!(out.status.code(), Some(0));
    let text = fs::read_to_string(&out_file).unwrap();
    let mut lines = text.lines();
    let header = lines.next().unwrap();
    assert!(header.starts_with("目录: "), "{header}");
    assert!(header.contains("(递归=1)"), "{header}");
    assert!(header.ends_with("共 4 个 EXE"), "{header}");
    let rest: Vec<&str> = lines.collect();
    assert_eq!(rest.len(), 4);
    assert!(rest.contains(&"Top.exe"));
    assert!(rest.contains(&r"sub\Nested.EXE"));
    assert!(rest.contains(&r"sub\deeper\Deep.exe"));
    assert!(rest.contains(&r"中文目录\工具.exe"));
    // Sorted by lowercase relative path.
    let mut sorted = rest.clone();
    sorted.sort_by(|a, b| a.to_lowercase().cmp(&b.to_lowercase()));
    assert_eq!(rest, sorted);
}

#[test]
fn list_console_indents_and_respects_no_recurse() {
    let dir = data_dir("listconsole");
    let out = run_bin(&[
        "--config",
        &dir.path().join("nope.ini").to_string_lossy(),
        "--dir",
        &dir.path().to_string_lossy(),
        "--no-recurse",
        "--list",
    ]);
    assert_eq!(out.status.code(), Some(0));
    let text = stdout_string(&out);
    let mut lines = text.lines();
    let header = lines.next().unwrap();
    assert!(header.contains("(递归=0)"), "{header}");
    assert!(header.ends_with("共 1 个 EXE"), "{header}");
    assert_eq!(lines.collect::<Vec<_>>(), vec!["  Top.exe"]);
}

#[test]
fn ini_config_is_used_and_cli_overrides_it() {
    let dir_a = data_dir("cfg-a");
    let dir_b = TempDir::new("cfg-b");
    write_file(&dir_b.path().join("OnlyB.exe"), b"MZ");
    let cfg_dir = TempDir::new("cfgini");
    let config = cfg_dir.path().join("flashlauncher.ini");

    // Write INI without needing a GUI.
    let ini = format!(
        "; comment\r\n[Launcher]\r\nDirectory={}   ; inline comment\r\nHotkey=Ctrl+Shift+Space\r\nMaxResults=50\r\nRecursive=1\r\n",
        dir_a.path().display()
    );
    fs::write(&config, ini).unwrap();

    // No --dir: INI directory wins over built-in D:\Install.
    let out = run_bin(&["--config", &config.to_string_lossy(), "--list"]);
    assert_eq!(out.status.code(), Some(0));
    let text = stdout_string(&out);
    assert!(text.contains("共 4 个 EXE"), "{text}");
    assert!(text.contains("Top.exe"), "{text}");

    // --dir and --no-recurse override INI.
    let out = run_bin(&[
        "--config",
        &config.to_string_lossy(),
        "--dir",
        &dir_b.path().to_string_lossy(),
        "--no-recurse",
        "--list",
    ]);
    assert_eq!(out.status.code(), Some(0));
    let text = stdout_string(&out);
    assert!(text.contains("共 1 个 EXE"), "{text}");
    assert!(text.contains("OnlyB.exe"), "{text}");
    assert!(text.contains("(递归=0)"), "{text}");
}

#[test]
fn multiple_dir_flags_add_directories() {
    let a = TempDir::new("multi-a");
    let b = TempDir::new("multi-b");
    write_file(&a.path().join("Alpha.exe"), b"MZ");
    write_file(&b.path().join("Beta.exe"), b"MZ");
    let out = run_bin(&[
        "--config",
        &a.path().join("nope.ini").to_string_lossy(),
        "--dir",
        &a.path().to_string_lossy(),
        "--dir",
        &b.path().to_string_lossy(),
        "--list",
    ]);
    assert_eq!(out.status.code(), Some(0));
    let text = stdout_string(&out);
    assert!(text.contains("Alpha.exe"), "{text}");
    assert!(text.contains("Beta.exe"), "{text}");
    assert!(text.contains("共 2 个 EXE"), "{text}");
}

#[test]
fn missing_dir_or_hotkey_values_fail_with_clear_error() {
    for args in [
        vec!["--dir"],
        vec!["--hotkey"],
        vec!["--config"],
        vec!["--max-results", "abc"],
        vec!["--dpi"],
    ] {
        let out = run_bin(&args);
        assert_eq!(out.status.code(), Some(2), "args={args:?}");
        let text = stdout_string(&out);
        assert!(
            text.to_lowercase().contains("requires") || text.contains("invalid"),
            "{text}"
        );
    }
}

#[test]
fn help_mentions_core_features() {
    let out = run_bin(&["--help"]);
    assert_eq!(out.status.code(), Some(0));
    let text = stdout_string(&out);
    for needle in [
        "--calc",
        "--list",
        "--bench",
        "--settings",
        "--show",
        "Settings",
        "Alt+Space",
    ] {
        assert!(text.contains(needle), "missing {needle:?} in help:\n{text}");
    }
}
