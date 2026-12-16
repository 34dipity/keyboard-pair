use super::Result;
use roxmltree::{Document, Node, ParsingOptions};
use std::process::Command;

fn inspect(path: &str) -> Result<String> {
    let result = Command::new("busctl")
        .args([
            "--system",
            "--auto-start=no",
            "--no-pager",
            "--xml-interface",
            "introspect",
            "org.bluez",
            path,
        ])
        .output()
        .map_err(|e| format!("Cannot run busctl: {e}"))?;
    if !result.status.success() {
        return Err(format!(
            "Cannot inspect BlueZ ({}). Check the Bluetooth service.",
            result.status
        )
        .into());
    }
    Ok(String::from_utf8(result.stdout)?)
}

fn parse(xml: &str) -> Result<Document<'_>> {
    let doc = Document::parse_with_options(
        xml,
        ParsingOptions {
            allow_dtd: true,
            ..Default::default()
        },
    )
    .map_err(|_| "Invalid BlueZ introspection XML")?;
    if !doc.root_element().has_tag_name("node") {
        return Err("Missing D-Bus node".into());
    }
    Ok(doc)
}

fn member<'a, 'i>(parent: Node<'a, 'i>, kind: &str, name: &str) -> Result<Node<'a, 'i>> {
    optional(parent, kind, name)?.ok_or_else(|| format!("Missing {kind} {name}").into())
}

fn optional<'a, 'i>(parent: Node<'a, 'i>, kind: &str, name: &str) -> Result<Option<Node<'a, 'i>>> {
    let mut entries = parent
        .children()
        .filter(|n| n.has_tag_name(kind) && n.attribute("name") == Some(name));
    let first = entries.next();
    if entries.next().is_some() {
        return Err(format!("Duplicate {kind} {name}").into());
    }
    Ok(first)
}

fn method(interface: Node<'_, '_>, name: &str, expected: &[(&str, &str)]) -> Result<()> {
    let method = member(interface, "method", name)?;
    let actual = method
        .children()
        .filter(|n| n.has_tag_name("arg"))
        .map(|n| {
            (
                n.attribute("direction").unwrap_or("in"),
                n.attribute("type").unwrap_or(""),
            )
        });
    if !actual.eq(expected.iter().copied()) {
        return Err(format!("Unexpected arguments for {name}").into());
    }
    Ok(())
}

fn property(interface: Node<'_, '_>, name: &str, expected: &str) -> Result<()> {
    let property = member(interface, "property", name)?;
    readable(property, name, expected)
}

fn readable(property: Node<'_, '_>, name: &str, expected: &str) -> Result<()> {
    if property.attribute("type") != Some(expected)
        || !matches!(property.attribute("access"), Some("read" | "readwrite"))
    {
        return Err(format!("Expected readable {name} of type {expected}").into());
    }
    Ok(())
}

fn children<'a>(doc: &'a Document<'_>, prefix: &str) -> Vec<&'a str> {
    doc.root_element()
        .children()
        .filter(|n| n.has_tag_name("node"))
        .filter_map(|n| n.attribute("name"))
        .filter(|name| {
            name.starts_with(prefix) && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
        })
        .collect()
}

fn device(xml: &str) -> Result<bool> {
    let doc = parse(xml)?;
    let device = member(doc.root_element(), "interface", "org.bluez.Device1")?;
    for operation in ["Pair", "CancelPairing", "Connect"] {
        method(device, operation, &[])?;
    }
    for name in ["Paired", "Bonded", "Connected", "Blocked"] {
        property(device, name, "b")?;
    }
    property(device, "Adapter", "o")?;
    property(device, "Alias", "s")?;
    for (name, ty) in [
        ("Name", "s"),
        ("Icon", "s"),
        ("Class", "u"),
        ("Appearance", "q"),
    ] {
        if let Some(hint) = optional(device, "property", name)? {
            readable(hint, name, ty)?;
        }
    }
    let Some(battery) = optional(doc.root_element(), "interface", "org.bluez.Battery1")? else {
        return Ok(false);
    };
    property(battery, "Percentage", "y")?;
    Ok(true)
}

pub(super) fn check() -> Result<u8> {
    let root = inspect("/")?;
    let doc = parse(&root)?;
    let manager = member(
        doc.root_element(),
        "interface",
        "org.freedesktop.DBus.ObjectManager",
    )?;
    method(manager, "GetManagedObjects", &[("out", "a{oa{sa{sv}}}")])?;

    let bluez = inspect("/org/bluez")?;
    let doc = parse(&bluez)?;
    let agent = member(doc.root_element(), "interface", "org.bluez.AgentManager1")?;
    method(agent, "RegisterAgent", &[("in", "o"), ("in", "s")])?;
    method(agent, "UnregisterAgent", &[("in", "o")])?;
    let radios = children(&doc, "hci");
    if radios.is_empty() {
        return Err("No Bluetooth adapter available for inspection".into());
    }
    let mut checked = false;
    let mut battery = false;
    for radio in radios {
        let adapter = inspect(&format!("/org/bluez/{radio}"))?;
        let doc = parse(&adapter)?;
        let control = member(doc.root_element(), "interface", "org.bluez.Adapter1")?;
        method(control, "StartDiscovery", &[])?;
        method(control, "StopDiscovery", &[])?;
        property(control, "Powered", "b")?;
        for child in children(&doc, "dev_") {
            if device(&inspect(&format!("/org/bluez/{radio}/{child}"))?)? {
                battery = true;
            }
            checked = true;
        }
    }
    if !checked {
        return Err("No Bluetooth device available for inspection".into());
    }
    println!("Checked ObjectManager, AgentManager1, Adapter1, and Device1.");
    if battery {
        println!("Checked Battery1.");
    }
    Ok(0)
}
