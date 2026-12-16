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
