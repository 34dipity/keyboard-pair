use std::process::{Command, Output};

#[test]
fn desktop_entry_and_default_mode_explain_headless_options() {
    for args in [&[][..], &["gui"]] {
        let result = run(args);
        assert_eq!(result.status.code(), Some(1));
        assert!(result.stdout.is_empty());
        let error = String::from_utf8(result.stderr).unwrap();
        assert!(
            error.contains("display") && error.contains("keyboard-pair scan"),
            "{error}"
        );
        assert!(!error.contains("panicked"));
    }
}

fn run(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_keyboard-pair"))
        .args(args)
        .env_remove("DISPLAY")
        .env_remove("WAYLAND_DISPLAY")
        .env("DBUS_SYSTEM_BUS_ADDRESS", "invalid:")
        .output()
        .unwrap()
}

#[test]
fn shows_help_without_a_screen_or_bluetooth_service() {
    for args in [
        &["-h"][..],
        &["--help"],
        &["pair", "--help"],
        &["scan", "-h"],
    ] {
        let result = run(args);
        assert!(result.status.success());
        assert!(result.stderr.is_empty());
        let help = String::from_utf8(result.stdout).unwrap();
        for command in ["gui", "scan", "pair REALFORCE_1", "status"] {
            assert!(help.contains(command));
        }
    }
}

#[test]
fn rejects_bad_arguments_before_opening_a_connection() {
    for args in [
        &["status", "extra"][..],
        &["gui", "now"],
        &["scan", "0"],
        &["scan", "121"],
        &["scan", "abc"],
        &["scan", "1", "2"],
        &["pair"],
        &["pair", "  "],
        &["pair", "--unknown"],
        &["pair", "a", "b"],
        &["trust"],
    ] {
        let output = run(args);
        assert_eq!(output.status.code(), Some(2), "{args:?}");
        assert!(output.stdout.is_empty());
        assert!(String::from_utf8(output.stderr).unwrap().contains("--help"));
    }
}
