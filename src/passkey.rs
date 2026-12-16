pub struct Passkey {
    digits: String,
    entered: Option<u16>,
}

impl Passkey {
    pub fn pin(text: &str) -> Option<Self> {
        (text.len() == 6 && text.bytes().all(|digit| digit.is_ascii_digit())).then(|| Self {
            digits: text.to_owned(),
            entered: None,
        })
    }

    pub fn number(number: u32, entered: u16) -> Option<Self> {
        (number < 1_000_000 && entered <= 6).then(|| Self {
            digits: format!("{number:06}"),
            entered: Some(entered),
        })
    }

    pub fn digits(&self) -> &str {
        &self.digits
    }

    pub fn entered(&self) -> Option<u16> {
        self.entered
    }
}

#[cfg(test)]
mod tests {
    use super::Passkey;

    #[test]
    fn every_numeric_code_round_trips_with_six_decimal_digits() {
        for number in 0..=999_999 {
            let entered = (number % 7) as u16;
            let code = Passkey::number(number, entered).unwrap();
            let digits = code.digits();
            assert_eq!(digits.len(), 6);
            assert!(digits.bytes().all(|byte| byte.is_ascii_digit()));
            assert_eq!(digits.parse::<u32>().unwrap(), number);
            assert_eq!(code.entered(), Some(entered));
            let pin = Passkey::pin(digits).unwrap();
            assert_eq!(pin.digits(), digits);
            assert_eq!(pin.entered(), None);
        }
    }

    #[test]
    fn legacy_pin_must_be_six_ascii_digits() {
        let code = Passkey::pin("012340").unwrap();
        assert_eq!(code.digits(), "012340");
        assert_eq!(code.entered(), None);
        for input in [
            "",
            "12345",
            "1234567",
            "1a2345",
            "12345\n",
            "+12345",
            "１２３４５６",
        ] {
            assert!(Passkey::pin(input).is_none());
        }
    }

    #[test]
    fn rejects_out_of_range_reports() {
        assert!(Passkey::number(1_000_000, 0).is_none());
        assert!(Passkey::number(0, 7).is_none());
        assert!(Passkey::number(u32::MAX, u16::MAX).is_none());
    }

    #[test]
    fn keeps_leading_zeros_while_the_user_types() {
        for (number, expected) in [(0, "000000"), (42, "000042"), (999_999, "999999")] {
            for entered in 0..=6 {
                let code = Passkey::number(number, entered).unwrap();
                assert_eq!(code.digits(), expected);
                assert_eq!(code.entered(), Some(entered));
            }
        }
    }
}
