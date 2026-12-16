use super::View;
use crate::bluez::{Bluez, Error};
use crate::devices::{Inventory, Keyboard};
use futures::{FutureExt, StreamExt, channel::mpsc, select_biased};
use gio::glib;
use gtk::prelude::*;
use std::time::Duration;

enum Action {
    Scan,
    Select(Keyboard),
    Close,
}

type Sender = mpsc::UnboundedSender<Action>;
type Actions = mpsc::UnboundedReceiver<Action>;

pub fn open(
    app: Option<&gtk::Application>,
    connect: impl AsyncFn() -> Result<Bluez, Error> + 'static,
) -> gtk::Window {
    let view = View::new();
    let window = view.window.clone();
    window.set_application(app);
    let (send, mut actions) = mpsc::unbounded();
    let close = send.clone();
    window.connect_close_request(move |_| {
        let _ = close.unbounded_send(Action::Close);
        glib::Propagation::Stop
    });
    let scan = send.clone();
    view.scan.connect_clicked(move |_| {
        let _ = scan.unbounded_send(Action::Scan);
    });
    view.message("Looking for saved keyboards…");
    window.present();
    glib::spawn_future_local(async move {
        let load = async { connect().await?.inventory().await }.await;
        match load {
            Ok(inventory) => view.populate(inventory, &send),
            Err(error) => view.message(&error.to_string()),
        }
        let mut pending = None;
        loop {
            let action = match pending.take() {
                Some(action) => action,
                None => actions.next().await.unwrap_or(Action::Close),
            };
            if matches!(action, Action::Close) {
                break;
            }
            let client = match connect().await {
                Ok(client) => client,
                Err(error) => {
                    view.message(&error.to_string());
                    continue;
                }
            };
            match action {
                Action::Close => break,
                Action::Scan => pending = view.discover(&client, &send, &mut actions).await,
                Action::Select(keyboard) => {
                    view.list.set_sensitive(false);
                    view.scan.set_sensitive(false);
                    view.message("Connecting…");
                    let result = client.connect(&keyboard).await;
                    let inventory = client.inventory().await;
                    view.list.set_sensitive(true);
                    view.scan.set_sensitive(true);
                    match inventory {
                        Ok(state) => view.populate(state, &send),
                        Err(error) => view.message(&error.to_string()),
                    }
                    if let Err(error) = result {
                        view.message(&error.to_string());
                    }
                }
            }
        }
        view.window.destroy();
    });
    window
}

impl View {
    fn populate(&self, inventory: Inventory, send: &Sender) {
        let send = send.clone();
        self.render(&inventory.keyboards, move |keyboard| {
            let _ = send.unbounded_send(Action::Select(keyboard));
        });
    }

    async fn discover(
        &self,
        client: &Bluez,
        send: &Sender,
        actions: &mut Actions,
    ) -> Option<Action> {
        self.scan.set_label("_Stop");
        self.message("Scanning for keyboards…");
        let mut pending = None;
        let until = async {
            select_biased! {
                action = actions.next().fuse() => pending = action,
                () = glib::timeout_future(Duration::from_secs(60)).fuse() => (),
            }
        };
        let result = client
            .scan(until, |state| {
                self.populate(state, send);
                self.message("Scanning for keyboards…");
                Ok(false)
            })
            .await;
        self.scan.set_label("_Scan");
        match result {
            Err(error) => self.message(&error.to_string()),
            Ok(()) if self.list.row_at_index(0).is_none() => {
                self.message("No keyboards found. Check pairing mode and scan again.")
            }
            Ok(()) => self.message(""),
        }
        pending.filter(|action| !matches!(action, Action::Scan))
    }
}
