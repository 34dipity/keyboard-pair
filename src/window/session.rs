use super::View;
use crate::bluez::{Bluez, Error};
use futures::{FutureExt, StreamExt, channel::mpsc, select_biased};
use gio::glib;
use gtk::prelude::*;
use std::time::Duration;

enum Action {
    Scan,
    Close,
}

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
    view.scan.connect_clicked(move |_| {
        let _ = send.unbounded_send(Action::Scan);
    });
    view.message("Looking for saved keyboards…");
    window.present();
    glib::spawn_future_local(async move {
        let load = async { connect().await?.inventory().await }.await;
        match load {
            Ok(inventory) => view.render(&inventory.keyboards, |_| {}),
            Err(error) => view.message(&error.to_string()),
        }
        while let Some(Action::Scan) = actions.next().await {
            let client = match connect().await {
                Ok(client) => client,
                Err(error) => {
                    view.message(&error.to_string());
                    continue;
                }
            };
            if !view.discover(&client, &mut actions).await {
                break;
            }
        }
        view.window.destroy();
    });
    window
}

impl View {
    async fn discover(
        &self,
        client: &Bluez,
        actions: &mut mpsc::UnboundedReceiver<Action>,
    ) -> bool {
        self.scan.set_label("_Stop");
        self.message("Scanning for keyboards…");
        let mut keep_open = true;
        let until = async {
            select_biased! {
                action = actions.next().fuse() => keep_open = matches!(action, Some(Action::Scan)),
                () = glib::timeout_future(Duration::from_secs(60)).fuse() => (),
            }
        };
        let result = client
            .scan(until, |state| {
                self.render(&state.keyboards, |_| {});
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
        keep_open
    }
}
