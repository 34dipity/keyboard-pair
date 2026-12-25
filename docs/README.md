# Pair Bluetooth keyboards on Linux

## Pair a keyboard

Open **Keyboard Pairing** from the app menu and select **Scan**.
Put the keyboard in pairing mode.
Choose **Pair** beside the matching name and identifier.
The code appears in the same window.

![Keyboard Pairing shows a sample code for REALFORCE_2 with three of six digits entered.](images/pairing-code.png)

The screenshot uses a simulated keyboard.
Use the code in your own window.
Type all six digits on the selected keyboard, including any leading zeros.
Press Enter on that keyboard.
The app shows the number of digits entered when the keyboard reports it.
Wait for **Connected**.

Use **Cancel** to stop pairing or **Stop** to end a scan.
If a keyboard shows **Bluetooth off**, turn on its adapter in Bluetooth settings and scan again.
Press Ctrl+R to scan, Esc to cancel, or Ctrl+W to close the window.

## Choose a keyboard slot

On a REALFORCE R3, press Fn+P to start pairing.
Hold Fn and press an unused slot number from 1 to 4.
For example, Fn+2 corresponds to `REALFORCE_2`.
Check the [REALFORCE R3 manual](https://realforce.co.jp/support/manual/data/R3HA11.pdf) before reusing a slot.

Wake the keyboard and switch to its saved slot to reconnect.
The list updates when a saved keyboard wakes or disconnects.
Choose **Connect** if the app shows **Paired**.
For a wired connection, plug in the USB cable and press Fn+5.

## Use the terminal

Run `keyboard-pair status` to list known keyboards.
Run `keyboard-pair scan` to search for 15 seconds.
Choose a duration from 1 to 120 seconds.

```sh
keyboard-pair scan 5
```

Use the exact name or short identifier from the list.
Quote names that contain spaces.
If two keyboards share a name, use a unique identifier or choose a row in the window.
If you changed the pairing name on the keyboard, use the name in the list.

```sh
keyboard-pair pair REALFORCE_1
```

You can start the command before switching the keyboard to pairing mode.
The command waits up to 60 seconds for a missing device.
It reconnects a saved keyboard without starting another pairing request.
Press Ctrl+C to stop waiting.

The code appears on one line in the terminal.
The command requires a terminal on standard error for new pairings.
Avoid recording the terminal during entry.

## Pairing problems

Start pairing in Keyboard Pairing.
The [BlueZ agent](https://bluez.readthedocs.io/en/latest/agent-api/) handles requests that the app starts.
A request from a different Bluetooth app uses its own agent.

If pairing times out, put the keyboard back in pairing mode and scan again.
If Bluetooth restarts, the app clears the code and the device list.
Select **Scan** and choose the keyboard again.
The app supports keyboards that accept a six-digit code.
It leaves saved devices, trust settings, and desktop notification preferences intact.

## Build and check the app

Use Linux with BlueZ, GTK 4.14 or later, Git, and [mise](https://mise.jdx.dev/getting-started.html).
Install the [GTK development files](https://gtk-rs.org/gtk4-rs/stable/latest/book/installation_linux.html), `pkg-config`, a C compiler, `desktop-file-utils`, and `gtk-update-icon-cache`.
On Ubuntu 24.04, install the packages with `apt-get`.

```sh
sudo apt-get update
sudo apt-get install bluez build-essential ca-certificates curl desktop-file-utils \
  git gtk-update-icon-cache libgtk-4-dev librsvg2-common pkg-config
```

Clone the [repository](https://github.com/34dipity/keyboard-pair) and open its root directory.
Review [the tool versions](../mise.toml) before trusting the configuration.

```sh
mise trust
mise install
mise x -- just install
```

The installer places `keyboard-pair` in `~/.local/bin` and installs the menu entry and icon under the user data directory.
Add `~/.local/bin` to `PATH` for terminal access.

Install the test dependencies below before running `mise x -- just check`.
The command runs formatting checks, linters, type checks, tests, and scans for secrets and vulnerable dependencies.
On macOS it leaves out the app, because the app needs GTK and a Linux display.
Run `mise x -- just check-workflows` to check only the GitHub Actions configuration.
The dependency audit needs network access and Git.
It checks `Cargo.lock` with both the current [RustSec database](https://rustsec.org/) and the [revision the project pins](../tools/xtask/src/audit.rs).
After the first successful download, run `mise x -- just audit-snapshot` to repeat the pinned check without fetching advisories.
Run `mise x -- just audit` to fetch advisories, check the lockfile, and scan for secrets.

## Test pairing without a physical keyboard

Run `mise x -- just test` to check pairing on a private D-Bus session and a virtual display.
Install the DejaVu Sans font for the layout checks.
The tests need `dbus-daemon`, `dbus-run-session`, `gdbus`, `gtk-launch`, `script`, `timeout`, `xauth`, `xdotool`, and `xvfb-run`.

On Ubuntu 24.04, add the test tools after installing the build dependencies.

```sh
sudo apt-get install at-spi2-core dbus-daemon fonts-dejavu-core libglib2.0-bin \
  libgtk-3-bin util-linux xauth xdotool xvfb
mise x -- rustup component add rustfmt clippy
mise x -- just check
```

The [test service](../tests/bluez/pairing.rs) sends sample codes to the app and checks that the app removes its agent.
The [window tests](../tests/bluez/window.rs) check that the digits stay visible during entry and disappear on cancellation.

To check a saved keyboard on the computer, run `keyboard-pair status` and compare the result with the app window.
You can keep the existing pairing throughout the check.

Run `mise x -- just check-bluez` to [check the local Bluetooth interfaces](bluetooth.md#check-the-installed-bluez-interfaces).
The check needs `busctl` and a device that BlueZ already knows.

## Check the implementation

Read the [interface guide](interface.md) and [Bluetooth behavior](bluetooth.md) for the public specifications and the tests that exercise them.
The design records explain [where the code appears](adr/display-passkeys-in-the-pairing-client.md) and [what happens when BlueZ restarts](adr/end-pairing-when-bluez-restarts.md).

Run `mise x -- just mutations` to test mutations in the app and its test runner.
See [mutation testing](mutation-testing.md) for prerequisites, resource limits, and results.

Read [how to contribute](../CONTRIBUTING.md) to report a problem or propose a change.
Use the [private reporting channel](../SECURITY.md) for security concerns.
