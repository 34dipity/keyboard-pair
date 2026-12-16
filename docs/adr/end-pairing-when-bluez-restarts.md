---
date: 2026-12-17
status: proposed
---

# End pairing when BlueZ restarts

## Context

A [pairing request](display-passkeys-in-the-pairing-client.md) and its agent share a connection to one instance of BlueZ.
A service name can move to another connection, as described in the [D-Bus specification](https://dbus.freedesktop.org/doc/dbus-specification.html#bus-messages-name-owner-changed).
The replacement service has no record of the pending request.

## Decision

Watch for a change to `org.bluez` and for [connection closure](https://docs.gtk.org/gio/signal.DBusConnection.closed.html).
Keep calls and callbacks bound to the original unique name.
End the operation on either event, clear the code, and require a fresh selection.

## Alternatives

Waiting for a timeout keeps a stale code visible.
Retrying on the replacement service can start a second pairing request without user input.

## Consequences

A restart interrupts scans and pairing even when the service returns at once.
Revisit the choice if BlueZ adds a way to resume an existing request across restarts.

## Confirmation

Use a private bus to replace the service during discovery and code entry.
Check that the code disappears and neither service receives a second pairing request.
