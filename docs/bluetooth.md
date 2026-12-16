# Bluetooth discovery and pairing

## Find keyboards

The client reads [managed objects](https://dbus.freedesktop.org/doc/dbus-specification.html#standard-interfaces-objectmanager) from BlueZ on the system bus.
The client listens for interface changes and [property changes](https://dbus.freedesktop.org/doc/dbus-specification.html#standard-interfaces-properties) before requesting a snapshot.
The window tracks the connection while the list is open, even between scans.
The client refreshes rows only when the keyboard list changes.
A [change of service](adr/end-pairing-when-bluez-restarts.md) clears the list and requires a fresh scan.

Each powered [adapter](https://bluez.readthedocs.io/en/latest/adapter-api/) can start a discovery session.
The client stops only the sessions it started, including when a later adapter fails.
A keyboard on an inactive adapter has no action in the window.

[Device1](https://bluez.readthedocs.io/en/latest/device-api/) supplies the device path, the Bluetooth metadata, and the `Name` and `Alias` properties.
The short identifier combines the adapter name with the last four hexadecimal digits of the device address.
The full object path identifies the selected device during a request.
The command rejects ambiguous names and identifiers.

## Identify a keyboard

The [Bluetooth Assigned Numbers](https://www.bluetooth.com/wp-content/uploads/Files/Specification/Assigned_Numbers.pdf) define the keyboard appearance as `0x03C1`.
Section 2.8 defines the Class of Device format.
The [Baseband Specification](https://www.bluetooth.com/wp-content/uploads/Files/Specification/HTML/Core-61/out/en/br-edr-controller/baseband-specification.html) defines a 24-bit field.
Keyboard Pairing checks the two low bits for zero and the major device class for Peripheral.
It accepts the keyboard and combination keyboard categories in section 2.8.2.5.

The app also accepts the BlueZ icon name `input-keyboard`.
When all three hints are absent, the app recognizes the default names `REALFORCE_1` through `REALFORCE_4`.
The app displays `Alias` when present and preserves `Name` for selection.
A [custom pairing name](https://realforce.co.jp/support/manual/html/r3_pairing.html) can replace the default name on the keyboard.

The [battery interface](https://bluez.readthedocs.io/en/latest/battery-api/) reports a percentage as a byte.
The app omits the charge if the property is absent or exceeds 100.

## Code entry

The app registers a [BlueZ agent](https://bluez.readthedocs.io/en/latest/agent-api/) with the `DisplayOnly` capability on the connection that calls `Pair`.
The desktop keeps its default agent.
The app accepts display requests from the original BlueZ connection for the selected keyboard.

`DisplayPasskey` takes an object path, a 32-bit unsigned passkey, and a 16-bit unsigned count.
The app displays six decimal digits and accepts counts from zero through six.
The count can fall when the user corrects an entry.
The app rejects a different code during entry.

`DisplayPinCode` takes an object path and a string.
The app accepts one six-digit PIN and shows no entry count.
Both display methods return an empty reply.

`Cancel` clears the code while the client waits for the outcome of `Pair`.
`Release` clears the code and ends the registration.
The client also clears the code on completion, cancellation, and [service loss](adr/end-pairing-when-bluez-restarts.md).

## Reconnect a saved keyboard

The [BlueZ 5.72 device properties](https://manpages.ubuntu.com/manpages/noble/man5/org.bluez.Device.5.html) distinguish pairing, bonding, and the active connection.
The client checks `Paired` and `Bonded` before calling `Pair`.
A saved keyboard can reconnect through `Connect`.
The app reads `Connected` again before reporting success, even if BlueZ reports `AlreadyConnected`.
The client leaves device removal and trust settings to the desktop.

## Check the installed BlueZ interfaces

Run `mise x -- just check-bluez` with BlueZ running and at least one known device.
The [checker](../tools/xtask/src/bluez.rs) asks [busctl](https://www.freedesktop.org/software/systemd/man/latest/busctl.html) for [introspection XML](https://dbus.freedesktop.org/doc/dbus-specification.html#introspection-format).
The check leaves the service, discovery sessions, and pairings untouched.

The checker compares the methods of `ObjectManager`, `AgentManager1`, `Adapter1`, and `Device1` with the signatures the app uses.
It checks the types and read access of the properties the app reads.
The check targets BlueZ 5.72 and requires `Bonded`.
The client can also use `Paired` on systems without `Bonded`.

The checker tests optional keyboard properties and `Battery1` when present.
It reports interface names and omits device addresses.
The [fixtures](../tools/xtask/tests/command/bluez.rs) cover missing members, incorrect types, and incomplete reads.
The check covers the declared interfaces.
Pairing behavior needs a separate test.

## Check the behavior

Run `mise x -- just test` to exercise the [device rules](../src/devices.rs) and [six-digit codes](../src/passkey.rs).
The tests check all 1,000,000 passkeys and all 65,536 appearance values.
They also check all combinations of the lower 13 Class of Device bits with four patterns in the upper bits.

The [display model](../src/bluez/pairing/tests.rs) checks 8,192 sequences.
Each sequence starts with an idle or active agent and contains four events from a set of eight.
The model predicts the reply and the visible code from the event history.
The events cover corrections, a different code, legacy entry, another device, an invalid number, cancellation, and release.

The [private bus tests](../tests/bluez/pairing.rs) inspect the exported agent, send requests with valid and invalid argument types, and check cleanup.
The [window tests](../tests/bluez/window.rs) exercise pairing, reconnection, and service replacement without a physical radio.
