use super::Project;
use std::os::unix::fs::PermissionsExt;
use std::process::{Command, Output};

const ROOT: &str = r#"<!DOCTYPE node PUBLIC "-//freedesktop//DTD D-BUS Object Introspection 1.0//EN"
"http://www.freedesktop.org/standards/dbus/1.0/introspect.dtd">
<node><interface name="org.freedesktop.DBus.ObjectManager">
  <method name="GetManagedObjects">
    <arg type="a{oa{sa{sv}}}" direction="out"/>
  </method>
</interface></node>"#;

const MANAGER: &str = r#"<node>
<interface name="org.bluez.AgentManager1">
  <method name="RegisterAgent"><arg type="o" direction="in"/><arg type="s"/></method>
  <method name="UnregisterAgent"><arg type="o"/></method>
</interface>
<node name="profiles"/><node name="hci3"/>
</node>"#;

const ADAPTER: &str = r#"<node>
<interface name="org.bluez.Adapter1">
  <method name="StartDiscovery"/><method name="StopDiscovery"/>
  <property name="Powered" type="b" access="readwrite"/>
</interface>
<node name="dev_00_11_22_33_44_55"/>
</node>"#;

const DEVICE: &str = r#"<node>
<interface name="org.bluez.Device1">
  <method name="Pair"/><method name="CancelPairing"/><method name="Connect"/>
  <property name="Paired" type="b" access="read"/>
  <property name="Bonded" type="b" access="read"/>
  <property name="Connected" type="b" access="read"/>
  <property name="Blocked" type="b" access="readwrite"/>
  <property name="Alias" type="s" access="readwrite"/>
  <property name="Adapter" type="o" access="read"/>
</interface>
</node>"#;

fn check(root: &str, manager: &str) -> Output {
    radio(root, manager, ADAPTER)
}

fn radio(root: &str, manager: &str, adapter: &str) -> Output {
    inspect(root, manager, adapter, DEVICE)
}

fn inspect(root: &str, manager: &str, adapter: &str, device: &str) -> Output {
    let project = Project::new();
    project.write(
        "busctl",
        r#"#!/bin/sh
test "$#" = 7 || exit 41
test "$1 $2 $3 $4 $5 $6" = "--system --auto-start=no --no-pager --xml-interface introspect org.bluez" || exit 42
case "$7" in
  /) printf '%s' "$ROOT_XML" ;;
  /org/bluez) printf '%s' "$MANAGER_XML" ;;
  /org/bluez/hci3) printf '%s' "$ADAPTER_XML" ;;
  /org/bluez/hci3/dev_00_11_22_33_44_55) printf '%s' "$DEVICE_XML" ;;
  *) printf '%s' "$DEVICE_XML"
     printf '%s' "$7" >&2
     exit 43 ;;
esac
"#,
    );
    std::fs::set_permissions(
        project.0.join("busctl"),
        std::fs::Permissions::from_mode(0o700),
    )
    .unwrap();
    Command::new(env!("CARGO_BIN_EXE_xtask"))
        .arg("check-bluez")
        .env("PATH", &project.0)
        .env("ROOT_XML", root)
        .env("MANAGER_XML", manager)
        .env("ADAPTER_XML", adapter)
        .env("DEVICE_XML", device)
        .output()
        .unwrap()
}

#[test]
fn check_bluez_rejects_ambiguous_or_incomplete_introspection() {
    let wrong_root = MANAGER
        .replacen("<node>", "<data>", 1)
        .replace("</node>", "</data>");
    let duplicate = MANAGER.replace(
        "</interface>",
        r#"<method name="UnregisterAgent"><arg type="o"/></method></interface>"#,
    );
    let nested = MANAGER
        .replace("<interface ", r#"<node name="child"><interface "#)
        .replace("</interface>", "</interface></node>");
    for (input, reason) in [
        (wrong_root, "Missing D-Bus node"),
        (duplicate, "Duplicate method"),
        (nested, "Missing interface"),
    ] {
        let output = check(ROOT, &input);
        assert!(!output.status.success());
        assert!(
            String::from_utf8(output.stderr).unwrap().contains(reason),
            "{reason}"
        );
    }
    let second = ADAPTER.replace("</node>", r#"<node name="dev_11_22_33_44_55_66"/></node>"#);
    let failure = radio(ROOT, MANAGER, &second);
    assert!(!failure.status.success());
    let message = String::from_utf8(failure.stderr).unwrap();
    assert!(message.contains("Cannot inspect BlueZ") && message.contains("43"));
    assert!(!message.contains("dev_"));
    assert!(failure.stdout.is_empty());
}

#[test]
fn check_bluez_reads_only_direct_child_objects() {
    let extra = r#"<annotation name="hci7" value="yes"/><node name="hci3/dev_other"/>"#;
    let nested = MANAGER.replace("</node>", &format!("{extra}</node>"));
    assert!(check(ROOT, &nested).status.success());
    let misplaced = MANAGER.replace(
        "<node name=\"hci3\"/>",
        r#"<node name="profiles"><node name="hci3"/></node>"#,
    );
    assert!(!check(ROOT, &misplaced).status.success());
}

#[test]
fn check_bluez_verifies_optional_hints_and_battery_if_present() {
    let device = |xml: &str| inspect(ROOT, MANAGER, ADAPTER, xml);
    let partial = device(DEVICE);
    assert!(partial.status.success());
    assert!(
        !String::from_utf8(partial.stdout)
            .unwrap()
            .contains("Battery1")
    );
    for (hint, ty) in [
        ("Name", "s"),
        ("Icon", "s"),
        ("Class", "u"),
        ("Appearance", "q"),
    ] {
        let with = |ty: &str| {
            DEVICE.replace(
                "</interface>",
                &format!(r#"<property name="{hint}" type="{ty}" access="read"/></interface>"#),
            )
        };
        assert!(device(&with(ty)).status.success(), "{hint}");
        assert!(
            !device(&with("y")).status.success(),
            "accepted incorrect {hint} type"
        );
    }
    let battery = DEVICE.replace(
        "</node>",
        r#"<interface name="org.bluez.Battery1">
        <property name="Percentage" type="y" access="read"/></interface></node>"#,
    );
    let out = device(&battery);
    assert!(out.status.success(), "{out:?}");
    assert!(String::from_utf8(out.stdout).unwrap().contains("Battery1"));
    for invalid in [
        battery.replace("Percentage", "Charge"),
        battery.replace("type=\"y\"", "type=\"q\""),
    ] {
        let result = device(&invalid);
        assert!(!result.status.success());
        assert!(
            String::from_utf8(result.stderr)
                .unwrap()
                .contains("Percentage")
        );
    }
}

#[test]
fn check_bluez_requires_the_device_methods_and_link_properties() {
    let device = |xml: &str| inspect(ROOT, MANAGER, ADAPTER, xml);
    let out = device(DEVICE);
    assert!(out.status.success(), "{out:?}");
    let result = String::from_utf8(out.stdout).unwrap();
    assert!(result.contains("Device1"), "no device check");
    assert!(!result.contains("dev_"));
    for name in [
        "Pair",
        "Connect",
        "CancelPairing",
        "Paired",
        "Bonded",
        "Blocked",
        "Connected",
        "Alias",
        "Adapter",
    ] {
        let broken = DEVICE.replace(&format!("name=\"{name}\""), "name=\"Missing\"");
        let out = device(&broken);
        assert!(!out.status.success(), "{name}");
        let reason = String::from_utf8(out.stderr).unwrap();
        assert!(reason.contains(name), "{reason}");
        assert!(!reason.contains("dev_"));
    }
    for ty in ["b", "s", "o"] {
        let broken = DEVICE.replace(&format!("type=\"{ty}\""), "type=\"u\"");
        assert!(!device(&broken).status.success(), "{ty}");
    }
    let no_device = radio(ROOT, MANAGER, &ADAPTER.replace("dev_", "other_"));
    assert!(!no_device.status.success());
    assert!(
        String::from_utf8(no_device.stderr)
            .unwrap()
            .contains("No Bluetooth device")
    );
}

#[test]
fn check_bluez_needs_a_readable_radio_and_discovery_methods() {
    let out = check(ROOT, MANAGER);
    assert!(out.status.success(), "{out:?}");
    assert!(
        String::from_utf8(out.stdout).unwrap().contains("Adapter1"),
        "no adapter check"
    );
    for adapter in [
        ADAPTER.replace("StartDiscovery", "Start"),
        ADAPTER.replace("StopDiscovery", "Stop"),
        ADAPTER.replace("Powered", "Power"),
        ADAPTER.replace("type=\"b\"", "type=\"y\""),
        ADAPTER.replace("readwrite", "write"),
        ADAPTER.replace(
            "name=\"StartDiscovery\"/>",
            "name=\"StartDiscovery\"><arg type=\"s\"/></method>",
        ),
    ] {
        assert!(
            !radio(ROOT, MANAGER, &adapter).status.success(),
            "{adapter}"
        );
    }
    let missing = check(ROOT, &MANAGER.replace("hci3", "profiles"));
    assert!(!missing.status.success());
    assert!(
        String::from_utf8(missing.stderr)
            .unwrap()
            .contains("No Bluetooth adapter")
    );
}

#[test]
fn check_bluez_validates_manager_signatures_without_starting_a_service() {
    let result = check(ROOT, MANAGER);
    assert!(
        result.status.success(),
        "valid BlueZ contract rejected: {result:?}"
    );
    assert!(
        String::from_utf8(result.stdout)
            .unwrap()
            .contains("AgentManager1")
    );
    for root in [
        ROOT.replace("out", "in"),
        ROOT.replace("a{oa{sa{sv}}}", "a{sa{sa{sv}}}"),
        ROOT.replace("GetManagedObjects", "GetObjects"),
    ] {
        let output = check(&root, MANAGER);
        assert!(!output.status.success(), "invalid object manager accepted");
        assert!(
            String::from_utf8(output.stderr)
                .unwrap()
                .contains("GetManagedObjects")
        );
    }
    for manager in [
        MANAGER.replace("direction=\"in\"", "direction=\"out\""),
        MANAGER.replace("type=\"o\"", "type=\"s\""),
        MANAGER.replace("type=\"s\"", "type=\"o\""),
        MANAGER.replace("UnregisterAgent", "RequestDefaultAgent"),
        MANAGER.replace("AgentManager1", "Agent1"),
        MANAGER.replace("</node>", "<node/>"),
        MANAGER.replace("<arg type=\"s\"/>", "<arg type=\"s\"/><arg type=\"b\"/>"),
    ] {
        let output = check(ROOT, &manager);
        assert!(
            !output.status.success(),
            "invalid manager accepted: {manager}"
        );
    }
}
