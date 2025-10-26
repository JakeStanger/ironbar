#[cfg(feature = "workspaces+sway")]
use super::{WorkspaceKey, WorkspaceState, WorkspaceUpdate};
use crate::channels::SyncSenderExt;
use crate::clients::sway::Client;
#[cfg(feature = "keyboard+sway")]
use crate::spawn;
use crate::{await_sync, error};
#[cfg(feature = "keyboard+sway")]
use swayipc_async::{InputChange, InputEvent};
#[cfg(feature = "workspaces+sway")]
use swayipc_async::{Node, WorkspaceChange, WorkspaceEvent};
use tokio::sync::broadcast::{Receiver, channel};

#[cfg(feature = "workspaces+sway")]
impl super::WorkspaceClient for Client {
    fn state(&self) -> WorkspaceState {
        let workspaces = await_sync(get_workspaces(self));

        WorkspaceState {
            focused: workspaces
                .iter()
                .find(|w| w.focused)
                .map(|w| WorkspaceKey::new(&w.output, &w.name)),
            indices: workspaces
                .iter()
                .filter(|w| w.num >= 0)
                .map(|w| (WorkspaceKey::new(&w.output, &w.name), i64::from(w.num)))
                .collect(),
        }
    }

    fn subscribe(&self) -> Receiver<WorkspaceUpdate> {
        let (tx, rx) = channel(16);

        await_sync(async {
            //tracked to catch rename/move
            let focused = get_workspaces(self)
                .await
                .iter()
                .find(|w| w.focused)
                .map(|w| w.id);
            let focused = std::sync::Mutex::new(focused);

            let res = self
                .add_listener::<WorkspaceEvent>(move |event| {
                    for event in workspace_updates(event, &mut *crate::lock!(focused)) {
                        tx.send_expect(event);
                    }
                })
                .await;

            if let Err(err) = res {
                error!("failed to listen to sway workspace events: {err}");
            }
        });

        rx
    }
}

#[cfg(feature = "workspaces+sway")]
async fn get_workspaces(client: &Client) -> Vec<swayipc_async::Workspace> {
    client
        .connection()
        .lock()
        .await
        .get_workspaces()
        .await
        .unwrap_or_else(|err| {
            error!("failed to get sway workspaces: {err}");
            vec![]
        })
}

#[cfg(feature = "workspaces+sway")]
fn workspace_updates(event: &WorkspaceEvent, focused: &mut Option<i64>) -> Vec<WorkspaceUpdate> {
    let Some(node) = &event.current else {
        return vec![];
    };

    let (Some(output), Some(name)) = (&node.output, &node.name) else {
        return vec![];
    };

    let key = WorkspaceKey::new(output, name);

    match event.change {
        WorkspaceChange::Focus => {
            *focused = Some(node.id);
            vec![WorkspaceUpdate::Focused(key)]
        }
        WorkspaceChange::Init => index_event(node, key).into_iter().collect(),
        // the key changes on rename/move,
        // so the index and focus are re-sent under the new key
        WorkspaceChange::Rename | WorkspaceChange::Move => {
            let focused =
                (*focused == Some(node.id)).then(|| WorkspaceUpdate::Focused(key.clone()));
            index_event(node, key).into_iter().chain(focused).collect()
        }
        _ => vec![],
    }
}

#[cfg(feature = "workspaces+sway")]
fn index_event(node: &Node, key: WorkspaceKey) -> Option<WorkspaceUpdate> {
    node.num
        .filter(|num| *num >= 0)
        .map(|num| WorkspaceUpdate::Index(key, i64::from(num)))
}

#[cfg(feature = "keyboard+sway")]
use super::{KeyboardLayoutClient, KeyboardLayoutUpdate};

#[cfg(feature = "keyboard+sway")]
impl KeyboardLayoutClient for Client {
    fn set_next_active(&self) {
        let client = self.connection().clone();
        spawn(async move {
            let mut client = client.lock().await;

            let inputs = client.get_inputs().await.expect("to get inputs");

            if let Some(keyboard) = inputs
                .into_iter()
                .find(|i| i.xkb_active_layout_name.is_some())
            {
                if let Err(e) = client
                    .run_command(format!(
                        "input {} xkb_switch_layout next",
                        keyboard.identifier
                    ))
                    .await
                {
                    error!("Failed to switch keyboard layout due to Sway error: {e}");
                }
            } else {
                error!("Failed to get keyboard identifier from Sway");
            }
        });
    }

    fn subscribe(&self) -> Receiver<KeyboardLayoutUpdate> {
        let (tx, rx) = channel(16);

        let client = self.connection().clone();

        await_sync(async {
            let mut client = client.lock().await;
            let inputs = client.get_inputs().await.expect("to get inputs");

            if let Some(layout) = inputs.into_iter().find_map(|i| i.xkb_active_layout_name) {
                tx.send_expect(KeyboardLayoutUpdate(layout));
            } else {
                error!("Failed to get keyboard layout from Sway!");
            }

            drop(client);

            self.add_listener::<InputEvent>(move |event| {
                if let Ok(layout) = KeyboardLayoutUpdate::try_from(event.clone()) {
                    tx.send_expect(layout);
                }
            })
            .await
            .expect("to add listener");
        });

        rx
    }
}

#[cfg(feature = "keyboard+sway")]
impl TryFrom<InputEvent> for KeyboardLayoutUpdate {
    type Error = ();

    fn try_from(value: InputEvent) -> Result<Self, Self::Error> {
        match value.change {
            InputChange::XkbLayout | InputChange::XkbKeymap => {
                if let Some(layout) = value.input.xkb_active_layout_name {
                    Ok(KeyboardLayoutUpdate(layout))
                } else {
                    Err(())
                }
            }
            _ => Err(()),
        }
    }
}

#[cfg(feature = "bindmode+sway")]
use super::{BindModeClient, BindModeUpdate};

#[cfg(feature = "bindmode+sway")]
impl BindModeClient for Client {
    fn subscribe(&self) -> super::Result<Receiver<BindModeUpdate>> {
        let (tx, rx) = channel(16);

        await_sync(async {
            self.add_listener::<swayipc_async::ModeEvent>(move |mode| {
                tracing::trace!("mode: {:?}", mode);

                // when no binding is active the bindmode is named "default", but we must display
                // nothing in this case.
                let name = if mode.change == "default" {
                    String::new()
                } else {
                    mode.change.clone()
                };

                tx.send_expect(BindModeUpdate {
                    name,
                    pango_markup: mode.pango_markup,
                });
            })
            .await
        })
        .map_err(|err| super::Error::Other(err.into()))?;

        Ok(rx)
    }
}
