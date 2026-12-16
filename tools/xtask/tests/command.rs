use std::fs;
use std::path::PathBuf;
use std::process::{Command, Output};
use std::sync::atomic::{AtomicUsize, Ordering};

struct Project(PathBuf);

impl Project {
    fn new() -> Self {
        static INDEX: AtomicUsize = AtomicUsize::new(0);
        let index = INDEX.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "keyboard-pair-xtask-{}-{index}",
            std::process::id()
        ));
        fs::create_dir(&path).unwrap();
        let project = Self(path);
        fs::create_dir_all(project.0.join("target/mutation")).unwrap();
        project
    }

    fn run(&self, args: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_xtask"))
            .current_dir(&self.0)
            .args(args)
            .output()
            .unwrap()
    }

    fn write(&self, path: &str, contents: &str) {
        fs::write(self.0.join(path), contents).unwrap();
    }
}

impl Drop for Project {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}

#[test]
fn help_and_usage_never_start_a_container() {
    let project = Project::new();
    for args in [&[][..], &["--help"], &["-h"]] {
        let out = project.run(args);
        assert!(out.status.success());
        assert!(
            String::from_utf8(out.stdout)
                .unwrap()
                .contains("xtask mutations")
        );
    }
    for args in [&["unknown"][..], &["mutations", "extra"]] {
        let out = project.run(args);
        assert_eq!(out.status.code(), Some(1));
        assert!(
            String::from_utf8(out.stderr)
                .unwrap()
                .contains("xtask mutations")
        );
    }
}

#[test]
fn require_an_immutable_image_and_exclusive_access_to_the_build_cache() {
    let project = Project::new();
    let valid = format!("sha256:{}", "a".repeat(64));
    for image in [
        "",
        "rust:latest",
        "sha256:1234",
        &format!("sha256:{}", "z".repeat(64)),
        &format!("{valid}\n{valid}"),
    ] {
        project.write("target/mutation-image", image);
        let out = project.run(&["mutations"]);
        assert_eq!(out.status.code(), Some(1));
        assert!(String::from_utf8(out.stderr).unwrap().contains("image ID"));
    }
    project.write("target/mutation-image", &valid);
    let guard = fs::File::create(project.0.join("target/mutation/runner.lock")).unwrap();
    guard.try_lock().unwrap();
    let out = project.run(&["mutations"]);
    assert_eq!(out.status.code(), Some(1));
    assert!(String::from_utf8(out.stderr).unwrap().contains("lock"));
}
