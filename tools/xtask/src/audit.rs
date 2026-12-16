use super::{Result, status_code};
use std::{ffi::OsString, fs, path::Path, process::Command};

const REVISION: &str = "6ec1da012ca7d3ca50dbd106194d42cbf6d84f3b";

pub(super) fn snapshot() -> Result<u8> {
    let target = std::env::current_dir()?.join("target");
    let work = target.join(format!("rustsec-{}", std::process::id()));
    fs::create_dir(&work)?;
    let result = check(&work);
    fs::remove_dir_all(work)?;
    result
}

fn check(work: &Path) -> Result<u8> {
    let git = || {
        let mut command = Command::new("git");
        command
            .args(["--no-replace-objects", "-C", "target/advisory-db"])
            .env_remove("GIT_DIR")
            .env_remove("GIT_WORK_TREE")
            .env("GIT_INDEX_FILE", work.join("index"));
        command
    };
    eprintln!("Checking RustSec revision {REVISION}");
    let read = git().args(["read-tree", REVISION]).status()?;
    if !read.success() {
        return status_code(read);
    }

    let db = work.join("db");
    fs::create_dir(&db)?;
    let mut prefix = OsString::from("--prefix=");
    prefix.push(&db);
    prefix.push("/");
    let export = git()
        .args(["checkout-index", "--all"])
        .arg(prefix)
        .status()?;
    if !export.success() {
        return status_code(export);
    }
    status_code(
        Command::new("cargo")
            .args(["audit", "--no-fetch", "--db"])
            .arg(db)
            .status()?,
    )
}
