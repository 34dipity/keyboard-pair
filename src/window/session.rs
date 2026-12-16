use super::{View, prompt::Prompt};
use crate::bluez::{Bluez, Error};
use crate::devices::{Inventory, Keyboard};
use futures::{FutureExt, StreamExt, channel::mpsc, select_biased};
use gio::glib;
use gtk::prelude::*;
use std::rc::Rc;
use std::time::Duration;

enum Task {
    Scan,
    Select(Keyboard),
}

enum Action {
    Start(Task),
    Cancel,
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
    let closing = gio::Cancellable::new();
    let closed = closing.clone();
    let close = send.clone();
    window.connect_close_request(move |_| {
        closed.cancel();
        let _ = close.unbounded_send(Action::Close);
        glib::Propagation::Stop
    });
    let keys = gtk::EventControllerKey::new();
    keys.set_name(Some("Keyboard Pairing"));
    let shortcuts = send.clone();
    keys.connect_key_pressed(move |keys, key, _, modifiers| {
        use gtk::gdk::{Key, ModifierType};
        let action = match (key, modifiers & gtk::accelerator_get_default_mod_mask()) {
            (Key::w, ModifierType::CONTROL_MASK) => {
                if let Some(window) = keys.widget().and_downcast::<gtk::Window>() {
                    window.close();
                }
                return glib::Propagation::Stop;
            }
            (Key::r, ModifierType::CONTROL_MASK) => Action::Start(Task::Scan),
            (Key::Escape, m) if m.is_empty() => Action::Cancel,
            _ => return glib::Propagation::Proceed,
        };
        let _ = shortcuts.unbounded_send(action);
        glib::Propagation::Stop
    });
    window.add_controller(keys);
    let scan = send.clone();
    view.scan.connect_clicked(move |_| {
        let _ = scan.unbounded_send(Action::Start(Task::Scan));
    });
    view.message("Looking for saved keyboards…");
    window.present();
    glib::spawn_future_local(async move {
        let mut current = match gio::CancellableFuture::new(connect(), closing.clone()).await {
            Ok(Ok(client)) => Some(client),
            Ok(Err(error)) => {
                view.unavailable(&error);
                None
            }
            Err(_) => {
                view.window.destroy();
                return;
            }
        };
        let mut pending = None;
        loop {
            let action = match pending.take() {
                Some(action) => action,
                None => match view
                    .next_action(current.as_ref(), &send, &mut actions)
                    .await
                {
                    Ok(action) => action,
                    Err(error) => {
                        view.unavailable(&error);
                        current = None;
                        continue;
                    }
                },
            };
            let task = match action {
                Action::Close => break,
                Action::Cancel => continue,
                Action::Start(task) => task,
            };
            match task {
                Task::Scan => match gio::CancellableFuture::new(connect(), closing.clone()).await {
                    Err(_) => break,
                    Ok(Ok(client)) => {
                        (current, pending) = view.discover(client, &send, &mut actions).await;
                    }
                    Ok(Err(error)) => {
                        view.unavailable(&error);
                        current = None;
                    }
                },
                Task::Select(keyboard) => {
                    if let Some(client) = &current
                        && !view.select(client, &keyboard, &send, &mut actions).await
                    {
                        break;
                    }
                }
            }
        }
        view.window.destroy();
    });
    window
}

impl View {
    async fn next_action(
        &self,
        client: Option<&Bluez>,
        send: &Sender,
        actions: &mut Actions,
    ) -> Result<Action, Error> {
        let next = async { actions.next().await.unwrap_or(Action::Close) };
        let Some(client) = client else {
            return Ok(next.await);
        };
        client
            .observe(next, |inventory| {
                self.populate(inventory, send);
                Ok(None)
            })
            .await
    }

    async fn select(
        &self,
        client: &Bluez,
        keyboard: &Keyboard,
        send: &Sender,
        actions: &mut Actions,
    ) -> bool {
        let prompt = Rc::new(Prompt::new(keyboard));
        self.window.set_child(Some(&prompt.page));
        let cancel = send.clone();
        prompt.cancel.connect_clicked(move |_| {
            let _ = cancel.unbounded_send(Action::Cancel);
        });
        prompt.cancel.grab_focus();
        let mut keep_open = true;
        let until = async {
            loop {
                match actions.next().await {
                    Some(Action::Cancel) => break,
                    Some(Action::Close) | None => {
                        keep_open = false;
                        break;
                    }
                    _ => continue,
                }
            }
        };
        let screen = prompt.clone();
        let result = client
            .pair(keyboard, move |key| screen.display(key), until)
            .await;
        prompt.display(None);
        if !keep_open {
            return false;
        }
        match client.inventory().await {
            Ok(state) => self.populate(state, send),
            Err(error) => self.unavailable(&error),
        }
        self.window.set_child(Some(&self.browse));
        self.scan.grab_focus();
        if let Err(error) = result {
            self.message(&error.to_string());
        }
        true
    }

    fn unavailable(&self, error: &Error) {
        self.visible.take();
        self.render(&[], |_| {});
        self.message(&error.to_string());
    }

    fn populate(&self, inventory: Inventory, send: &Sender) {
        if self.visible.borrow().as_ref() == Some(&inventory.keyboards) {
            return;
        }
        let send = send.clone();
        self.render(&inventory.keyboards, move |keyboard| {
            let _ = send.unbounded_send(Action::Start(Task::Select(keyboard)));
        });
        self.visible.replace(Some(inventory.keyboards));
    }

    async fn discover(
        &self,
        client: Bluez,
        send: &Sender,
        actions: &mut Actions,
    ) -> (Option<Bluez>, Option<Action>) {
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
            Err(error) => {
                let keep = if matches!(error, Error::StopScan(_)) {
                    self.message(&error.to_string());
                    Some(client)
                } else {
                    self.unavailable(&error);
                    None
                };
                return (
                    keep,
                    pending.filter(|action| matches!(action, Action::Close)),
                );
            }
            Ok(()) if self.list.row_at_index(0).is_none() => {
                self.message("No keyboards found. Check pairing mode and scan again.")
            }
            Ok(()) => self.message(""),
        }
        (
            Some(client),
            pending.filter(|action| !matches!(action, Action::Start(Task::Scan) | Action::Cancel)),
        )
    }
}
