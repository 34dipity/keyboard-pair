#[cfg(test)]
mod tests {
    use super::Passkey;

    #[test]
    fn keeps_leading_zeros_while_the_user_types() {
        for (number, expected) in [(0, "000000"), (42, "000042"), (999_999, "999999")] {
            for entered in 0..=6 {
                let code = Passkey::number(number, entered).unwrap();
                assert_eq!(code.digits(), expected);
                assert_eq!(code.entered(), entered);
            }
        }
    }
}
