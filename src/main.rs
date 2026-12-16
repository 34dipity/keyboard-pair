use futures::{FutureExt, StreamExt, future::FusedFuture, select_biased};
use gio::glib;
use keyboard_pair::{
    bluez::{Bluez, Error as BluetoothError},
    devices::{Ambiguous, Inventory, Keyboard, Link, realforce_slot},
};
use std::io::{self, IsTerminal, Write};
use std::process::ExitCode;
use std::time::Duration;
use std::{cell::RefCell, rc::Rc};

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
    #[error("Could not open a display. Run keyboard-pair scan in a terminal.")]
    Display,
    #[error("Open a terminal for the pairing code or run keyboard-pair gui.")]
    NoTerminal,
    #[error(transparent)]
    Ambiguous(#[from] Ambiguous),
    #[error("Search canceled.")]
    Interrupted,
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
                Error::Interrupted | Error::Bluetooth(BluetoothError::Cancelled) => {
                    ExitCode::from(130)
                }
                _ => ExitCode::FAILURE,
            }
        }
    }
}

fn dispatch(args: &[&str]) -> Result<(), Error> {
    match args {
        [] | ["gui"] => keyboard_pair::window::launch().map_err(|_| Error::Display),
        ["-h" | "--help"] | ["gui" | "status" | "scan" | "pair", "-h" | "--help"] => {
            writeln!(io::stdout(), "{HELP}")?;
            Ok(())
        }
        ["status"] => glib::MainContext::default().block_on(async {
            let rows = Bluez::system().await?.inventory().await?.keyboards;
            print_keyboards(&rows)
        }),
        ["scan"] => glib::MainContext::default().block_on(scan(15)),
        ["pair", name] if !name.trim().is_empty() && !name.starts_with('-') => {
            glib::MainContext::default().block_on(pair(name))
        }
        ["scan", seconds] => {
            let seconds = seconds
                .parse()
                .ok()
                .filter(|n| (1..=120).contains(n))
                .ok_or(Error::Usage)?;
            glib::MainContext::default().block_on(scan(seconds))
        }
        _ => Err(Error::Usage),
    }
}

async fn pair(name: &str) -> Result<(), Error> {
    let client = Bluez::system().await?;
    let mut inventory = client.inventory().await?;
    if inventory.find(name)?.is_none() {
        if !io::stderr().is_terminal() {
            return Err(Error::NoTerminal);
        }
        if let Some(slot) = realforce_slot(name) {
            writeln!(
                io::stderr(),
                "On a REALFORCE R3, press Fn+P, then Fn+{slot} if slot {slot} is free."
            )?;
        } else {
            writeln!(io::stderr(), "Put the keyboard in pairing mode.")?;
        }
        inventory = search(&client, 60, Some(name)).await?;
    }
    let keyboard = inventory.find(name)?.ok_or(BluetoothError::Missing)?;
    let mut signals = interrupts();
    if keyboard.link != Link::Available {
        return print_keyboards(&[client
            .pair(keyboard, |_| {}, signals.next().map(drop))
            .await?]);
    }
    if !io::stderr().is_terminal() {
        return Err(Error::NoTerminal);
    }
    writeln!(
        io::stderr(),
        "Type the code on {} and press Enter.",
        keyboard.name
    )?;
    let (abort, failed) = futures::channel::oneshot::channel();
    let abort = RefCell::new(Some(abort));
    let failure = Rc::new(RefCell::new(None));
    let output = failure.clone();
    let show = move |value: Option<keyboard_pair::passkey::Passkey>| {
        let mut line = io::stderr().lock();
        let result = match value {
            Some(code) => match code.entered() {
                Some(count) => write!(line, "\r\x1b[2KPIN    {}    {count}/6", code.digits()),
                None => write!(line, "\r\x1b[2KPIN    {}", code.digits()),
            },
            None => write!(line, "\r\x1b[2K"),
        };
        if let Err(error) = result.and_then(|_| line.flush())
            && let Some(cancel) = abort.borrow_mut().take()
        {
            *output.borrow_mut() = Some(error);
            let _ = cancel.send(());
        }
    };
    let write_error = async {
        if failed.await.is_err() {
            std::future::pending::<()>().await;
        }
    };
    let cancel = async {
        select_biased! {
            () = write_error.fuse() => (),
            _ = signals.next().fuse() => (),
        }
    };
    let result = client.pair(keyboard, show, cancel).await;
    if let Some(error) = failure.take() {
        return Err(error.into());
    }
    print_keyboards(&[result?])
}

fn interrupts() -> impl futures::Stream<Item = ()> + Unpin {
    let signals = [libc::SIGINT, libc::SIGTERM, libc::SIGHUP];
    futures::stream::select_all(signals.map(glib_unix::signal_stream))
}

async fn scan(seconds: u64) -> Result<(), Error> {
    let client = Bluez::system().await?;
    let inventory = search(&client, seconds, None).await?;
    print_keyboards(&inventory.keyboards)
}

async fn search(client: &Bluez, seconds: u64, query: Option<&str>) -> Result<Inventory, Error> {
    let mut signals = interrupts();
    let mut cancel = Box::pin(signals.next().fuse());
    if cancel.as_mut().now_or_never().is_some() {
        return Err(Error::Interrupted);
    }
    let mut latest = None;
    writeln!(io::stderr(), "Scanning for keyboards…")?;
    let deadline = async {
        select_biased! {
            _ = cancel => (),
            () = glib::timeout_future(Duration::from_secs(seconds)).fuse() => (),
        }
    };
    client
        .scan(deadline, |view| {
            let found = query.is_some_and(|q| !matches!(view.find(q), Ok(None)));
            latest = Some(view);
            Ok(found)
        })
        .await?;
    if cancel.is_terminated() {
        return Err(Error::Interrupted);
    }
    latest.ok_or(BluetoothError::Missing.into())
}

fn print_keyboards(rows: &[Keyboard]) -> Result<(), Error> {
    if rows.is_empty() {
        writeln!(
            io::stderr(),
            "No keyboards found. Put the keyboard in pairing mode and run keyboard-pair scan."
        )?;
    }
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
