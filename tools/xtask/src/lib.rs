use serde::Deserialize;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Deserialize)]
struct Mutant {
    name: String,
    package: String,
}

#[derive(Deserialize)]
enum Scenario {
    Baseline,
    Mutant(Mutant),
}

#[derive(Deserialize)]
enum Status {
    Success,
    Failure(i32),
    Timeout,
}

#[derive(Deserialize)]
#[serde(tag = "phase", content = "process_status")]
enum Phase {
    Build(Status),
    Test(Status),
}

#[derive(Deserialize)]
enum Summary {
    Success,
    CaughtMutant,
    Unviable,
    MissedMutant,
    Timeout,
}

#[derive(Deserialize)]
struct Outcome {
    scenario: Scenario,
    summary: Summary,
    phase_results: Vec<Phase>,
}

#[derive(Deserialize)]
struct Report {
    outcomes: Vec<Outcome>,
}

#[derive(Default)]
pub struct Counts {
    pub caught: usize,
    pub unviable: usize,
    pub missed: usize,
    pub timeouts: usize,
}

impl Counts {
    pub fn exit_code(&self) -> u8 {
        match (self.timeouts, self.missed) {
            (0, 0) => 0,
            (0, _) => 2,
            _ => 3,
        }
    }
}

pub struct Campaign {
    remaining: BTreeMap<String, String>,
    counts: Counts,
}

impl Campaign {
    pub fn for_workspace(list: &str) -> Result<Self, String> {
        let campaign = Self::from_list(list)?;
        for package in ["keyboard-pair", env!("CARGO_PKG_NAME")] {
            if !campaign.remaining.values().any(|value| value == package) {
                return Err(format!("No mutation candidates for {package}"));
            }
        }
        Ok(campaign)
    }

    fn from_list(list: &str) -> Result<Self, String> {
        let mutations: Vec<Mutant> =
            serde_json::from_str(list).map_err(|e| format!("Invalid mutant list: {e}"))?;
        let mut remaining = BTreeMap::new();
        for mutant in mutations {
            if mutant.name.trim().is_empty()
                || remaining.insert(mutant.name, mutant.package).is_some()
            {
                return Err("Missing or duplicate mutant name".into());
            }
        }
        if remaining.is_empty() {
            return Err("No mutation candidates".into());
        }
        Ok(Self {
            remaining,
            counts: Counts::default(),
        })
    }

    pub fn total(&self) -> usize {
        self.remaining.len()
            + self.counts.caught
            + self.counts.unviable
            + self.counts.missed
            + self.counts.timeouts
    }

    pub fn record(&mut self, report: &str, exit: u8) -> Result<(), String> {
        use Phase::{Build, Test};
        use Status::{Failure, Success};

        let Report { outcomes } =
            serde_json::from_str(report).map_err(|e| format!("Invalid mutation results: {e}"))?;
        let mut entries = outcomes.into_iter();
        let baseline = entries.next().ok_or("Missing baseline")?;
        if !matches!(
            (
                baseline.scenario,
                baseline.summary,
                baseline.phase_results.as_slice()
            ),
            (
                Scenario::Baseline,
                Summary::Success,
                [Build(Success), Test(Success)]
            )
        ) {
            return Err("Baseline must pass before testing mutations".into());
        }
        let mut batch = Counts::default();
        let mut names = BTreeSet::new();
        for entry in entries {
            let Scenario::Mutant(Mutant { name, package }) = entry.scenario else {
                return Err("Repeated baseline".into());
            };
            if self.remaining.get(&name) != Some(&package) || !names.insert(name.clone()) {
                return Err(format!("Unknown or repeated mutant: {name}"));
            }
            match (entry.summary, entry.phase_results.as_slice()) {
                (Summary::CaughtMutant, [Build(Success), Test(Failure(101))]) => batch.caught += 1,
                (Summary::Unviable, [Build(Failure(101))]) => batch.unviable += 1,
                (Summary::MissedMutant, [Build(Success), Test(Success)]) => batch.missed += 1,
                (
                    Summary::Timeout,
                    [Build(Status::Timeout)] | [Build(Success), Test(Status::Timeout)],
                ) => batch.timeouts += 1,
                _ => return Err(format!("Inconsistent phase results for {name}")),
            }
        }
        if names.is_empty() || exit != batch.exit_code() {
            return Err(format!("Incomplete shard or inconsistent exit code {exit}"));
        }
        self.remaining.retain(|name, _| !names.contains(name));
        self.counts.caught += batch.caught;
        self.counts.unviable += batch.unviable;
        self.counts.missed += batch.missed;
        self.counts.timeouts += batch.timeouts;
        Ok(())
    }

    pub fn finish(self) -> Result<Counts, String> {
        if let Some((missing, _)) = self.remaining.first_key_value() {
            return Err(format!("Missing result for {missing}"));
        }
        if self.counts.caught == 0 && self.counts.exit_code() == 0 {
            return Err("No viable mutants tested".into());
        }
        Ok(self.counts)
    }
}

#[cfg(test)]
mod tests;
