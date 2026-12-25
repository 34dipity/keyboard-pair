# Contribute to `keyboard-pair`

## Reproduce a problem

Read the [pairing guide](docs/README.md) and check for an [existing issue](https://github.com/34dipity/keyboard-pair/issues).
Describe the keyboard model, Linux distribution, BlueZ version, and the steps that led to the problem.
Mention whether you used the window or the terminal.
Describe what you expected and what happened.

Leave out pairing codes, device identifiers, and unedited logs.
Follow the [security policy](SECURITY.md) for sensitive reports.

## Test a change

Follow the [build instructions](docs/README.md#build-and-check-the-app) and install the [test dependencies](docs/README.md#test-pairing-without-a-physical-keyboard).
Use a branch from `main`.
For a behavior change, write a failing test and check why it fails before changing the implementation.
Keep each commit focused and use [Conventional Commits](https://www.conventionalcommits.org/en/v1.0.0/).

Run `mise x -- just test` while developing.
Run `mise x -- just check` before opening a pull request.
The tests use a virtual display and a private D-Bus session.
You can leave your keyboard paired.

Link the issue in the pull request.
Explain the user impact, the change, and the checks you ran.
Distinguish tests with a simulated keyboard from checks on hardware.

## Prepare a release

A merge doesn't publish a release.
For an approved release, verify the exact commit with `mise x -- just check` and the [full mutation tests](docs/mutation-testing.md).
Check the installed app on Linux with a Bluetooth keyboard.

Follow the [GitHub release procedure](https://docs.github.com/en/code-security/concepts/supply-chain-security/immutable-releases).
Create a draft and attach all verified files, checksums, and verification results before publishing.
Publish once.
Use a new version for corrections and leave published files and tags intact.
