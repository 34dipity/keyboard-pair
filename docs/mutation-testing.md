# Mutation testing

## Run the checks

Run `mise x -- just check` before mutation testing.
The fast checks include the [runner tests](../tools/xtask/tests/command.rs) and [result checks](../tools/xtask/src/tests.rs).
They run without Docker.

Use an x86-64 Linux host with Docker, GitHub CLI, and access to public releases.
The [build recipe](../justfile) pins the release tags and checksums for cargo-mutants and just.
It downloads each release to a separate path.
The [container build](../checks/mutation.Dockerfile) pins the Rust image and verifies both archives before extraction.

Preview the [candidate list](https://mutants.rs/list.html) for both packages in the [Cargo workspace](https://doc.rust-lang.org/cargo/reference/workspaces.html).

```sh
mise x -- just mutation-list
```

Run the full [workspace inventory](https://mutants.rs/workspaces.html) for the app and its test runner.

```sh
mise x -- just mutations
```

## Understand the run

The [runner](../tools/xtask/src/main.rs) uses one image ID for the inventory and all [shards](https://mutants.rs/shards.html).
The runner processes up to 12 candidates per shard in sequence without shuffling.
Each shard builds and tests the original source before testing changes.
The app tests use a private D-Bus daemon and a virtual display.
The runner tests use local fixtures to check the command and reports without launching more containers.

The container runs [in place](https://mutants.rs/in-place.html) on a copy of the source.
It mounts `target/mutation` for the build cache and results.
A lock prevents two runs from using the same cache at once.
The container has no network access.
Each shard has a 15-minute limit, two CPUs, 2 GiB of memory, no swap, and a limit of 256 processes.
A build has 420 seconds and a test run has 90 seconds.
The GTK tests share the main thread.
If a change prevents the window from loading, each [window test](../tests/bluez/window.rs) can spend four seconds waiting.
The remaining time covers the other tests and the result report.

## Interpret the results

The command prints the image ID and a fresh directory under `target/mutation/results`.
Each shard writes its native reports, diffs, and logs under `mutants.out`.
The [result checker](../tools/xtask/src/lib.rs) compares every name in `outcomes.json` with the initial inventory.
The inventory must include both `keyboard-pair` and `xtask`.
The checker rejects missing, duplicate, and unexpected results.
It also checks that each result belongs to the package in the inventory.

A caught mutant built and failed a test.
A missed mutant passed the tests.
An unviable mutant failed to build.
A [timeout](https://mutants.rs/timeouts.html) leaves the outcome unresolved.

The [exit code](https://mutants.rs/exit-codes.html) is 2 for missed mutants or 3 for timeouts.
A timeout takes precedence when both occur.
A successful run requires a passing baseline in every shard and at least one viable mutant.
Every viable mutant must fail a test.

Review the failed phase and log before drawing conclusions.
A broken environment can also cause a build or test failure.
A clean run covers the operators and sources in the inventory.
Compatibility with a specific keyboard still needs a hardware test.
