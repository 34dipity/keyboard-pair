use gio::glib;
use keyboard_pair::bluez::{Bluez, Error};
use std::process::ExitCode;

fn main() -> ExitCode {
    if std::env::args().nth(1).as_deref() != Some("status") {
        return ExitCode::from(2);
    }
    match glib::MainContext::default().block_on(status()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}

async fn status() -> Result<(), Error> {
    let client = Bluez::system().await?;
    for keyboard in client.inventory().await?.keyboards {
        println!(
            "{}    {}    {}",
            keyboard.name,
            keyboard.id,
            keyboard.link.label()
        );
    }
    Ok(())
}
