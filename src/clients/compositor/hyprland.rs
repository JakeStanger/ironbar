#[cfg(feature = "bindmode+hyprland")]
use super::{BindModeClient, BindModeUpdate};
#[cfg(feature = "keyboard+hyprland")]
use super::{KeyboardLayoutClient, KeyboardLayoutUpdate};
use crate::channels::SyncSenderExt;
use crate::{arc_mut, lock, spawn_blocking};
#[cfg(any(feature = "keyboard+hyprland", feature = "bindmode+hyprland"))]
use hyprland::event_listener::EventListener;
#[cfg(feature = "keyboard+hyprland")]
use hyprland::{ctl::switch_xkb_layout, data::Devices, prelude::*};
#[cfg(feature = "workspaces+hyprland")]
use std::io::{BufRead, BufReader, Read, Write};
#[cfg(feature = "workspaces+hyprland")]
use std::{collections::HashMap, os::unix::net::UnixStream};
use tokio::sync::broadcast::{Receiver, Sender, channel};
use tracing::error;
#[cfg(any(feature = "keyboard+hyprland", feature = "bindmode+hyprland"))]
use tracing::{debug, info};

#[cfg(feature = "workspaces+hyprland")]
use super::{WorkspaceKey, WorkspaceState, WorkspaceUpdate};

#[cfg(feature = "workspaces+hyprland")]
#[derive(Debug, thiserror::Error)]
enum WorkspaceError {
    #[error("Failed to read Hyprland environment: {0}")]
    Environment(#[from] std::env::VarError),
    #[error("Hyprland socket I/O failed: {0}")]
    Io(#[from] std::io::Error),
    #[error("Invalid Hyprland response: {0}")]
    Json(#[from] serde_json::Error),
    #[error("Expected workspace array")]
    ExpectedWorkspaceArray,
    #[error("Workspace ID must be an integer")]
    InvalidId,
    #[error("Workspace ID is outside the i32 range: {0}")]
    IdOutOfRange(#[from] std::num::TryFromIntError),
    #[error("Workspace without an ID is missing an address")]
    MissingAddress,
}

#[derive(Debug)]
struct TxRx<T> {
    tx: Sender<T>,
    _rx: Receiver<T>,
}
impl<T: Clone> TxRx<T> {
    fn new() -> Self {
        let (tx, rx) = channel(16);
        Self { tx, _rx: rx }
    }
}

#[derive(Debug)]
pub struct Client {
    #[cfg(feature = "workspaces+hyprland")]
    workspace: TxRx<WorkspaceUpdate>,
    /// Workspace state as last sent to subscribers.
    #[cfg(feature = "workspaces+hyprland")]
    workspace_state: std::sync::Arc<std::sync::Mutex<WorkspaceState>>,

    #[cfg(feature = "keyboard+hyprland")]
    keyboard_layout: TxRx<KeyboardLayoutUpdate>,

    #[cfg(feature = "bindmode+hyprland")]
    bindmode: TxRx<BindModeUpdate>,
}

impl Client {
    pub(crate) fn new() -> Self {
        let instance = Self {
            #[cfg(feature = "workspaces+hyprland")]
            workspace: TxRx::new(),
            #[cfg(feature = "workspaces+hyprland")]
            workspace_state: arc_mut!(WorkspaceState::default()),
            #[cfg(feature = "keyboard+hyprland")]
            keyboard_layout: TxRx::new(),
            #[cfg(feature = "bindmode+hyprland")]
            bindmode: TxRx::new(),
        };

        #[cfg(any(feature = "keyboard+hyprland", feature = "bindmode+hyprland"))]
        instance.listen_events();
        #[cfg(feature = "workspaces+hyprland")]
        instance.listen_workspace_events();
        instance
    }

    #[cfg(any(feature = "keyboard+hyprland", feature = "bindmode+hyprland"))]
    fn listen_events(&self) {
        info!("Starting Hyprland event listener");

        #[cfg(feature = "keyboard+hyprland")]
        let keyboard_layout_tx = self.keyboard_layout.tx.clone();

        #[cfg(feature = "bindmode+hyprland")]
        let bindmode_tx = self.bindmode.tx.clone();

        spawn_blocking(move || {
            let mut event_listener = EventListener::new();

            // we need a lock to ensure events don't run at the same time
            let lock = arc_mut!(());

            #[cfg(feature = "keyboard+hyprland")]
            Self::listen_keyboard_events(&keyboard_layout_tx, &mut event_listener, &lock);

            #[cfg(feature = "bindmode+hyprland")]
            Self::listen_bindmode_events(&bindmode_tx, &mut event_listener, &lock);

            if let Err(err) = event_listener.start_listener() {
                error!("Failed to start listener: {err:#}");
            }
        });
    }

    #[cfg(feature = "keyboard+hyprland")]
    fn listen_keyboard_events(
        keyboard_layout_tx: &Sender<KeyboardLayoutUpdate>,
        event_listener: &mut EventListener,
        lock: &std::sync::Arc<std::sync::Mutex<()>>,
    ) {
        let tx = keyboard_layout_tx.clone();
        let lock = lock.clone();

        event_listener.add_layout_changed_handler(move |layout_event| {
            let _lock = lock!(lock);

            let layout = if layout_event.layout_name.is_empty() {
                // FIXME: This field is empty due to bug in `hyprland-rs_0.4.0-alpha.3`. Which is already fixed in last betas

                // The layout may be empty due to a bug in `hyprland-rs`, because of which the `layout_event` is incorrect.
                //
                // Instead of:
                // ```
                // LayoutEvent {
                //     keyboard_name: "keychron-keychron-c2",
                //     layout_name: "English (US)",
                // }
                // ```
                //
                // We get:
                // ```
                // LayoutEvent {
                //     keyboard_name: "keychron-keychron-c2,English (US)",
                //     layout_name: "",
                // }
                // ```
                // 
                // Here we are trying to recover `layout_name` from `keyboard_name`

                let layout = layout_event.keyboard_name.as_str().split(',').nth(1);
                let Some(layout) = layout else {
                    error!(
                        "Failed to get layout from string: {}. The failed logic is a workaround for a bug in `hyprland 0.4.0-alpha.3`", layout_event.keyboard_name);
                    return;
                };

                layout.into()
            }
            else {
                layout_event.layout_name
            };

            debug!("Received layout: {layout:?}");
            tx.send_expect(KeyboardLayoutUpdate(layout));
        });
    }

    // the crate's listener dies on named workspaces, which have no numeric ID since Hyprland 0.57.
    // most workspace events also lack the monitor, so re-read the state and send what changed
    #[cfg(feature = "workspaces+hyprland")]
    fn listen_workspace_events(&self) {
        const EVENTS: &[&str] = &[
            "workspacev2",
            "focusedmon",
            "createworkspacev2",
            "destroyworkspacev2",
            "renameworkspace",
            "moveworkspacev2",
        ];

        let tx = self.workspace.tx.clone();
        let state = self.workspace_state.clone();

        spawn_blocking(move || {
            let stream = match socket_path(".socket2.sock")
                .and_then(|path| Ok(UnixStream::connect(path)?))
            {
                Ok(stream) => stream,
                Err(err) => {
                    error!("Failed to connect to Hyprland event socket: {err:#}");
                    return;
                }
            };

            for line in BufReader::new(stream).lines() {
                let line = match line {
                    Ok(line) => line,
                    Err(err) => {
                        error!("Failed to read Hyprland event: {err:#}");
                        break;
                    }
                };

                let event = line
                    .split_once(">>")
                    .map_or(line.as_str(), |(event, _)| event);
                if !EVENTS.contains(&event) {
                    continue;
                }

                let mut state = lock!(state);
                let new = workspace_state();

                for event in workspace_updates(&state, &new) {
                    tx.send_expect(event);
                }

                *state = new;
            }
        });
    }

    #[cfg(feature = "bindmode+hyprland")]
    fn listen_bindmode_events(
        bindmode_tx: &Sender<BindModeUpdate>,
        event_listener: &mut EventListener,
        lock: &std::sync::Arc<std::sync::Mutex<()>>,
    ) {
        let tx = bindmode_tx.clone();
        let lock = lock.clone();

        event_listener.add_sub_map_changed_handler(move |bind_mode| {
            let _lock = lock!(lock);
            debug!("Received bind mode: {bind_mode:?}");

            tx.send_expect(BindModeUpdate {
                name: bind_mode,
                pango_markup: false,
            });
        });
    }
}

#[cfg(feature = "workspaces+hyprland")]
impl super::WorkspaceClient for Client {
    fn state(&self) -> WorkspaceState {
        let mut state = lock!(self.workspace_state);
        *state = workspace_state();
        state.clone()
    }

    fn subscribe(&self) -> Receiver<WorkspaceUpdate> {
        self.workspace.tx.subscribe()
    }
}

#[cfg(feature = "workspaces+hyprland")]
fn workspace_state() -> WorkspaceState {
    let focused = request_json("j/activeworkspace")
        .inspect_err(|err| error!("Failed to get active workspace: {err:#}"))
        .ok()
        .and_then(|w| {
            Some(WorkspaceKey::new(
                w["monitor"].as_str()?,
                w["name"].as_str()?,
            ))
        });

    let indices = get_normalized_workspaces()
        .inspect_err(|err| error!("Failed to get workspaces: {err:#}"))
        .unwrap_or_default()
        .iter()
        .filter_map(|w| {
            let key = WorkspaceKey::new(w["monitor"].as_str()?, w["name"].as_str()?);
            Some((key, w["id"].as_i64()?))
        })
        .collect();

    WorkspaceState { focused, indices }
}

#[cfg(feature = "workspaces+hyprland")]
fn workspace_updates(old: &WorkspaceState, new: &WorkspaceState) -> Vec<WorkspaceUpdate> {
    let indices = new
        .indices
        .iter()
        .filter(|entry| !old.indices.contains(entry))
        .map(|(key, index)| WorkspaceUpdate::Index(key.clone(), *index));

    let focused = new
        .focused
        .clone()
        .filter(|key| old.focused.as_ref() != Some(key))
        .map(WorkspaceUpdate::Focused);

    indices.chain(focused).collect()
}

#[cfg(feature = "keyboard+hyprland")]
impl KeyboardLayoutClient for Client {
    fn set_next_active(&self) {
        let Ok(devices) = Devices::get() else {
            error!("Failed to get devices");
            return;
        };

        let device = devices
            .keyboards
            .iter()
            .find(|k| k.main)
            .map(|k| k.name.clone());

        if let Some(device) = device {
            if let Err(e) =
                switch_xkb_layout::call(device, switch_xkb_layout::SwitchXKBLayoutCmdTypes::Next)
            {
                error!("Failed to switch keyboard layout due to Hyprland error: {e}");
            }
        } else {
            error!("Failed to get keyboard device from hyprland");
        }
    }

    fn subscribe(&self) -> Receiver<KeyboardLayoutUpdate> {
        let rx = self.keyboard_layout.tx.subscribe();

        match Devices::get().map(|devices| {
            devices
                .keyboards
                .iter()
                .find(|k| k.main)
                .map(|k| k.active_keymap.clone())
        }) {
            Ok(Some(layout)) => {
                self.keyboard_layout
                    .tx
                    .send_expect(KeyboardLayoutUpdate(layout));
            }
            Ok(None) => error!("Failed to get current keyboard layout hyprland"),
            Err(err) => error!("Failed to get devices: {err:#?}"),
        }

        rx
    }
}

#[cfg(feature = "bindmode+hyprland")]
impl BindModeClient for Client {
    fn subscribe(&self) -> super::Result<Receiver<BindModeUpdate>> {
        Ok(self.bindmode.tx.subscribe())
    }
}

#[cfg(feature = "workspaces+hyprland")]
fn normalize_workspace_ids(
    data: &mut serde_json::Value,
) -> std::result::Result<(), WorkspaceError> {
    let workspaces = data
        .as_array_mut()
        .ok_or(WorkspaceError::ExpectedWorkspaceArray)?;
    let mut ids: HashMap<String, i32> = HashMap::new();
    for workspace in workspaces.iter() {
        if let Some(id) = workspace.get("id") {
            let id = i32::try_from(id.as_i64().ok_or(WorkspaceError::InvalidId)?)?;
            let address = workspace["address"]
                .as_str()
                .map(String::from)
                .unwrap_or_else(|| id.to_string());

            ids.insert(address, id);
        }
    }
    // Missing Ids
    let mut next_id = -1;

    for workspace in workspaces.iter_mut() {
        if workspace.get("id").is_some() {
            continue;
        }

        let address = workspace["address"]
            .as_str()
            .ok_or(WorkspaceError::MissingAddress)?;

        while ids.values().any(|&id| id == next_id) {
            next_id -= 1;
        }

        ids.insert(address.to_owned(), next_id);
        workspace["id"] = serde_json::json!(next_id);

        next_id -= 1;
    }
    Ok(())
}

#[cfg(feature = "workspaces+hyprland")]
fn get_normalized_workspaces() -> std::result::Result<Vec<serde_json::Value>, WorkspaceError> {
    let mut data = request_json("j/workspaces")?;

    normalize_workspace_ids(&mut data)?;

    match data {
        serde_json::Value::Array(workspaces) => Ok(workspaces),
        _ => Err(WorkspaceError::ExpectedWorkspaceArray),
    }
}

#[cfg(feature = "workspaces+hyprland")]
fn socket_path(socket: &str) -> std::result::Result<String, WorkspaceError> {
    let runtime_dir = std::env::var("XDG_RUNTIME_DIR")
        .or_else(|_| std::env::var("UID").map(|uid| format!("/run/user/{uid}")))?;
    let instance = std::env::var("HYPRLAND_INSTANCE_SIGNATURE")?;
    Ok(format!("{runtime_dir}/hypr/{instance}/{socket}"))
}

#[cfg(feature = "workspaces+hyprland")]
fn request_json(command: &str) -> std::result::Result<serde_json::Value, WorkspaceError> {
    let mut stream = UnixStream::connect(socket_path(".socket.sock")?)?;
    stream.write_all(command.as_bytes())?;

    let mut response = String::new();
    stream.read_to_string(&mut response)?;

    Ok(serde_json::from_str(&response)?)
}

#[cfg(all(test, feature = "workspaces+hyprland"))]
mod tests {
    use super::{
        WorkspaceError, WorkspaceKey, WorkspaceState, WorkspaceUpdate, normalize_workspace_ids,
        workspace_updates,
    };
    use serde_json::json;

    #[test]
    fn only_changes_are_sent() {
        let key = |name: &str| WorkspaceKey::new("A", name);
        let old = WorkspaceState {
            focused: Some(key("1")),
            indices: vec![(key("1"), 1)],
        };
        let new = WorkspaceState {
            focused: Some(key("1")),
            indices: vec![(key("1"), 1), (key("2"), 2)],
        };

        let events = workspace_updates(&old, &new);

        assert!(matches!(&events[..], [WorkspaceUpdate::Index(k, 2)] if *k == key("2")));
    }

    #[test]
    fn assigns_missing_ids_without_overwriting_existing_ids() {
        let mut data = json!([
            {"id": 1},
            {"address": "first"},
            {"id": -1},
            {"address": "second"}
        ]);

        normalize_workspace_ids(&mut data).expect("workspace ID normalization should succeed");

        assert_eq!(data[0]["id"], 1);
        assert_eq!(data[1]["id"], -2);
        assert_eq!(data[2]["id"], -1);
        assert_eq!(data[3]["id"], -3);
    }

    #[test]
    fn rejects_invalid_workspace_data_with_typed_errors() {
        assert!(matches!(
            normalize_workspace_ids(&mut json!({})),
            Err(WorkspaceError::ExpectedWorkspaceArray)
        ));
        for id in [json!(null), json!("1"), json!(1.5)] {
            assert!(matches!(
                normalize_workspace_ids(&mut json!([{"id": id}])),
                Err(WorkspaceError::InvalidId)
            ));
        }
        for id in [i64::from(i32::MIN) - 1, i64::from(i32::MAX) + 1] {
            assert!(matches!(
                normalize_workspace_ids(&mut json!([{"id": id}])),
                Err(WorkspaceError::IdOutOfRange(_))
            ));
        }
        assert!(matches!(
            normalize_workspace_ids(&mut json!([{}])),
            Err(WorkspaceError::MissingAddress)
        ));
    }
}
