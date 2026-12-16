---
date: 2026-12-17
status: proposed
---

# Display passkeys in the pairing client

## Context

A desktop can suppress notifications while a keyboard waits for a passkey.
In a terminal, discovery messages can scroll the digits out of view.

## Decision

Use one Rust client for the GTK window and the terminal.
Register a [BlueZ agent](https://bluez.readthedocs.io/en/latest/agent-api/) with `DisplayOnly` on the connection that calls [Pair](https://bluez.readthedocs.io/en/latest/device-api/).
Accept a code only from BlueZ for the selected keyboard.
Keep the code on screen during entry and clear it when the request ends.

## Alternatives

Blueman can show a dialog, but changing its preferences affects other devices.
Filtering terminal output ties code entry to the formatting of another program.

## Consequences

The desktop keeps its notification settings and default agent.
The client must handle discovery, cancellation, and cleanup.
Revisit the agent if keyboards need users to enter a code on the computer.

## Confirmation

Exercise the client on a private bus with leading zeros, cancellation, and a second device.
Check an existing bond on Linux without pairing again.
