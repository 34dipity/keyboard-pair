use gio::glib::Variant;
use std::collections::BTreeMap;

type Properties = BTreeMap<String, Variant>;

pub fn is_keyboard(properties: &Properties) -> bool {
    properties.get("Icon").and_then(Variant::str) == Some("input-keyboard")
        || properties.get("Appearance").and_then(Variant::get::<u16>) == Some(0x03c1)
        || properties
            .get("Class")
            .and_then(Variant::get::<u32>)
            .is_some_and(|class| class & 0x1f40 == 0x0540)
}

#[cfg(test)]
mod tests {
    use super::is_keyboard;
    use gio::glib::prelude::*;
    use std::collections::BTreeMap;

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
