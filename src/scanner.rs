//! Recursive EXE scanner over one or more root directories.
//!
//! Uses the Win32 find-file API directly so directory entries carry their
//! attributes without extra syscalls, skips reparse points (junctions/symlinks)
//! to avoid cycles, and parallelizes directory enumeration across a small
//! worker pool. Output is deduplicated and sorted deterministically.

use std::collections::HashSet;
use std::ffi::OsString;
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::path::{Path, PathBuf};
use std::sync::{Condvar, Mutex};

use windows::Win32::Storage::FileSystem::{
    FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_REPARSE_POINT, FindClose, FindFirstFileW,
    FindNextFileW, WIN32_FIND_DATAW,
};
use windows::core::PCWSTR;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExeEntry {
    pub name: String,
    /// Path relative to the root directory it was found in (for display).
    pub rel_path: String,
    pub full_path: PathBuf,
    /// Precomputed lowercase fields for fast case-insensitive filtering.
    pub lower_name: String,
    pub lower_rel: String,
}

const MAX_WORKERS: usize = 8;

struct RawEntry {
    name: String,
    rel_path: String,
    full_path: PathBuf,
}

struct Task {
    root_idx: usize,
    dir: PathBuf,
}

/// Scan `roots` for `*.exe` files. When `recursive` is true subdirectories are
/// traversed (reparse points skipped). Never panics on unreadable dirs.
pub fn scan_directories(roots: &[PathBuf], recursive: bool) -> Vec<ExeEntry> {
    let roots: Vec<PathBuf> = roots
        .iter()
        .map(|r| normalize_root(r))
        .filter(|r| !r.as_os_str().is_empty())
        .collect();
    if roots.is_empty() {
        return Vec::new();
    }

    let worker_count = if recursive {
        std::thread::available_parallelism()
            .map(|n| n.get())
            .unwrap_or(1)
            .clamp(1, MAX_WORKERS)
    } else {
        1
    };

    let queue: Mutex<(Vec<Task>, usize)> = Mutex::new((
        roots
            .iter()
            .enumerate()
            .map(|(root_idx, dir)| Task {
                root_idx,
                dir: dir.clone(),
            })
            .collect(),
        roots.len(), // pending = queued + in-progress
    ));
    let cv = Condvar::new();

    let mut all_raw: Vec<RawEntry> = Vec::new();

    std::thread::scope(|scope| {
        let mut handles = Vec::with_capacity(worker_count);
        for _ in 0..worker_count {
            let queue_ref = &queue;
            let cv_ref = &cv;
            let roots_ref = &roots;
            handles.push(scope.spawn(move || -> Vec<RawEntry> {
                let mut local: Vec<RawEntry> = Vec::new();
                let mut guard = queue_ref.lock().unwrap();
                loop {
                    if let Some(task) = guard.0.pop() {
                        drop(guard);
                        // Clone root for rel-path computation only when needed.
                        // We pass the dir through scan_one which computes rel
                        // paths relative to the root.
                        let root = &roots_ref[task.root_idx];
                        let (entries, subdirs) =
                            scan_one(&task.dir, root, task.root_idx, recursive);
                        local.extend(entries);

                        // Bound local allocation churn but keep all entries.
                        guard = queue_ref.lock().unwrap();
                        let added = subdirs.len();
                        for dir in subdirs {
                            guard.0.push(Task {
                                root_idx: task.root_idx,
                                dir,
                            });
                        }
                        guard.1 = guard.1 + added - 1;
                        if added > 0 {
                            cv_ref.notify_one();
                        }
                        if guard.1 == 0 {
                            cv_ref.notify_all();
                        }
                    } else if guard.1 == 0 {
                        break;
                    } else {
                        guard = cv_ref.wait(guard).unwrap();
                    }
                }
                local
            }));
        }
        for handle in handles {
            if let Ok(raw) = handle.join() {
                all_raw.extend(raw);
            }
        }
    });

    finalize(all_raw)
}

fn normalize_root(path: &Path) -> PathBuf {
    let s = path.as_os_str();
    if s.is_empty() {
        return PathBuf::new();
    }
    let mut text = s.to_string_lossy().into_owned();
    while text.len() > 3 && (text.ends_with('\\') || text.ends_with('/')) {
        text.pop();
    }
    PathBuf::from(text)
}

fn scan_one(
    dir: &Path,
    root: &Path,
    root_idx: usize,
    recursive: bool,
) -> (Vec<RawEntry>, Vec<PathBuf>) {
    let mut entries: Vec<RawEntry> = Vec::new();
    let mut subdirs: Vec<PathBuf> = Vec::new();

    let mut pattern = dir.to_path_buf();
    pattern.push("*");
    let wide: Vec<u16> = pattern.as_os_str().encode_wide().chain([0]).collect();

    let mut fd: WIN32_FIND_DATAW = unsafe { std::mem::zeroed() };
    let handle = unsafe { FindFirstFileW(PCWSTR(wide.as_ptr()), &mut fd) };
    let handle = match handle {
        Ok(h) => h,
        Err(_) => return (entries, subdirs),
    };

    loop {
        process_entry(
            &fd,
            dir,
            root,
            root_idx,
            recursive,
            &mut entries,
            &mut subdirs,
        );
        if unsafe { FindNextFileW(handle, &mut fd) }.is_err() {
            break;
        }
    }
    let _ = unsafe { FindClose(handle) };
    (entries, subdirs)
}

fn process_entry(
    fd: &WIN32_FIND_DATAW,
    dir: &Path,
    root: &Path,
    _root_idx: usize,
    recursive: bool,
    entries: &mut Vec<RawEntry>,
    subdirs: &mut Vec<PathBuf>,
) {
    let name_u16 = &fd.cFileName;
    let len = name_u16
        .iter()
        .position(|&c| c == 0)
        .unwrap_or(name_u16.len());
    if len == 0 {
        return;
    }
    let name = &name_u16[..len];
    if name == [b'.' as u16] || name == [b'.' as u16, b'.' as u16] {
        return;
    }

    let attrs = fd.dwFileAttributes;
    let is_dir = (attrs & FILE_ATTRIBUTE_DIRECTORY.0) != 0;

    if is_dir {
        let is_reparse = (attrs & FILE_ATTRIBUTE_REPARSE_POINT.0) != 0;
        if recursive && !is_reparse {
            let os = OsString::from_wide(name);
            subdirs.push(dir.join(os));
        }
        return;
    }

    if !ends_with_exe_ignore_case(name) {
        return;
    }

    let os_name = OsString::from_wide(name);
    let full_path = dir.join(&os_name);
    let rel_path = full_path
        .strip_prefix(root)
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_else(|_| os_name.to_string_lossy().into_owned());
    let name = os_name.to_string_lossy().into_owned();
    entries.push(RawEntry {
        name,
        rel_path,
        full_path,
    });
}

fn ends_with_exe_ignore_case(name: &[u16]) -> bool {
    if name.len() < 4 {
        return false;
    }
    let tail = &name[name.len() - 4..];
    tail[0] == b'.' as u16
        && (tail[1] == b'e' as u16 || tail[1] == b'E' as u16)
        && (tail[2] == b'x' as u16 || tail[2] == b'X' as u16)
        && (tail[3] == b'e' as u16 || tail[3] == b'E' as u16)
}

fn finalize(raw: Vec<RawEntry>) -> Vec<ExeEntry> {
    let mut entries: Vec<ExeEntry> = raw
        .into_iter()
        .map(|r| {
            let lower_name = r.name.to_lowercase();
            let lower_rel = r.rel_path.to_lowercase();
            ExeEntry {
                name: r.name,
                rel_path: r.rel_path,
                full_path: r.full_path,
                lower_name,
                lower_rel,
            }
        })
        .collect();

    entries.sort_by(|a, b| {
        a.lower_name
            .cmp(&b.lower_name)
            .then_with(|| a.lower_rel.cmp(&b.lower_rel))
            .then_with(|| {
                a.full_path
                    .as_os_str()
                    .to_string_lossy()
                    .to_lowercase()
                    .cmp(&b.full_path.as_os_str().to_string_lossy().to_lowercase())
            })
    });

    let mut seen: HashSet<String> = HashSet::with_capacity(entries.len());
    entries.retain(|e| {
        let key = e
            .full_path
            .as_os_str()
            .to_string_lossy()
            .replace('/', "\\")
            .to_lowercase();
        seen.insert(key)
    });
    entries
}

/// Display label for one or more search directories.
pub fn directories_label(dirs: &[PathBuf]) -> String {
    match dirs {
        [] => String::new(),
        [one] => one.display().to_string(),
        [first, rest @ ..] => format!("{} 等 {} 个目录", first.display(), rest.len() + 1),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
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
                "flashlauncher-scan-{tag}-{}-{nanos}",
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

    fn touch(path: &Path) {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).unwrap();
        }
        fs::write(path, b"MZ").unwrap();
    }

    #[test]
    fn scans_recursively_and_filters_extensions_case_insensitively() {
        let dir = TempDir::new("recursive");
        let root = dir.path();
        touch(&root.join("Top.EXE"));
        touch(&root.join("not-an-exe.txt"));
        touch(&root.join("partial.exe.txt"));
        touch(&root.join("sub").join("Nested.exe"));
        touch(&root.join("sub").join("deeper").join("Deep.Exe"));
        fs::create_dir_all(root.join("folder.exe")).unwrap();

        let entries = scan_directories(&[root.to_path_buf()], true);
        let names: Vec<&str> = entries.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(names, vec!["Deep.Exe", "Nested.exe", "Top.EXE"]);
        let nested = entries.iter().find(|e| e.name == "Nested.exe").unwrap();
        assert_eq!(nested.rel_path, r"sub\Nested.exe");
        assert_eq!(nested.full_path, root.join("sub").join("Nested.exe"));
        assert_eq!(nested.lower_name, "nested.exe");

        let top_only = scan_directories(&[root.to_path_buf()], false);
        assert_eq!(top_only.len(), 1);
        assert_eq!(top_only[0].name, "Top.EXE");
    }

    #[test]
    fn missing_or_empty_roots_are_safe() {
        assert!(scan_directories(&[], true).is_empty());
        let dir = TempDir::new("missing");
        let entries = scan_directories(&[dir.path().join("does-not-exist")], true);
        assert!(entries.is_empty());
    }

    #[test]
    fn multiple_roots_merge_deduplicate_and_sort_deterministically() {
        let a = TempDir::new("multi-a");
        let b = TempDir::new("multi-b");
        touch(&a.path().join("zeta.exe"));
        touch(&a.path().join("shared.exe"));
        touch(&a.path().join("nested").join("alpha.exe"));
        touch(&b.path().join("shared.exe"));
        touch(&b.path().join("beta.EXE"));

        let roots = vec![a.path().to_path_buf(), b.path().to_path_buf()];
        let entries = scan_directories(&roots, true);
        let names: Vec<&str> = entries.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(
            names,
            vec![
                "alpha.exe",
                "beta.EXE",
                "shared.exe",
                "shared.exe",
                "zeta.exe"
            ]
        );
        // Two distinct shared.exe (different full paths) are kept; overlapping
        // roots pointing at the same dir are deduplicated.
        let nested_roots = vec![
            a.path().to_path_buf(),
            a.path().join("nested"),
            a.path().to_path_buf(),
        ];
        let entries = scan_directories(&nested_roots, true);
        let names: Vec<&str> = entries.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(names, vec!["alpha.exe", "shared.exe", "zeta.exe"]);

        // Determinism across repeated parallel runs.
        let first = scan_directories(&roots, true);
        for _ in 0..5 {
            assert_eq!(scan_directories(&roots, true), first);
        }
    }

    #[test]
    fn unicode_names_and_trailing_separators_work() {
        let dir = TempDir::new("unicode");
        touch(&dir.path().join("中文工具.exe"));
        let with_slash = PathBuf::from(format!("{}\\", dir.path().display()));
        let entries = scan_directories(&[with_slash], true);
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].name, "中文工具.exe");
        assert_eq!(entries[0].rel_path, "中文工具.exe");
    }

    #[test]
    fn directories_label_formats_single_and_multi() {
        assert_eq!(directories_label(&[]), "");
        assert_eq!(
            directories_label(&[PathBuf::from(r"D:\Install")]),
            r"D:\Install"
        );
        assert_eq!(
            directories_label(&[
                PathBuf::from(r"D:\Install"),
                PathBuf::from(r"E:\Tools"),
                PathBuf::from(r"E:\More"),
            ]),
            r"D:\Install 等 3 个目录"
        );
    }
}
