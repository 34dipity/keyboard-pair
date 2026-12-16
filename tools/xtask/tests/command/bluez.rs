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
</node>"#;

fn check(root: &str, manager: &str) -> Output {
    let project = Project::new();
    project.write("busctl",r#"#!/bin/sh
test "$#" = 7 || exit 41
test "$1 $2 $3 $4 $5 $6" = "--system --auto-start=no --no-pager --xml-interface introspect org.bluez" || exit 42
case "$7" in
  /) printf '%s' "$ROOT_XML" ;;
  /org/bluez) printf '%s' "$MANAGER_XML" ;;
  *) exit 43 ;;
esac
"#);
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
        .output()
        .unwrap()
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
