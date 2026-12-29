#[cfg(feature = "bindmode+hyprland")]
use super::{BindModeClient, BindModeUpdate};
#[cfg(feature = "keyboard+hyprland")]
use super::{KeyboardLayoutClient, KeyboardLayoutUpdate};
use super::{Visibility, Workspace};
use crate::channels::SyncSenderExt;
use crate::{arc_mut, lock, spawn_blocking};
use hyprland::Result;
use hyprland::ctl::switch_xkb_layout;
use hyprland::data::{Devices, Workspace as HWorkspace};
use hyprland::dispatch::{Dispatch, DispatchType, WorkspaceIdentifierWithSpecial};
use hyprland::event_listener::EventListener;
use hyprland::prelude::*;
use hyprland::shared::{HyprDataVec, WorkspaceType};
#[cfg(feature = "workspaces+hyprland")]
use serde::{Deserialize, de::DeserializeOwned};
#[cfg(feature = "workspaces+hyprland")]
use std::io::{Read, Write};
#[cfg(feature = "workspaces+hyprland")]
use std::{collections::HashMap, os::unix::net::UnixStream};
use tokio::sync::broadcast::{Receiver, Sender, channel};
use tracing::{debug, error, info, warn};

#[cfg(feature = "workspaces")]
use super::WorkspaceUpdate;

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

    #[cfg(feature = "workspaces+hyprland")]
    use_lua_dispatch: bool,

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
            use_lua_dispatch: detect_lua_config(),
            #[cfg(feature = "keyboard+hyprland")]
            keyboard_layout: TxRx::new(),
            #[cfg(feature = "bindmode+hyprland")]
            bindmode: TxRx::new(),
        };

        instance.listen_events();
        instance
    }

    fn listen_events(&self) {
        info!("Starting Hyprland event listener");

        #[cfg(feature = "workspaces+hyprland")]
        let workspace_tx = self.workspace.tx.clone();

        #[cfg(feature = "keyboard+hyprland")]
        let keyboard_layout_tx = self.keyboard_layout.tx.clone();

        #[cfg(feature = "bindmode+hyprland")]
        let bindmode_tx = self.bindmode.tx.clone();

        spawn_blocking(move || {
            let mut event_listener = EventListener::new();

            // we need a lock to ensure events don't run at the same time
            let lock = arc_mut!(());

            // cache the active workspace since Hyprland doesn't give us the prev active
            #[cfg(feature = "workspaces+hyprland")]
            Self::listen_workspace_events(&workspace_tx, &mut event_listener, &lock);

            #[cfg(feature = "keyboard+hyprland")]
            Self::listen_keyboard_events(&keyboard_layout_tx, &mut event_listener, &lock);

            #[cfg(feature = "bindmode+hyprland")]
            Self::listen_bindmode_events(&bindmode_tx, &mut event_listener, &lock);

            if let Err(err) = event_listener.start_listener() {
                error!("Failed to start listener: {err:#}");
            }
        });
    }

    #[cfg(feature = "workspaces+hyprland")]
    fn listen_workspace_events(
        tx: &Sender<WorkspaceUpdate>,
        event_listener: &mut EventListener,
        lock: &std::sync::Arc<std::sync::Mutex<()>>,
    ) {
        let active = Self::get_active_workspace().map_or_else(
            |err| {
                error!("Failed to get active workspace: {err:#?}");
                None
            },
            Some,
        );
        let active = arc_mut!(active);

        {
            let tx = tx.clone();
            let lock = lock.clone();
            let active = active.clone();

            event_listener.add_workspace_added_handler(move |event| {
                let _lock = lock!(lock);
                debug!("Added workspace: {event:?}");

                let workspace_name = get_workspace_name(event.name);
                let prev_workspace = lock!(active);

                let workspace = Self::get_workspace(&workspace_name, prev_workspace.as_ref());

                match workspace {
                    Ok(Some(workspace)) => {
                        tx.send_expect(WorkspaceUpdate::Add(workspace));
                    }
                    Err(e) => error!("Failed to get workspace: {e:#}"),
                    _ => {}
                }
            });
        }

        {
            let tx = tx.clone();
            let lock = lock.clone();
            let active = active.clone();

            event_listener.add_workspace_changed_handler(move |event| {
                let _lock = lock!(lock);

                let mut prev_workspace = lock!(active);

                debug!(
                    "Received workspace change: {:?} -> {event:?}",
                    prev_workspace.as_ref().map(|w| &w.id)
                );

                let workspace_name = get_workspace_name(event.name);
                let workspace = Self::get_workspace(&workspace_name, prev_workspace.as_ref());

                match workspace {
                    Ok(Some(workspace)) if !workspace.visibility.is_focused() => {
                        Self::send_focus_change(&mut prev_workspace, workspace, &tx);
                    }
                    Ok(None) => {
                        error!("Unable to locate workspace");
                    }
                    Err(e) => error!("Failed to get workspace: {e:#}"),
                    _ => {}
                }
            });
        }

        {
            let tx = tx.clone();
            let lock = lock.clone();
            let active = active.clone();

            event_listener.add_active_monitor_changed_handler(move |event_data| {
                let _lock = lock!(lock);
                let Some(workspace_type) = event_data.workspace_name else {
                    warn!("Received active monitor change with no workspace name");
                    return;
                };

                let mut prev_workspace = lock!(active);

                debug!(
                    "Received active monitor change: {:?} -> {workspace_type:?}",
                    prev_workspace.as_ref().map(|w| &w.name)
                );

                let workspace_name = get_workspace_name(workspace_type);
                let workspace = Self::get_workspace(&workspace_name, prev_workspace.as_ref());

                match workspace {
                    Ok(Some(workspace)) if !workspace.visibility.is_focused() => {
                        Self::send_focus_change(&mut prev_workspace, workspace, &tx);
                    }
                    Ok(None) => {
                        error!("Unable to locate workspace");
                    }
                    Err(e) => error!("Failed to get workspace: {e:#}"),
                    _ => {}
                }
            });
        }

        {
            let tx = tx.clone();
            let lock = lock.clone();
            let active = active.clone();

            event_listener.add_workspace_moved_handler(move |event_data| {
                let _lock = lock!(lock);
                let workspace_type = event_data.name;

                let mut prev_workspace = lock!(active);
                debug!(
                    "Received workspace move: {:?} -> {workspace_type:?}",
                    prev_workspace.as_ref().map(|w| &w.name)
                );

                let workspace_name = get_workspace_name(workspace_type);
                let workspace = Self::get_workspace(&workspace_name, prev_workspace.as_ref());

                match workspace {
                    Ok(Some(workspace)) => {
                        tx.send_expect(WorkspaceUpdate::Move(workspace.clone()));
                        if !workspace.visibility.is_focused() {
                            Self::send_focus_change(&mut prev_workspace, workspace, &tx);
                        }
                    }
                    Ok(None) => {
                        error!("Unable to locate workspace");
                    }
                    Err(e) => error!("Failed to get workspace: {e:#}"),
                }
            });
        }

        {
            let tx = tx.clone();
            let lock = lock.clone();

            event_listener.add_workspace_renamed_handler(move |data| {
                let _lock = lock!(lock);
                debug!("Received workspace rename: {data:?}");

                tx.send_expect(WorkspaceUpdate::Rename {
                    id: data.id as i64,
                    name: data.name,
                });
            });
        }

        {
            let tx = tx.clone();
            let lock = lock.clone();

            event_listener.add_workspace_deleted_handler(move |data| {
                let _lock = lock!(lock);
                debug!("Received workspace destroy: {data:?}");
                tx.send_expect(WorkspaceUpdate::Remove(data.id as i64));
            });
        }

        {
            let tx = tx.clone();
            let lock = lock.clone();
            let active = active.clone();

            event_listener.add_urgent_state_changed_handler(move |address| {
                let _lock = lock!(lock);
                debug!("Received urgent state: {address:?}");

                let clients = match query_hyprland::<Vec<UrgentClient>>(b"j/clients") {
                    Ok(clients) => clients,
                    Err(err) => {
                        error!("Failed to get clients: {err}");
                        return;
                    }
                };
                let Some(client) = clients.into_iter().find(|client| client.address == address) else {
                    error!("Unable to locate client");
                    return;
                };

                let workspace_id = match client.workspace.id {
                    Some(id) => id,
                    None => match get_normalized_workspaces() {
                        Ok(workspaces) => {
                            let Some(workspace) = workspaces
                                .into_iter()
                                .find(|workspace| workspace.name == client.workspace.name)
                            else {
                                warn!(name = %client.workspace.name, "Unable to locate urgent workspace");
                                return;
                            };
                            workspace.id
                        }
                        Err(err) => {
                            error!("Failed to get workspace for urgent client: {err}");
                            return;
                        }
                    },
                };

                let id = i64::from(workspace_id);
                let is_focused = lock!(active).as_ref().is_some_and(|w| w.id == id);
                if is_focused {
                    debug!("Ignoring urgent state on focused workspace");
                    return;
                }

                tx.send_expect(WorkspaceUpdate::Urgent { id, urgent: true });
            });
        }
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

    /// Sends a `WorkspaceUpdate::Focus` event
    /// and updates the active workspace cache.
    #[cfg(feature = "workspaces+hyprland")]
    fn send_focus_change(
        prev_workspace: &mut Option<Workspace>,
        workspace: Workspace,
        tx: &Sender<WorkspaceUpdate>,
    ) {
        tx.send_expect(WorkspaceUpdate::Focus {
            old: prev_workspace.take(),
            new: workspace.clone(),
        });

        tx.send_expect(WorkspaceUpdate::Urgent {
            id: workspace.id,
            urgent: false,
        });

        prev_workspace.replace(workspace);
    }

    /// Gets a workspace by name from the server, given the active workspace if known.
    #[cfg(feature = "workspaces+hyprland")]
    fn get_workspace(
        name: &str,
        active: Option<&Workspace>,
    ) -> std::result::Result<Option<Workspace>, WorkspaceError> {
        let workspace = get_normalized_workspaces()?.into_iter().find_map(|w| {
            if w.name == name {
                let vis = Visibility::from((&w, active.map(|w| w.name.as_ref()), &|w| {
                    create_is_visible()(w)
                }));

                Some(Workspace::from((vis, w)))
            } else {
                None
            }
        });

        Ok(workspace)
    }

    /// Gets the active workspace from the server.
    fn get_active_workspace() -> Result<Workspace> {
        let w = HWorkspace::get_active().map(|w| Workspace::from((Visibility::focused(), w)))?;
        Ok(w)
    }
}

#[cfg(feature = "workspaces+hyprland")]
impl super::WorkspaceClient for Client {
    fn focus(&self, id: i64) {
        let res = if self.use_lua_dispatch {
            let arg = format!("{{workspace=\"{id}\"}}");
            Dispatch::call(DispatchType::Custom("hl.dsp.focus", &arg))
        } else {
            let identifier = WorkspaceIdentifierWithSpecial::Id(id as i32);
            Dispatch::call(DispatchType::Workspace(identifier))
        };

        if let Err(e) = res {
            error!("Couldn't focus workspace '{id}': {e:#}");
        }
    }

    fn subscribe(&self) -> Receiver<WorkspaceUpdate> {
        let rx = self.workspace.tx.subscribe();

        let active_id = HWorkspace::get_active().ok().map(|active| active.name);
        let is_visible = create_is_visible();

        match get_normalized_workspaces() {
            Ok(workspaces) => {
                let workspaces = workspaces
                    .into_iter()
                    .map(|w| {
                        let vis = Visibility::from((&w, active_id.as_deref(), &is_visible));
                        Workspace::from((vis, w))
                    })
                    .collect();

                self.workspace
                    .tx
                    .send_expect(WorkspaceUpdate::Init(workspaces));
            }
            Err(e) => {
                error!("Failed to get workspaces: {e:#}");
            }
        }

        rx
    }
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
fn detect_lua_config() -> bool {
    match get_hyprland_config_provider() {
        Ok(provider) => provider == "lua",
        Err(err) => {
            warn!("Failed to detect Hyprland config provider, assuming legacy: {err}");
            false
        }
    }
}

#[cfg(feature = "workspaces+hyprland")]
#[derive(Deserialize)]
struct HyprlandStatus {
    #[serde(rename = "configProvider")]
    config_provider: String,
}

#[cfg(feature = "workspaces+hyprland")]
fn get_hyprland_config_provider() -> std::result::Result<String, WorkspaceError> {
    let status = query_hyprland::<HyprlandStatus>(b"j/status")?;
    Ok(status.config_provider)
}

#[cfg(feature = "workspaces+hyprland")]
#[derive(Deserialize)]
struct UrgentClient {
    address: hyprland::shared::Address,
    workspace: ClientWorkspace,
}

#[cfg(feature = "workspaces+hyprland")]
#[derive(Deserialize)]
struct ClientWorkspace {
    id: Option<i32>,
    name: String,
}

#[cfg(feature = "workspaces+hyprland")]
fn query_hyprland<T: DeserializeOwned>(command: &[u8]) -> std::result::Result<T, WorkspaceError> {
    let runtime_dir = std::env::var("XDG_RUNTIME_DIR")
        .or_else(|_| std::env::var("UID").map(|uid| format!("/run/user/{uid}")))?;
    let instance = std::env::var("HYPRLAND_INSTANCE_SIGNATURE")?;
    let socket_path = format!("{runtime_dir}/hypr/{instance}/.socket.sock");

    let mut stream = UnixStream::connect(socket_path)?;
    stream.write_all(command)?;

    let mut response = String::new();
    stream.read_to_string(&mut response)?;

    Ok(serde_json::from_str(&response)?)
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
fn get_normalized_workspaces() -> std::result::Result<Vec<HWorkspace>, WorkspaceError> {
    let mut data = query_hyprland::<serde_json::Value>(b"j/workspaces")?;

    normalize_workspace_ids(&mut data)?;

    Ok(serde_json::from_value(data)?)
}

#[cfg(feature = "workspaces+hyprland")]
#[derive(Debug, Clone, Copy)]
enum WorkspaceEventKind {
    Create,
    Destroy,
    Focus,
    Move,
}

#[cfg(feature = "workspaces+hyprland")]
#[derive(Debug)]
struct WorkspaceEvent<'a> {
    kind: WorkspaceEventKind,
    selector: &'a str,
    name: &'a str,
}

#[cfg(feature = "workspaces+hyprland")]
fn parse_workspace_event(
    line: &str,
) -> std::result::Result<Option<WorkspaceEvent<'_>>, &'static str> {
    let line = line.trim_end_matches(['\r', '\n']);
    let (event, payload) = line.split_once(">>").ok_or("missing event separator")?;

    let kind = match event {
        "createworkspacev2" => WorkspaceEventKind::Create,
        "destroyworkspacev2" => WorkspaceEventKind::Destroy,
        "workspacev2" => WorkspaceEventKind::Focus,
        "moveworkspacev2" => WorkspaceEventKind::Move,
        _ => return Ok(None),
    };

    let (selector, remaining) = payload.split_once(',').ok_or("missing workspace name")?;
    if selector.is_empty() {
        return Err("missing workspace selector");
    }

    let name = if matches!(kind, WorkspaceEventKind::Move) {
        let (name, monitor) = remaining.split_once(',').ok_or("missing monitor")?;
        if monitor.is_empty() {
            return Err("missing monitor");
        }
        name
    } else {
        remaining
    };

    Ok(Some(WorkspaceEvent {
        kind,
        selector,
        name,
    }))
}

#[cfg(feature = "workspaces+hyprland")]
fn handle_workspace_event(
    event: WorkspaceEvent<'_>,
    cache: &mut HashMap<String, Workspace>,
    active: &mut Option<Workspace>,
    tx: &Sender<WorkspaceUpdate>,
    lookup: impl FnOnce(&str, &str) -> std::result::Result<Option<Workspace>, WorkspaceError>,
) -> std::result::Result<(), WorkspaceError> {
    if matches!(event.kind, WorkspaceEventKind::Destroy) {
        if let Some(workspace) = cache.remove(event.selector) {
            if active
                .as_ref()
                .is_some_and(|current| current.id == workspace.id)
            {
                *active = None;
            }
            tx.send_expect(WorkspaceUpdate::Remove(workspace.id));
        }
        return Ok(());
    }

    let Some(mut workspace) = lookup(event.selector, event.name)? else {
        warn!(
            selector = event.selector,
            "Workspace missing from IPC response"
        );
        return Ok(());
    };

    if matches!(event.kind, WorkspaceEventKind::Focus) {
        workspace.visibility = Visibility::focused();
    }

    cache.insert(event.selector.to_owned(), workspace.clone());

    match event.kind {
        WorkspaceEventKind::Create => tx.send_expect(WorkspaceUpdate::Add(workspace)),
        WorkspaceEventKind::Move => tx.send_expect(WorkspaceUpdate::Move(workspace)),
        WorkspaceEventKind::Focus => Client::send_focus_change(active, workspace, tx),
        WorkspaceEventKind::Destroy => unreachable!("destroy handled from cache"),
    }

    Ok(())
}

#[cfg(all(test, feature = "workspaces+hyprland"))]
mod tests {
    use super::{UrgentClient, WorkspaceError, normalize_workspace_ids};
    use serde_json::json;

    #[test]
    fn reads_clients_with_and_without_numeric_workspace_ids() {
        let clients: Vec<UrgentClient> = serde_json::from_value(json!([
            {"address": "0xabcd", "workspace": {"name": "special:term"}},
            {"address": "0x1234", "workspace": {"id": 3, "name": "3"}}
        ]))
        .expect("client lookup should accept workspaces without numeric IDs");

        assert_eq!(clients[0].address, hyprland::shared::Address::new("abcd"));
        assert_eq!(clients[0].workspace.id, None);
        assert_eq!(clients[0].workspace.name, "special:term");
        assert_eq!(clients[1].workspace.id, Some(3));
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

fn get_workspace_name(name: WorkspaceType) -> String {
    match name {
        WorkspaceType::Regular(name) => name,
        WorkspaceType::Special(name) => name.unwrap_or_default(),
    }
}

/// Creates a function which determines if a workspace is visible.
///
/// This function makes a Hyprland call that allocates so it should be cached when possible,
/// but it is only valid so long as workspaces do not change so it should not be stored long term
fn create_is_visible() -> impl Fn(&HWorkspace) -> bool {
    let monitors = hyprland::data::Monitors::get().map_or(Vec::new(), HyprDataVec::to_vec);

    move |w| monitors.iter().any(|m| m.active_workspace.id == w.id)
}

impl From<(Visibility, HWorkspace)> for Workspace {
    fn from((visibility, workspace): (Visibility, HWorkspace)) -> Self {
        Self {
            id: workspace.id as i64,
            index: workspace.id as i64,
            name: workspace.name,
            monitor: workspace.monitor,
            visibility,
        }
    }
}

impl<'a, 'f, F> From<(&'a HWorkspace, Option<&str>, F)> for Visibility
where
    F: FnOnce(&'f HWorkspace) -> bool,
    'a: 'f,
{
    fn from((workspace, active_name, is_visible): (&'a HWorkspace, Option<&str>, F)) -> Self {
        if Some(workspace.name.as_str()) == active_name {
            Self::focused()
        } else if is_visible(workspace) {
            Self::visible()
        } else {
            Self::Hidden
        }
    }
}
