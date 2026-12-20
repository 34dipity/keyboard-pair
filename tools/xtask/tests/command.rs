#[path = "command/bluez.rs"]
mod bluez;
#[cfg(feature = "workflow-tests")]
#[path = "command/workflows.rs"]
mod workflows;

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

impl Project {
    fn fixtures(&self, first_status: u8) {
        use serde_json::json;
        let id = format!("sha256:{}", "b".repeat(64));
        self.write("target/mutation-image", &id);
        let recipes = r#"
_mutation-inventory image:
    @test "{{image}}" = "IMAGE"
    @head -1 inventory

_mutation-slice image index count run:
    @test "{{image}}" = "IMAGE"
    @test "{{count}}" = "2"
    @mkdir -p "target/mutation/results/{{run}}/{{index}}-{{count}}/mutants.out"
    @cp "shard-{{index}}" "target/mutation/results/{{run}}/{{index}}-{{count}}/mutants.out/outcomes.json"
    @exit {{ if index == "0" { "STATUS" } else { "0" } }}
"#;
        self.write(
            "justfile",
            &recipes
                .replace("IMAGE", &id)
                .replace("STATUS", &first_status.to_string()),
        );
        let inventory: Vec<_> = (0..13)
            .map(|n| json!({"name":format!("candidate-{n}"),"package":if n<7 {"keyboard-pair"} else {"xtask"}}))
            .collect();
        self.write("inventory", &json!(inventory).to_string());
        for (index, items) in inventory.chunks(7).enumerate() {
            let mut outcomes = vec![json!({
                "scenario":"Baseline","summary":"Success",
                "phase_results":[{"phase":"Build","process_status":"Success"},{"phase":"Test","process_status":"Success"}]
            })];
            for item in items {
                let mut row = outcomes[0].clone();
                row["scenario"] = json!({"Mutant":item});
                if first_status == 2 && index == 0 {
                    row["summary"] = json!("MissedMutant");
                } else {
                    row["summary"] = json!("CaughtMutant");
                    row["phase_results"][1]["process_status"] = json!({"Failure":101});
                }
                outcomes.push(row);
            }
            self.write(
                &format!("shard-{index}"),
                &json!({"outcomes":outcomes}).to_string(),
            );
        }
    }
}

#[test]
fn an_inventory_failure_stops_before_any_shard_runs() {
    let project = Project::new();
    project.fixtures(0);
    project.write("justfile", "_mutation-inventory image:\n    @exit 27\n");
    let result = project.run(&["mutations"]);
    assert_eq!(result.status.code(), Some(27), "{result:?}");
    assert!(
        String::from_utf8(result.stderr)
            .unwrap()
            .contains("Mutation inventory failed")
    );
    assert!(!project.0.join("target/mutation/results").exists());
}

#[test]
fn a_missing_or_invalid_report_identifies_the_failed_shard() {
    for file_present in [true, false] {
        let project = Project::new();
        project.fixtures(0);
        let expected = if file_present {
            project.write("shard-1", r#"{"outcomes":[]}"#);
            "Shard 1/2"
        } else {
            let file = fs::read_to_string(project.0.join("justfile")).unwrap();
            project.write("justfile", &file.replace("outcomes.json", "other-report"));
            "0-2/mutants.out/outcomes.json"
        };
        let output = project.run(&["mutations"]);
        assert_eq!(output.status.code(), Some(1));
        assert!(
            String::from_utf8(output.stderr).unwrap().contains(expected),
            "{expected}"
        );
        assert!(
            !String::from_utf8(output.stdout)
                .unwrap()
                .contains("13 caught")
        );
    }
}

#[test]
fn reject_lists_that_leave_either_package_untested() {
    for (package, missing) in [("keyboard-pair", "xtask"), ("xtask", "keyboard-pair")] {
        let project = Project::new();
        project.fixtures(0);
        let list: Vec<_> = (0..13)
            .map(|n| serde_json::json!({"name":format!("candidate-{n}"),"package":package}))
            .collect();
        project.write("inventory", &serde_json::to_string(&list).unwrap());
        let result = project.run(&["mutations"]);
        assert!(
            !result.status.success(),
            "accepted incomplete package list for {package}"
        );
        assert!(String::from_utf8(result.stderr).unwrap().contains(missing));
        assert!(!project.0.join("target/mutation/results").exists());
    }
}

#[test]
fn run_every_shard_once_in_a_fresh_directory_and_propagate_failures() {
    let project = Project::new();
    for (status, summary) in [(0, "13 caught"), (2, "7 missed")] {
        project.fixtures(status);
        let result = project.run(&["mutations"]);
        assert_eq!(result.status.code(), Some(status.into()), "{result:?}");
        assert!(String::from_utf8(result.stdout).unwrap().contains(summary));
    }
    let runs = project.0.join("target/mutation/results");
    assert_eq!(fs::read_dir(&runs).unwrap().count(), 2);
    for dir in fs::read_dir(runs).unwrap() {
        assert_eq!(fs::read_dir(dir.unwrap().path()).unwrap().count(), 2);
    }
    for status in [4, 124] {
        project.fixtures(status);
        let result = project.run(&["mutations"]);
        assert_eq!(result.status.code(), Some(status.into()), "{result:?}");
        assert!(!result.status.success());
    }
}

impl Drop for Project {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}

#[test]
fn audit_snapshot_checks_the_pinned_tree_and_propagates_each_failure() {
    let project = Project::new();
    let fixtures = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/audit");
    for (stage, exit) in [("", 0), ("read", 17), ("export", 18), ("audit", 19)] {
        let result = Command::new(env!("CARGO_BIN_EXE_xtask"))
            .arg("audit-snapshot")
            .current_dir(&project.0)
            .env("PATH", &fixtures)
            .env("FAIL_STAGE", stage)
            .output()
            .unwrap();
        assert_eq!(
            result.status.code(),
            Some(exit),
            "snapshot stage {stage}: {result:?}"
        );
        if exit == 0 {
            let stdout = String::from_utf8(result.stdout).unwrap();
            assert!(
                stdout
                    .lines()
                    .any(|line| line.len() == 40 && line.bytes().all(|b| b.is_ascii_hexdigit()))
            );
        }
        let entries = fs::read_dir(project.0.join("target")).unwrap();
        assert_eq!(entries.count(), 1, "left temporary files after {stage}");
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
