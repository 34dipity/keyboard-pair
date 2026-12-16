use gio::glib;
use keyboard_pair::{bluez::Bluez, devices::Keyboard};
use std::io::{self, Write};
use std::process::ExitCode;

const HELP: &str = "\
Pair Bluetooth keyboards and display the six-digit code.

  keyboard-pair gui             Open Keyboard Pairing
  keyboard-pair status          List known keyboards
  keyboard-pair scan [SECONDS]  Scan for 15 seconds by default (1 to 120)
  keyboard-pair pair NAME       Pair or reconnect by exact name or ID

Example
  keyboard-pair pair REALFORCE_1

Enter the code on the selected keyboard and press Enter.
Press Ctrl+C to cancel.";

#[derive(Debug, thiserror::Error)]
enum Error {
    #[error("Invalid arguments. Run keyboard-pair --help for usage.")]
    Usage,
    #[error(transparent)]
    Bluetooth(#[from] keyboard_pair::bluez::Error),
    #[error("Could not write to the terminal.")]
    Output(#[from] io::Error),
}

fn main() -> ExitCode {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    let words = args.iter().map(|a| a.to_str()).collect::<Option<Vec<_>>>();
    let result = words.as_deref().ok_or(Error::Usage).and_then(dispatch);
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            let _ = writeln!(io::stderr(), "{error}");
            match error {
                Error::Usage => ExitCode::from(2),
                _ => ExitCode::FAILURE,
            }
        }
    }
}

fn dispatch(args: &[&str]) -> Result<(), Error> {
    match args {
        ["-h" | "--help"] | ["gui" | "status" | "scan" | "pair", "-h" | "--help"] => {
            writeln!(io::stdout(), "{HELP}")?;
            Ok(())
        }
        ["status"] => glib::MainContext::default().block_on(async {
            let rows = Bluez::system().await?.inventory().await?.keyboards;
            print_keyboards(&rows)
        }),
        _ => Err(Error::Usage),
    }
}

fn print_keyboards(rows: &[Keyboard]) -> Result<(), Error> {
    for keyboard in rows {
        writeln!(
            io::stdout(),
            "{}    {}    {}",
            keyboard.name,
            keyboard.id,
            keyboard.summary()
        )?;
    }
    Ok(())
}
