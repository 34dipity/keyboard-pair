use gio::glib::{Variant, variant::ObjectPath};
use std::collections::BTreeMap;

type Properties = BTreeMap<String, Variant>;
type Objects = BTreeMap<ObjectPath, BTreeMap<String, Properties>>;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Link {
    Blocked,
    Disabled,
    Available,
    Saved,
    Connected,
}

impl Link {
    pub fn label(self) -> &'static str {
        match self {
            Self::Blocked => "Blocked",
            Self::Disabled => "Bluetooth off",
            Self::Available => "Available",
            Self::Saved => "Paired",
            Self::Connected => "Connected",
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Keyboard {
    pub(crate) path: ObjectPath,
    pub(crate) advertised: Option<String>,
    pub id: String,
    pub name: String,
    pub link: Link,
    pub battery: Option<u8>,
}

impl Keyboard {
    pub fn summary(&self) -> String {
        let status = self.link.label();
        match self.battery {
            Some(value) => format!("{status}    {value}% battery"),
            None => status.into(),
        }
    }
}

pub fn realforce_slot(name: &str) -> Option<u8> {
    match name.to_ascii_uppercase().strip_prefix("REALFORCE_")? {
        "1" => Some(1),
        "2" => Some(2),
        "3" => Some(3),
        "4" => Some(4),
        _ => None,
    }
}

#[derive(Debug, thiserror::Error)]
#[error("Bluetooth returned incomplete device information.")]
pub struct InvalidSnapshot;

#[derive(Debug, thiserror::Error)]
#[error("Several keyboards match. Select a device in the app or use its unique ID.")]
pub struct Ambiguous;

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Inventory {
    pub keyboards: Vec<Keyboard>,
    pub has_adapter: bool,
    pub(crate) powered: Vec<ObjectPath>,
}

impl Inventory {
    pub fn find(&self, query: &str) -> Result<Option<&Keyboard>, Ambiguous> {
        let mut matches = self.keyboards.iter().filter(|k| {
            k.id.eq_ignore_ascii_case(query)
                || k.name.eq_ignore_ascii_case(query)
                || k.advertised
                    .as_deref()
                    .is_some_and(|n| n.eq_ignore_ascii_case(query))
        });
        let first = matches.next();
        if matches.next().is_some() {
            return Err(Ambiguous);
        }
        Ok(first)
    }

    pub fn decode(reply: &Variant) -> Result<Self, InvalidSnapshot> {
        let (objects,) = reply.get::<(Objects,)>().ok_or(InvalidSnapshot)?;
        let mut keyboards = Vec::new();
        let mut powered = Vec::new();
        let mut has_adapter = false;
        for (path, interfaces) in objects {
            if let Some(adapter) = interfaces.get("org.bluez.Adapter1") {
                has_adapter = true;
                if adapter
                    .get("Powered")
                    .and_then(Variant::get::<bool>)
                    .ok_or(InvalidSnapshot)?
                {
                    powered.push(path);
                }
                continue;
            }
            let Some(props) = interfaces
                .get("org.bluez.Device1")
                .filter(|p| is_keyboard(p))
            else {
                continue;
            };
            let id = device_id(&path, props).ok_or(InvalidSnapshot)?;
            let advertised = string(props, "Name").map(label);
            let name = string(props, "Alias")
                .filter(|name| !name.trim().is_empty())
                .map(label)
                .or_else(|| advertised.clone())
                .unwrap_or_else(|| "Keyboard".to_owned());
            let flag = |key: &str| {
                props
                    .get(key)
                    .and_then(Variant::get::<bool>)
                    .ok_or(InvalidSnapshot)
            };
            let optional = |key| {
                if props.contains_key(key) {
                    flag(key)
                } else {
                    Ok(false)
                }
            };
            let paired = flag("Paired")?;
            let bonded = optional("Bonded")?;
            let saved = paired || bonded;
            let link = match (optional("Blocked")?, saved, flag("Connected")?) {
                (true, _, _) => Link::Blocked,
                (false, false, _) => Link::Available,
                (false, true, false) => Link::Saved,
                (false, true, true) => Link::Connected,
            };
            let battery = interfaces
                .get("org.bluez.Battery1")
                .and_then(|values| values.get("Percentage"))
                .and_then(Variant::get::<u8>)
                .filter(|value| *value <= 100);
            keyboards.push(Keyboard {
                advertised: advertised.filter(|value| value != &name),
                battery,
                path,
                id,
                name,
                link,
            });
        }
        if has_adapter {
            for keyboard in &mut keyboards {
                let (parent, _) = keyboard.path.rsplit_once('/').ok_or(InvalidSnapshot)?;
                if !powered.iter().any(|path| path.as_str() == parent) {
                    keyboard.link = Link::Disabled;
                }
            }
        }
        keyboards.sort_by_cached_key(|k| {
            (
                realforce_slot(k.advertised.as_deref().unwrap_or(&k.name)).is_none(),
                k.name.to_lowercase(),
            )
        });
        Ok(Self {
            keyboards,
            has_adapter,
            powered,
        })
    }
}

fn device_id(path: &ObjectPath, properties: &Properties) -> Option<String> {
    let (parent, device) = path.rsplit_once('/')?;
    if let Some(value) = properties.get("Adapter")
        && value.get::<ObjectPath>()?.as_str() != parent
    {
        return None;
    }
    let adapter = parent.rsplit('/').next()?;
    let index = adapter.strip_prefix("hci")?;
    if index.is_empty() || !index.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let parts: Vec<_> = device.strip_prefix("dev_")?.split('_').collect();
    let [_, _, _, _, high, low] = parts.as_slice() else {
        return None;
    };
    parts
        .iter()
        .all(|part| part.len() == 2 && part.bytes().all(|b| b.is_ascii_hexdigit()))
        .then(|| {
            format!(
                "{adapter}/{}{}",
                high.to_ascii_uppercase(),
                low.to_ascii_uppercase()
            )
        })
}

fn string<'a>(properties: &'a Properties, key: &str) -> Option<&'a str> {
    properties
        .get(key)
        .filter(|value| value.is::<String>())
        .and_then(Variant::str)
}

fn label(name: &str) -> String {
    let parts: Vec<_> = name
        .split(|c: char| c.is_whitespace() || c.is_control() || matches!(c,
            '\u{061c}' | '\u{200e}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}'))
        .filter(|part| !part.is_empty())
        .collect();
    if parts.is_empty() {
        "Keyboard".into()
    } else {
        parts.join(" ")
    }
}

fn keyboard_class(class: u32) -> bool {
    const OUTSIDE_FORMAT: u32 = 0xff00_0003;
    const MAJOR_AND_KEYBOARD: u32 = 0x1f40;
    const PERIPHERAL_KEYBOARD: u32 = 0x0540;
    class & OUTSIDE_FORMAT == 0 && class & MAJOR_AND_KEYBOARD == PERIPHERAL_KEYBOARD
}

fn is_keyboard(properties: &Properties) -> bool {
    string(properties, "Icon") == Some("input-keyboard")
        || properties.get("Appearance").and_then(Variant::get::<u16>) == Some(0x03c1)
        || properties
            .get("Class")
            .and_then(Variant::get::<u32>)
            .is_some_and(keyboard_class)
        || (["Class", "Appearance", "Icon"]
            .iter()
            .all(|key| !properties.contains_key(*key))
            && string(properties, "Name")
                .and_then(realforce_slot)
                .is_some())
}

#[cfg(test)]
mod tests {
    use super::{Inventory, Link, is_keyboard};
    use gio::glib::prelude::*;
    use gio::glib::{Variant, variant::ObjectPath};
    use std::collections::BTreeMap;

    #[test]
    fn a_disabled_adapter_cannot_offer_pairing_through_another_radio() {
        let (mut objects,) = snapshot(&[("00_01", "Desk", true, false)])
            .get::<(super::Objects,)>()
            .unwrap();
        let active = ObjectPath::try_from("/org/bluez/hci1/dev_00_11_22_33_00_01").unwrap();
        objects.insert(active, objects.values().next().unwrap().clone());
        for (controller, powered) in [("hci0", false), ("hci1", true)] {
            let path = ObjectPath::try_from(format!("/org/bluez/{controller}")).unwrap();
            let properties = BTreeMap::from([("Powered".into(), powered.to_variant())]);
            objects.insert(
                path,
                BTreeMap::from([("org.bluez.Adapter1".into(), properties)]),
            );
        }
        let state = Inventory::decode(&(objects,).to_variant()).unwrap();
        assert_eq!(
            state.find("hci0/0001").unwrap().unwrap().link.label(),
            "Bluetooth off"
        );
        assert_eq!(state.find("hci1/0001").unwrap().unwrap().link, Link::Saved);
    }

    #[test]
    fn checks_the_device_identity_before_displaying_a_short_identifier() {
        let (objects,) = snapshot(&[("00_01", "Desk", true, true)])
            .get::<(super::Objects,)>()
            .unwrap();
        let (_, interfaces) = objects.into_iter().next().unwrap();
        for path in [
            "/org/bluez/hci0/dev_00_01",
            "/org/bluez/hci0/dev_00_11_22_33_44_ZZ",
            "/org/bluez/hci0/dev_00_11_22_33_44_555",
            "/org/bluez/hci0/input_00_11_22_33_44_55",
            "/org/bluez/hci/dev_00_11_22_33_44_55",
            "/org/bluez/hci0x/dev_00_11_22_33_44_55",
            "/org/bluez/audio/dev_00_11_22_33_44_55",
        ] {
            let map = BTreeMap::from([(ObjectPath::try_from(path).unwrap(), interfaces.clone())]);
            assert!(
                Inventory::decode(&(map,).to_variant()).is_err(),
                "invalid device {path}"
            );
        }
        let mut interfaces = interfaces;
        let path = ObjectPath::try_from("/service/hci12/dev_aa_bb_cc_dd_ee_ff").unwrap();
        for (adapter, valid) in [("/service/hci12", true), ("/service/hci1", false)] {
            interfaces.get_mut("org.bluez.Device1").unwrap().insert(
                "Adapter".into(),
                ObjectPath::try_from(adapter).unwrap().to_variant(),
            );
            let map = BTreeMap::from([(path.clone(), interfaces.clone())]);
            let result = Inventory::decode(&(map,).to_variant());
            if valid {
                assert_eq!(result.unwrap().keyboards[0].id, "hci12/EEFF");
            } else {
                assert!(result.is_err());
            }
        }
        interfaces
            .get_mut("org.bluez.Device1")
            .unwrap()
            .insert("Adapter".into(), "/service/hci12".to_variant());
        let wrong_type = BTreeMap::from([(path, interfaces)]);
        assert!(Inventory::decode(&(wrong_type,).to_variant()).is_err());
    }

    #[test]
    fn identifies_all_four_slots_without_guessing_from_a_prefix() {
        for value in 0..=u8::MAX {
            let expected = (1..=4).contains(&value).then_some(value);
            for name in [format!("REALFORCE_{value}"), format!("realforce_{value}")] {
                assert_eq!(super::realforce_slot(&name), expected);
            }
        }
        for name in [
            "REALFORCE_",
            "REALFORCE_03",
            "REALFORCE_1A",
            "My REALFORCE_3",
        ] {
            assert_eq!(super::realforce_slot(name), None);
        }
    }

    #[test]
    fn keyboard_appearance_is_distinct_from_every_other_gap_value() {
        for value in 0..=u16::MAX {
            let appearance = BTreeMap::from([("Appearance".to_owned(), value.to_variant())]);
            assert_eq!(
                is_keyboard(&appearance),
                value == 961,
                "appearance {value:#06x}"
            );
        }
    }

    #[test]
    fn class_of_device_requires_a_peripheral_keyboard_in_the_assigned_format() {
        for service in [0, 0x0020_0000, 0x00ff_e000, 0x0100_0000] {
            for device in 0..8192_u32 {
                let value = service + device;
                let peripheral = device / 256 == 5;
                let kind = (device / 64) % 4;
                let keyboard = matches!(kind, 1 | 3);
                let valid = value < 1 << 24 && device.is_multiple_of(4);
                let properties = BTreeMap::from([("Class".to_owned(), value.to_variant())]);
                assert_eq!(
                    is_keyboard(&properties),
                    valid && peripheral && keyboard,
                    "class {value:#010x}"
                );
            }
        }
    }

    #[test]
    fn slot_without_a_class_is_visible_unless_another_device_type_is_known() {
        let mut props = BTreeMap::from([("Name".to_owned(), "REALFORCE_2".to_variant())]);
        assert!(is_keyboard(&props));
        for (kind, value) in [
            ("Class", 0x0580_u32.to_variant()),
            ("Appearance", 0x03c2_u16.to_variant()),
            ("Icon", "input-mouse".to_variant()),
        ] {
            props.insert(kind.into(), value);
            assert!(!is_keyboard(&props));
            props.remove(kind);
        }
        for name in [
            "REALFORCE_0",
            "REALFORCE_5",
            "REALFORCE_Mouse",
            "Bluetooth Keyboard",
        ] {
            props.insert("Name".into(), name.to_variant());
            assert!(!is_keyboard(&props));
        }
    }

    #[test]
    fn object_paths_are_not_string_properties() {
        let (mut objects,) = snapshot(&[("00_01", "Desk", true, false)])
            .get::<(super::Objects,)>()
            .unwrap();
        for (key, expected) in [("Alias", "Desk"), ("Name", "Keyboard")] {
            objects
                .values_mut()
                .next()
                .unwrap()
                .get_mut("org.bluez.Device1")
                .unwrap()
                .insert(
                    key.into(),
                    ObjectPath::try_from("/not_a_name").unwrap().to_variant(),
                );
            let state = Inventory::decode(&(objects.clone(),).to_variant()).unwrap();
            assert_eq!(state.keyboards[0].name, expected);
            assert!(state.find("/not_a_name").unwrap().is_none());
        }
    }

    #[test]
    fn renamed_slot_keeps_its_priority_and_both_search_terms() {
        let reply = snapshot(&[
            ("00_01", "REALFORCE_1", true, true),
            ("00_02", "Aria", false, false),
        ]);
        let (mut objects,) = reply.get::<(super::Objects,)>().unwrap();
        let properties = objects
            .values_mut()
            .next()
            .unwrap()
            .get_mut("org.bluez.Device1")
            .unwrap();
        properties.insert("Alias".into(), "  Work\nDesk  ".to_variant());
        let list = Inventory::decode(&(objects,).to_variant()).unwrap();
        assert_eq!(list.keyboards[0].name, "Work Desk");
        assert_eq!(list.find("work desk").unwrap(), Some(&list.keyboards[0]));
        assert_eq!(list.find("REALFORCE_1").unwrap(), Some(&list.keyboards[0]));
    }

    #[test]
    fn shows_charge_without_inventing_an_unknown_level() {
        let mut list = Inventory::decode(&snapshot(&[("00_01", "Desk", true, true)])).unwrap();
        let keyboard = &mut list.keyboards[0];
        assert_eq!(keyboard.summary(), "Connected");
        keyboard.battery = Some(0);
        assert_eq!(keyboard.summary(), "Connected    0% battery");
        keyboard.battery = Some(58);
        assert_eq!(keyboard.summary(), "Connected    58% battery");
    }

    #[test]
    fn disambiguates_by_id_and_never_picks_the_first_duplicate() {
        let reply = snapshot(&[
            ("00_01", "Desk", true, true),
            ("00_02", "Desk", false, false),
        ]);
        let list = Inventory::decode(&reply).unwrap();
        assert!(list.find("desk").is_err());
        assert!(list.find("Des").unwrap().is_none());
        assert_eq!(
            list.find("hci0/0002").unwrap().unwrap().link,
            Link::Available
        );
        let collision = snapshot(&[
            ("00_01", "hci0/0002", false, false),
            ("00_02", "Travel", false, false),
        ]);
        let list = Inventory::decode(&collision).unwrap();
        assert!(list.find("hci0/0002").is_err());
        assert_eq!(list.find("TRAVEL").unwrap().unwrap().id, "hci0/0002");
    }

    #[test]
    fn selects_powered_adapters_and_distinguishes_absent_radios() {
        let mut objects = super::Objects::new();
        let empty = Inventory::decode(&(objects.clone(),).to_variant()).unwrap();
        assert!(!empty.has_adapter);
        for (index, powered) in [(0, false), (1, true), (2, true)] {
            let path = ObjectPath::try_from(format!("/org/bluez/hci{index}")).unwrap();
            objects.insert(
                path,
                BTreeMap::from([(
                    "org.bluez.Adapter1".into(),
                    BTreeMap::from([("Powered".into(), powered.to_variant())]),
                )]),
            );
            let state = Inventory::decode(&(objects.clone(),).to_variant()).unwrap();
            assert!(state.has_adapter);
            assert_eq!(state.powered.len(), index);
            assert!(state.powered.iter().all(|p| !p.ends_with("hci0")));
        }
    }

    #[test]
    fn battery_percentage_can_be_absent_or_out_of_range() {
        let reply = snapshot(&[
            ("00_01", "Desk", true, true),
            ("00_02", "Travel", true, false),
        ]);
        let (mut objects,) = reply.get::<(super::Objects,)>().unwrap();
        for (value, expected) in [
            (0u8, Some(0)),
            (58, Some(58)),
            (100, Some(100)),
            (101, None),
        ] {
            objects.values_mut().next().unwrap().insert(
                "org.bluez.Battery1".into(),
                BTreeMap::from([("Percentage".into(), value.to_variant())]),
            );
            let inventory = Inventory::decode(&(objects.clone(),).to_variant()).unwrap();
            assert_eq!(inventory.keyboards[0].battery, expected);
            assert_eq!(inventory.keyboards[1].battery, None);
        }
    }

    #[test]
    fn invalid_link_flags_never_authorize_an_action() {
        for paired in [true, false] {
            let (original,) = snapshot(&[("00_01", "Desk", paired, false)])
                .get::<(super::Objects,)>()
                .unwrap();
            for key in ["Paired", "Bonded", "Connected", "Blocked"] {
                let mut objects = original.clone();
                let properties = objects
                    .values_mut()
                    .next()
                    .unwrap()
                    .get_mut("org.bluez.Device1")
                    .unwrap();
                properties.insert(key.into(), "true".to_variant());
                assert!(
                    Inventory::decode(&(objects,).to_variant()).is_err(),
                    "invalid {key} with paired={paired}"
                );
            }
        }
    }

    #[test]
    fn preserves_bonds_and_respects_blocked_devices() {
        let reply = snapshot(&[("00_01", "Desk", false, false)]);
        let (mut objects,) = reply.get::<(super::Objects,)>().unwrap();
        let entry = objects
            .values_mut()
            .next()
            .unwrap()
            .get_mut("org.bluez.Device1")
            .unwrap();
        entry.insert("Bonded".into(), true.to_variant());
        let bonded = Inventory::decode(&(objects.clone(),).to_variant()).unwrap();
        assert_eq!(bonded.keyboards[0].link, Link::Saved);
        let entry = objects
            .values_mut()
            .next()
            .unwrap()
            .get_mut("org.bluez.Device1")
            .unwrap();
        entry.insert("Blocked".into(), true.to_variant());
        let blocked = Inventory::decode(&(objects,).to_variant()).unwrap();
        assert_eq!(blocked.keyboards[0].link, Link::Blocked);
    }

    #[test]
    fn neutralizes_control_sequences_and_preserves_readable_names() {
        let input = snapshot(&[
            (
                "00_01",
                "  Type\nBoard\u{1b}[2J\u{202e}\u{0085}",
                false,
                false,
            ),
            ("00_02", " \t  ", true, true),
        ]);
        let names = Inventory::decode(&input).unwrap().keyboards;
        assert_eq!(names[0].name, "Keyboard");
        assert_eq!(names[1].name, "Type Board [2J");
    }

    #[test]
    fn orders_slots_before_other_names_with_stable_ties() {
        let reply = snapshot(&[
            ("00_01", "Zeta", false, false),
            ("00_02", "aria", true, true),
            ("00_03", "REALFORCE_4", false, false),
            ("00_04", "REALFORCE_1", true, true),
            ("00_05", "aria", false, false),
            ("00_06", "REALFORCE_5", false, false),
        ]);
        let inventory = Inventory::decode(&reply).unwrap();
        let order: Vec<_> = inventory.keyboards.iter().map(|k| k.id.as_str()).collect();
        assert_eq!(
            order,
            [
                "hci0/0004",
                "hci0/0003",
                "hci0/0002",
                "hci0/0005",
                "hci0/0006",
                "hci0/0001"
            ]
        );
    }

    fn snapshot(devices: &[(&str, &str, bool, bool)]) -> Variant {
        let mut objects = BTreeMap::new();
        for (id, name, paired, connected) in devices {
            let path =
                ObjectPath::try_from(format!("/org/bluez/hci0/dev_00_11_22_33_{id}")).unwrap();
            let properties = BTreeMap::from([
                ("Icon", "input-keyboard".to_variant()),
                ("Name", name.to_variant()),
                ("Paired", paired.to_variant()),
                ("Connected", connected.to_variant()),
            ]);
            objects.insert(path, BTreeMap::from([("org.bluez.Device1", properties)]));
        }
        (objects,).to_variant()
    }

    #[test]
    fn reads_saved_and_connected_as_distinct_states() {
        let reply = snapshot(&[
            ("AB_CD", "Aria", false, false),
            ("AB_CE", "Birch", true, false),
            ("AB_CF", "Cedar", true, true),
            ("AB_D0", "Dune", false, true),
        ]);
        let inventory = Inventory::decode(&reply).unwrap();
        let rows: Vec<_> = inventory
            .keyboards
            .iter()
            .map(|k| (k.name.as_str(), k.id.as_str(), k.link))
            .collect();
        assert_eq!(
            rows,
            [
                ("Aria", "hci0/ABCD", Link::Available),
                ("Birch", "hci0/ABCE", Link::Saved),
                ("Cedar", "hci0/ABCF", Link::Connected),
                ("Dune", "hci0/ABD0", Link::Available),
            ]
        );
        assert!(Inventory::decode(&"incomplete".to_variant()).is_err());
    }

    #[test]
    fn detects_keyboards_without_treating_all_input_devices_as_keyboards() {
        for (key, value) in [
            ("Appearance", 0x03c1_u16.to_variant()),
            ("Class", 0x2540_u32.to_variant()),
            ("Class", 0x05c0_u32.to_variant()),
            ("Icon", "input-keyboard".to_variant()),
        ] {
            assert!(is_keyboard(&BTreeMap::from([(key.to_owned(), value)])));
        }
        for (key, value) in [
            ("Name", "REALFORCE_MOUSE".to_variant()),
            ("Icon", "input-mouse".to_variant()),
            ("Class", 0x0580_u32.to_variant()),
            ("Class", 0x0140_u32.to_variant()),
            ("Appearance", 0x03c2_u16.to_variant()),
            ("Appearance", "961".to_variant()),
        ] {
            assert!(!is_keyboard(&BTreeMap::from([(key.to_owned(), value)])));
        }
    }
}
