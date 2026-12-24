mod common;

use common::{TempDir, write_file};
use flashlauncher::launcher::launch_exe;
use std::fs;
use std::path::PathBuf;
use std::time::{Duration, Instant};

#[test]
fn shell_execute_launches_the_marker_fixture() {
    let src = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("fixtures")
        .join("target")
        .join("MarkerTest.exe");
    assert!(src.exists(), "missing fixture {}", src.display());

    let dir = TempDir::new("launch");
    let exe = dir.path().join("MarkerTest.exe");
    write_file(&exe, &fs::read(&src).unwrap());
    let marker = dir.path().join("marker.txt");

    launch_exe(&exe, None).expect("launch marker fixture");

    let deadline = Instant::now() + Duration::from_secs(10);
    while !marker.exists() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(marker.exists(), "marker file was not created");
    let content = fs::read_to_string(&marker).unwrap();
    assert!(
        content.contains("launched-by-flashlauncher"),
        "unexpected marker content: {content:?}"
    );
}
