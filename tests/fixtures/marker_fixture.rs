//! Minimal test fixture: a GUI-subsystem executable that writes `marker.txt`
//! next to itself when launched. Used by integration tests and UI smoke tests.

#![windows_subsystem = "windows"]

fn main() {
    let Ok(exe) = std::env::current_exe() else {
        return;
    };
    let marker = exe.with_file_name("marker.txt");
    let _ = std::fs::write(marker, "launched-by-flashlauncher\n");
}
