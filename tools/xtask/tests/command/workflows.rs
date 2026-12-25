use super::Project;
use std::{fs, process::Command};

const VALID: &str = r"name: Test
on: pull_request
permissions:
  contents: read
concurrency:
  group: test-${{ github.ref }}
  cancel-in-progress: true
jobs:
  check:
    name: Run checks
    runs-on: ubuntu-24.04
    timeout-minutes: 5
    steps:
      - name: Report success
        run: echo ok
";

fn check(source: &str, expected_error: Option<&str>) {
    let project = Project::new();
    fs::create_dir_all(project.0.join(".github/workflows")).unwrap();
    project.write(".github/workflows/check.yml", source);
    let output = Command::new("mise")
        .current_dir("../..")
        .args(["x", "--", "just", "check-workflows"])
        .arg(project.0.join(".github/workflows"))
        .output()
        .unwrap();
    let report = format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        output.status.success(),
        expected_error.is_none(),
        "{report}"
    );
    if let Some(reason) = expected_error {
        assert!(report.contains(reason), "{report}");
    }
}

#[test]
fn accept_a_read_only_workflow() {
    check(VALID, None);
}

#[test]
fn reject_unknown_job_options() {
    check(
        &VALID.replace("timeout-minutes:", "timeout-second:"),
        Some("unexpected key"),
    );
}

#[test]
fn reject_unrestricted_write_access() {
    check(
        &VALID.replace("permissions:\n  contents: read", "permissions: write-all"),
        Some("excessive-permissions"),
    );
}

#[test]
fn reject_a_moving_action_tag() {
    check(
        &VALID.replace("run: echo ok", "uses: jdx/mise-action@v5"),
        Some("unpinned-uses"),
    );
}

fn just(args: &[&str]) -> String {
    let output = Command::new("mise")
        .current_dir("../..")
        .args(["x", "--", "just"])
        .args(args)
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    String::from_utf8(output.stdout).unwrap().trim().to_owned()
}

#[test]
fn mutation_archives_use_distinct_paths_for_distinct_releases() {
    for tool in ["mutants", "just"] {
        let archive = |tag: &str| {
            just(&[
                "--set",
                &format!("{tool}_tag"),
                tag,
                "--evaluate",
                &format!("{tool}_archive"),
            ])
        };
        assert_ne!(archive("1.2.3"), archive("1.2.4"));
    }
}

#[test]
fn mutation_recipes_use_the_project_version_of_just() {
    let tag = just(&["--evaluate", "just_tag"]);
    assert_eq!(just(&["--version"]), format!("just {tag}"));
}

#[test]
fn only_linux_needs_the_app_and_a_display_for_the_check() {
    let plan = Command::new("mise")
        .current_dir("../..")
        .args(["x", "--", "just", "--dry-run", "check"])
        .output()
        .unwrap();
    let commands = String::from_utf8(plan.stderr).unwrap();
    assert!(plan.status.success(), "{commands}");
    let desktop = ["--workspace", "xvfb-run"];
    let needed = desktop.map(|word| commands.contains(word));
    assert_eq!(needed, [cfg!(target_os = "linux"); 2], "{commands}");
}
