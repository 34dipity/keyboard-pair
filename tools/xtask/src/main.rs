mod audit;
mod bluez;

use std::{
    error::Error,
    fs,
    path::Path,
    process::{Command, ExitCode, ExitStatus, Stdio},
    time::{SystemTime, UNIX_EPOCH},
};
use xtask::Campaign;

const HELP: &str = "\
Usage: xtask mutations
       xtask check-bluez
       xtask audit-snapshot

Run workspace mutations, inspect BlueZ, or check the pinned RustSec advisories.";
const CACHE: &str = "target/mutation";
const BATCH_SIZE: usize = 12;

type Result<T> = std::result::Result<T, Box<dyn Error>>;

enum Task {
    Help,
    Mutations,
    CheckBluez,
    AuditSnapshot,
}

impl Task {
    fn parse() -> Result<Self> {
        let args: Vec<_> = std::env::args_os().skip(1).collect();
        match args.as_slice() {
            [] => Ok(Self::Help),
            [arg] if arg == "-h" || arg == "--help" => Ok(Self::Help),
            [arg] if arg == "mutations" => Ok(Self::Mutations),
            [arg] if arg == "check-bluez" => Ok(Self::CheckBluez),
            [arg] if arg == "audit-snapshot" => Ok(Self::AuditSnapshot),
            _ => Err(HELP.into()),
        }
    }
}

fn main() -> ExitCode {
    match Task::parse().and_then(run) {
        Ok(exit) => ExitCode::from(exit),
        Err(error) => {
            eprintln!("xtask: {error}");
            ExitCode::FAILURE
        }
    }
}

fn run(task: Task) -> Result<u8> {
    match task {
        Task::Help => {
            println!("{HELP}");
            Ok(0)
        }
        Task::Mutations => mutations(),
        Task::CheckBluez => bluez::check(),
        Task::AuditSnapshot => audit::snapshot(),
    }
}

fn status_code(status: ExitStatus) -> Result<u8> {
    u8::try_from(
        status
            .code()
            .ok_or_else(|| format!("Command interrupted: {status}"))?,
    )
    .map_err(Into::into)
}

fn mutations() -> Result<u8> {
    let cache = Path::new(CACHE);
    fs::create_dir_all(cache)?;
    let lock = fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(cache.join("runner.lock"))?;
    lock.try_lock()
        .map_err(|error| format!("Cannot lock the mutation cache: {error}"))?;
    let image = fs::read_to_string("target/mutation-image")?;
    let image = image.trim();
    let digest = image
        .strip_prefix("sha256:")
        .filter(|hash| hash.len() == 64 && hash.bytes().all(|b| b.is_ascii_hexdigit()))
        .ok_or("Invalid mutation image ID")?;
    let list = Command::new("just")
        .args(["_mutation-inventory", image])
        .stderr(Stdio::inherit())
        .output()?;
    if !list.status.success() {
        eprintln!("Mutation inventory failed: {}", list.status);
        return status_code(list.status);
    }
    let mut campaign = Campaign::for_workspace(std::str::from_utf8(&list.stdout)?)?;
    let total = campaign.total();
    let shards = total.div_ceil(BATCH_SIZE);
    let time = SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos();
    let run = format!("{digest}-{time}");
    let root = cache.join("results");
    fs::create_dir_all(&root)?;
    let results = root.join(&run);
    fs::create_dir(&results)?;
    println!("Checking {total} mutants in {shards} shards using {image}");
    println!("Results in {}", results.display());
    for index in 0..shards {
        println!("Shard {index}/{shards}");
        let status = Command::new("just")
            .args([
                "_mutation-slice",
                image,
                &index.to_string(),
                &shards.to_string(),
                &run,
            ])
            .status()?;
        let exit = status_code(status)?;
        if !matches!(exit, 0 | 2 | 3) {
            eprintln!("Mutation shard {index}/{shards} failed: {status}");
            return Ok(exit);
        }
        let path = results.join(format!("{index}-{shards}/mutants.out/outcomes.json"));
        let report = fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        campaign
            .record(&report, exit)
            .map_err(|e| format!("Shard {index}/{shards}: {e}"))?;
    }
    let counts = campaign.finish()?;
    println!(
        "{total} mutants: {} caught, {} missed, {} timed out, {} unviable",
        counts.caught, counts.missed, counts.timeouts, counts.unviable
    );
    Ok(counts.exit_code())
}
