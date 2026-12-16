use super::Campaign;
use serde_json::{Value, json};

fn baseline() -> Value {
    json!({
        "scenario": "Baseline", "summary":"Success",
        "phase_results": [
            {"phase":"Build", "process_status":"Success"},
            {"phase":"Test", "process_status":"Success"}
        ]
    })
}

fn caught(name: &str) -> Value {
    let mut row = baseline();
    row["scenario"] = json!({"Mutant":{"name":name,"package":"keyboard-pair"}});
    row["summary"] = json!("CaughtMutant");
    row["phase_results"][1]["process_status"] = json!({"Failure":101});
    row
}

fn unviable(name: &str) -> Value {
    json!({
        "scenario":{"Mutant":{"name":name,"package":"keyboard-pair"}}, "summary":"Unviable",
        "phase_results":[{"phase":"Build","process_status":{"Failure":101}}]
    })
}

fn inventory(names: &[&str]) -> String {
    Value::Array(
        names
            .iter()
            .map(|name| json!({"name":name,"package":"keyboard-pair"}))
            .collect(),
    )
    .to_string()
}

fn report(entries: &[Value]) -> String {
    json!({"outcomes":entries}).to_string()
}

#[test]
fn stay_with_the_package_named_in_the_inventory() {
    let mut run = Campaign::from_list(&inventory(&["a"])).unwrap();
    let mut wrong = caught("a");
    wrong["scenario"]["Mutant"]["package"] = json!("xtask");
    assert!(
        run.record(&report(&[baseline(), wrong]), 0).is_err(),
        "accepted another package"
    );
}

#[test]
fn keep_misses_and_timeouts_distinct_even_without_any_detections() {
    let mut missed = caught("a");
    missed["summary"] = json!("MissedMutant");
    missed["phase_results"][1]["process_status"] = json!("Success");
    let mut timeout = caught("b");
    timeout["summary"] = json!("Timeout");
    timeout["phase_results"][1]["process_status"] = json!("Timeout");
    let mut build_timeout = unviable("c");
    build_timeout["summary"] = json!("Timeout");
    build_timeout["phase_results"][0]["process_status"] = json!("Timeout");
    for (name, entry, code) in [
        ("a", &missed, 2),
        ("b", &timeout, 3),
        ("c", &build_timeout, 3),
    ] {
        let mut run = Campaign::from_list(&inventory(&[name])).unwrap();
        let batch = report(&[baseline(), entry.clone()]);
        for bad in [0, 1, 4, 124, 137] {
            assert!(run.record(&batch, bad).is_err());
        }
        run.record(&batch, code)
            .expect("record a complete failed shard");
        let counts = run.finish().unwrap();
        assert_eq!(counts.exit_code(), code);
        assert_eq!(counts.caught, 0);
        assert_eq!(counts.unviable, 0);
    }
    let mut run = Campaign::from_list(&inventory(&["a", "b", "d"])).unwrap();
    run.record(&report(&[baseline(), timeout]), 3).unwrap();
    run.record(&report(&[baseline(), missed, caught("d")]), 2)
        .unwrap();
    assert_eq!(run.total(), 3);
    let counts = run.finish().unwrap();
    assert_eq!(counts.exit_code(), 3);
    assert_eq!(counts.caught, 1);
}

#[test]
fn every_candidate_has_one_result_after_a_passing_baseline() {
    let mut run = Campaign::from_list(&inventory(&["a", "b", "c"])).unwrap();
    assert_eq!(run.total(), 3);
    run.record(&report(&[baseline(), caught("a"), unviable("b")]), 0)
        .unwrap();
    assert_eq!(run.total(), 3);
    run.record(&report(&[baseline(), caught("c")]), 0).unwrap();
    assert_eq!(run.total(), 3);
    let counts = run.finish().unwrap();
    assert_eq!(counts.caught, 2);
    assert_eq!(counts.unviable, 1);
    assert_eq!(counts.exit_code(), 0);
}

#[test]
fn reject_empty_duplicate_incomplete_and_foreign_results() {
    for names in [&[][..], &["a", "a"], &[""]] {
        assert!(Campaign::from_list(&inventory(names)).is_err());
    }
    let start = || Campaign::from_list(&inventory(&["a", "b"])).unwrap();
    for invalid in [
        vec![caught("a")],
        vec![baseline()],
        vec![baseline(), baseline(), caught("a")],
        vec![baseline(), caught("a"), caught("a")],
        vec![baseline(), unviable("unknown")],
    ] {
        assert!(start().record(&report(&invalid), 0).is_err(), "{invalid:?}");
    }
    let mut run = start();
    run.record(&report(&[baseline(), caught("a")]), 0).unwrap();
    assert!(run.finish().is_err());
    let mut run = start();
    run.record(&report(&[baseline(), caught("a")]), 0).unwrap();
    assert!(
        run.record(&report(&[baseline(), unviable("a")]), 0)
            .is_err()
    );
}

#[test]
fn a_rejected_batch_cannot_consume_names_or_increase_counts() {
    let mut run = Campaign::from_list(&inventory(&["a", "b"])).unwrap();
    for rejected in [
        report(&[baseline(), caught("a"), caught("unknown")]),
        report(&[baseline(), unviable("a"), caught("a")]),
        report(&[baseline(), caught("a"), baseline()]),
        String::from("{"),
    ] {
        assert!(run.record(&rejected, 0).is_err());
        assert_eq!(run.total(), 2);
    }
    run.record(&report(&[baseline(), caught("a"), caught("b")]), 0)
        .unwrap();
    let counts = run.finish().unwrap();
    assert_eq!(
        (
            counts.caught,
            counts.unviable,
            counts.missed,
            counts.timeouts
        ),
        (2, 0, 0, 0)
    );
}

#[test]
fn a_build_failure_does_not_count_as_a_test_detection() {
    let mut wrong_phase = unviable("a");
    wrong_phase["summary"] = json!("CaughtMutant");
    let mut wrong_exit = caught("a");
    wrong_exit["phase_results"][1]["process_status"] = json!({"Failure":137});
    for invalid in [wrong_phase, wrong_exit] {
        let mut run = Campaign::from_list(&inventory(&["a"])).unwrap();
        assert!(run.record(&report(&[baseline(), invalid]), 0).is_err());
    }
    let mut run = Campaign::from_list(&inventory(&["a"])).unwrap();
    run.record(&report(&[baseline(), unviable("a")]), 0)
        .unwrap();
    assert!(run.finish().is_err());
}
