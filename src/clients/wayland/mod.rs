mod macros;
mod wl_output;
mod wl_seat;

use crate::{arc_mut, lock, register_client, spawn, spawn_blocking};
use std::process::exit;
use std::sync::{Arc, Mutex};

use crate::channels::SyncSenderExt;
use calloop_channel::Event::Msg;
use ironbar_core::error::{ERR_CHANNEL_RECV, ExitCode};
use smithay_client_toolkit::output::OutputState;
use smithay_client_toolkit::reexports::calloop;
use smithay_client_toolkit::reexports::calloop::EventLoop;
use smithay_client_toolkit::reexports::calloop::channel as calloop_channel;
use smithay_client_toolkit::reexports::calloop_wayland_source::WaylandSource;
use smithay_client_toolkit::registry::{ProvidesRegistryState, RegistryState};
use smithay_client_toolkit::seat::SeatState;
use smithay_client_toolkit::{
    delegate_output, delegate_registry, delegate_seat, registry_handlers,
};
use thiserror::Error;
use tokio::sync::{broadcast, mpsc};
use tracing::{debug, error, trace};
use wayland_client::globals::{BindError, registry_queue_init};
use wayland_client::{Connection, QueueHandle};
pub use wl_output::{OutputEvent, OutputEventType};

cfg_select! {
    any(feature = "focused", feature = "launcher") => {
        mod wlr_foreign_toplevel;
        use crate::{delegate_foreign_toplevel_handle, delegate_foreign_toplevel_manager};
        use wlr_foreign_toplevel::manager::ToplevelManagerState;
        pub use wlr_foreign_toplevel::{ToplevelEvent, ToplevelHandle, ToplevelInfo};

    }
    _ => {}
}

cfg_select! {
    feature = "workspaces" => {
        mod ext_workspace;

        use crate::{delegate_workspace_group_handle, delegate_workspace_handle, delegate_workspace_manager};
        use ext_workspace::manager::WorkspaceManagerState;

        pub use ext_workspace::{Workspace, WorkspaceEvent};
        #[cfg(any(test, feature = "workspaces+sway"))]
        pub use ext_workspace::State as WorkspaceState;
        #[cfg(test)]
        pub use ext_workspace::WorkspaceCapabilities;
    }
    _ => {}
}

cfg_select! {
    feature = "clipboard" => {
        mod wlr_data_control;

        use crate::{delegate_data_control_device, delegate_data_control_device_manager, delegate_data_control_offer, delegate_data_control_source};
        use self::wlr_data_control::device::DataControlDevice;
        use self::wlr_data_control::manager::DataControlDeviceManagerState;
        use self::wlr_data_control::source::CopyPasteSource;
        use wayland_client::protocol::wl_seat::WlSeat;

        pub use wlr_data_control::{ClipboardItem, ClipboardValue};

        #[derive(Debug)]
        pub struct DataControlDeviceEntry {
            seat: WlSeat,
            device: DataControlDevice,
        }
    }
    _ => {}
}

#[derive(Debug)]
pub enum Event {
    Output(OutputEvent),
    #[cfg(any(feature = "focused", feature = "launcher"))]
    Toplevel(ToplevelEvent),
    #[cfg(feature = "clipboard")]
    Clipboard(ClipboardItem),
    #[cfg(feature = "workspaces")]
    Workspace(WorkspaceEvent),
}

#[derive(Debug)]
pub enum Request {
    Roundtrip,

    OutputInfoAll,

    #[cfg(any(feature = "focused", feature = "launcher"))]
    ToplevelInfoAll,
    #[cfg(feature = "launcher")]
    ToplevelFocus(usize),
    #[cfg(feature = "launcher")]
    ToplevelMinimize(usize),

    #[cfg(feature = "clipboard")]
    CopyToClipboard(ClipboardItem),
    #[cfg(feature = "clipboard")]
    ClipboardItem,

    #[cfg(feature = "workspaces")]
    WorkspacesAll,
    #[cfg(feature = "workspaces")]
    WorkspaceActivate(usize),
}

#[derive(Debug)]
pub enum Response {
    /// An empty success response
    Ok,

    OutputInfoAll(Vec<smithay_client_toolkit::output::OutputInfo>),

    #[cfg(any(feature = "focused", feature = "launcher"))]
    ToplevelInfoAll(Vec<ToplevelInfo>),

    #[cfg(feature = "clipboard")]
    ClipboardItem(Option<ClipboardItem>),

    #[cfg(feature = "workspaces")]
    WorkspacesAll(Option<Vec<Workspace>>),
}

#[derive(Debug)]
#[allow(dead_code)]
struct BroadcastChannel<T>(broadcast::Sender<T>, Arc<Mutex<broadcast::Receiver<T>>>);

impl<T> From<(broadcast::Sender<T>, broadcast::Receiver<T>)> for BroadcastChannel<T> {
    fn from(value: (broadcast::Sender<T>, broadcast::Receiver<T>)) -> Self {
        Self(value.0, arc_mut!(value.1))
    }
}

#[derive(Debug, Error)]
pub enum Error {
    #[error(
        "Failed to bind to '{name}' global (likely missing protocol support). Following modules will not work: {modules:?}\n{error}"
    )]
    UnsupportedProtocol {
        name: &'static str,
        modules: &'static [&'static str],
        error: BindError,
    },
    #[error("failed to dispatch pending wayland events: {0}")]
    Dispatch(#[from] calloop::Error),
}

#[derive(Debug)]
pub struct Client {
    tx: calloop_channel::Sender<Request>,
    rx: Arc<Mutex<std::sync::mpsc::Receiver<Response>>>,

    output_channel: BroadcastChannel<OutputEvent>,
    #[cfg(any(feature = "focused", feature = "launcher"))]
    toplevel_channel: BroadcastChannel<ToplevelEvent>,
    #[cfg(feature = "clipboard")]
    clipboard_channel: BroadcastChannel<ClipboardItem>,
    #[cfg(feature = "workspaces")]
    workspace_channel: BroadcastChannel<WorkspaceEvent>,
}

impl Client {
    pub(crate) fn new() -> Self {
        let (event_tx, mut event_rx) = mpsc::channel(32);

        let (request_tx, request_rx) = calloop_channel::channel();
        let (response_tx, response_rx) = std::sync::mpsc::channel();

        let output_channel = broadcast::channel(32);
        #[cfg(any(feature = "focused", feature = "launcher"))]
        let toplevel_channel = broadcast::channel(32);

        #[cfg(feature = "clipboard")]
        let clipboard_channel = broadcast::channel(32);

        #[cfg(feature = "workspaces")]
        let workspace_channel = broadcast::channel(32);

        spawn_blocking(move || {
            Environment::spawn(event_tx, request_rx, response_tx);
        });

        // listen to events
        {
            let output_tx = output_channel.0.clone();
            #[cfg(any(feature = "focused", feature = "launcher"))]
            let toplevel_tx = toplevel_channel.0.clone();

            #[cfg(feature = "clipboard")]
            let clipboard_tx = clipboard_channel.0.clone();

            #[cfg(feature = "workspaces")]
            let workspace_tx = workspace_channel.0.clone();

            spawn(async move {
                while let Some(event) = event_rx.recv().await {
                    match event {
                        Event::Output(event) => output_tx.send_expect(event),
                        #[cfg(any(feature = "focused", feature = "launcher"))]
                        Event::Toplevel(event) => toplevel_tx.send_expect(event),
                        #[cfg(feature = "clipboard")]
                        Event::Clipboard(item) => clipboard_tx.send_expect(item),
                        #[cfg(feature = "workspaces")]
                        Event::Workspace(event) => workspace_tx.send_expect(event),
                    }
                }
            });
        }

        Self {
            tx: request_tx,
            rx: arc_mut!(response_rx),

            output_channel: output_channel.into(),
            #[cfg(any(feature = "focused", feature = "launcher"))]
            toplevel_channel: toplevel_channel.into(),
            #[cfg(feature = "clipboard")]
            clipboard_channel: clipboard_channel.into(),
            #[cfg(feature = "workspaces")]
            workspace_channel: workspace_channel.into(),
        }
    }

    /// Sends a request to the environment event loop,
    /// and returns the response.
    fn send_request(&self, request: Request) -> Response {
        self.tx.send_expect(request);
        lock!(self.rx).recv().expect(ERR_CHANNEL_RECV)
    }

    /// Sends a round-trip request to the client,
    /// forcing it to send/receive any events in the queue.
    pub(crate) fn roundtrip(&self) -> Response {
        self.send_request(Request::Roundtrip)
    }
}

#[derive(Debug)]
pub struct Environment {
    registry_state: RegistryState,
    output_state: OutputState,
    seat_state: SeatState,

    queue_handle: QueueHandle<Self>,

    event_tx: mpsc::Sender<Event>,
    response_tx: std::sync::mpsc::Sender<Response>,

    // local state
    #[cfg(any(feature = "focused", feature = "launcher"))]
    handles: Vec<ToplevelHandle>,

    // -- clipboard --
    #[cfg(feature = "clipboard")]
    data_control_device_manager_state: Option<DataControlDeviceManagerState>,

    #[cfg(feature = "clipboard")]
    data_control_devices: Vec<DataControlDeviceEntry>,
    #[cfg(feature = "clipboard")]
    copy_paste_sources: Vec<CopyPasteSource>,

    // -- workspaces --
    #[cfg(feature = "workspaces")]
    workspace_manager_state: Option<WorkspaceManagerState>,

    // local state
    #[cfg(feature = "clipboard")]
    clipboard: Arc<Mutex<Option<ClipboardItem>>>,
}

delegate_registry!(Environment);

delegate_output!(Environment);
delegate_seat!(Environment);

cfg_select! {
    any(feature = "focused", feature = "launcher") => {
        delegate_foreign_toplevel_manager!(Environment);
        delegate_foreign_toplevel_handle!(Environment);
    }
    _ => {}
}

cfg_select! {
    feature = "clipboard" => {
        delegate_data_control_device_manager!(Environment);
        delegate_data_control_device!(Environment);
        delegate_data_control_offer!(Environment);
        delegate_data_control_source!(Environment);
    }
    _ => {}
}

cfg_select! {
    feature = "workspaces" => {
        delegate_workspace_manager!(Environment);
        delegate_workspace_group_handle!(Environment);
        delegate_workspace_handle!(Environment);
    }
    _ => {}
}

impl Environment {
    pub fn spawn(
        event_tx: mpsc::Sender<Event>,
        request_rx: calloop_channel::Channel<Request>,
        response_tx: std::sync::mpsc::Sender<Response>,
    ) {
        let conn = Connection::connect_to_env().expect("Failed to connect to Wayland compositor");
        let (globals, queue) =
            registry_queue_init(&conn).expect("Failed to retrieve Wayland globals");

        let qh = queue.handle();
        let mut event_loop = EventLoop::<Self>::try_new().expect("Failed to create new event loop");

        WaylandSource::new(conn, queue)
            .insert(event_loop.handle())
            .expect("Failed to insert Wayland event queue into event loop");

        let loop_handle = event_loop.handle();

        // Initialize the registry handling
        // so other parts of Smithay's client toolkit may bind globals.
        let registry_state = RegistryState::new(&globals);

        let output_state = OutputState::new(&globals, &qh);
        let seat_state = SeatState::new(&globals, &qh);
        #[cfg(any(feature = "focused", feature = "launcher"))]
        if let Err(error) = ToplevelManagerState::bind(&globals, &qh) {
            error!(
                "{}",
                Error::UnsupportedProtocol {
                    error,
                    name: "wlr_foreign_toplevel_manager",
                    modules: &["launcher", "focused"]
                }
            );
        }

        #[cfg(feature = "clipboard")]
        let data_control_device_manager_state =
            match DataControlDeviceManagerState::bind(&globals, &qh) {
                Ok(state) => Some(state),
                Err(error) => {
                    error!(
                        "{}",
                        Error::UnsupportedProtocol {
                            error,
                            name: "wlr_data_control_device",
                            modules: &["clipboard"]
                        }
                    );
                    None
                }
            };

        #[cfg(feature = "workspaces")]
        let workspace_manager_state = match WorkspaceManagerState::bind(&globals, &qh) {
            Ok(state) => Some(state),
            Err(error) => {
                error!(
                    "{}",
                    Error::UnsupportedProtocol {
                        error,
                        name: "ext_workspace",
                        modules: &["workspaces"]
                    }
                );
                None
            }
        };

        let mut env = Self {
            registry_state,
            output_state,
            seat_state,
            #[cfg(feature = "clipboard")]
            data_control_device_manager_state,
            #[cfg(feature = "workspaces")]
            workspace_manager_state,
            queue_handle: qh,
            event_tx,
            response_tx,
            #[cfg(any(feature = "focused", feature = "launcher"))]
            handles: vec![],

            #[cfg(feature = "clipboard")]
            data_control_devices: vec![],
            #[cfg(feature = "clipboard")]
            copy_paste_sources: vec![],
            #[cfg(feature = "clipboard")]
            clipboard: arc_mut!(None),
        };

        loop_handle
            .insert_source(request_rx, Self::on_request)
            .expect("to be able to insert source");

        loop {
            trace!("Dispatching event loop");
            if let Err(err) = event_loop.dispatch(None, &mut env) {
                error!("{}", Error::Dispatch(err));
                exit(ExitCode::WaylandDispatchError as i32)
            }
        }
    }

    /// Processes a request from the client
    /// and sends the response.
    fn on_request(event: calloop_channel::Event<Request>, _metadata: &mut (), env: &mut Self) {
        trace!("Request: {event:?}");

        match event {
            Msg(Request::Roundtrip) => {
                debug!("received roundtrip request");
                env.response_tx.send_expect(Response::Ok);
            }
            Msg(Request::OutputInfoAll) => {
                let infos = env.output_info_all();
                env.response_tx.send_expect(Response::OutputInfoAll(infos));
            }
            #[cfg(any(feature = "focused", feature = "launcher"))]
            Msg(Request::ToplevelInfoAll) => {
                let infos = env
                    .handles
                    .iter()
                    .filter_map(ToplevelHandle::info)
                    .collect();

                env.response_tx
                    .send_expect(Response::ToplevelInfoAll(infos));
            }
            #[cfg(feature = "launcher")]
            Msg(Request::ToplevelFocus(id)) => {
                let handle = env
                    .handles
                    .iter()
                    .find(|handle| handle.info().is_some_and(|info| info.id == id));

                if let Some(handle) = handle {
                    let seat = env.default_seat();
                    handle.focus(&seat);
                }

                env.response_tx.send_expect(Response::Ok);
            }
            #[cfg(feature = "launcher")]
            Msg(Request::ToplevelMinimize(id)) => {
                let handle = env
                    .handles
                    .iter()
                    .find(|handle| handle.info().is_some_and(|info| info.id == id));

                if let Some(handle) = handle {
                    handle.minimize();
                }

                env.response_tx.send_expect(Response::Ok);
            }
            #[cfg(feature = "clipboard")]
            Msg(Request::CopyToClipboard(item)) => {
                env.copy_to_clipboard(item);
                env.response_tx.send_expect(Response::Ok);
            }
            #[cfg(feature = "clipboard")]
            Msg(Request::ClipboardItem) => {
                let item = lock!(env.clipboard).clone();
                env.response_tx.send_expect(Response::ClipboardItem(item));
            }
            #[cfg(feature = "workspaces")]
            Msg(Request::WorkspacesAll) => {
                let workspaces = env
                    .workspace_manager_state
                    .as_ref()
                    .map(|manager| manager.workspaces().to_vec());

                env.response_tx
                    .send_expect(Response::WorkspacesAll(workspaces));
            }
            #[cfg(feature = "workspaces")]
            Msg(Request::WorkspaceActivate(id)) => {
                if let Some(manager) = &env.workspace_manager_state {
                    manager.activate(id);
                }
                env.response_tx.send_expect(Response::Ok);
            }
            calloop_channel::Event::Closed => error!("request channel unexpectedly closed"),
        }
    }
}

impl ProvidesRegistryState for Environment {
    fn registry(&mut self) -> &mut RegistryState {
        &mut self.registry_state
    }
    registry_handlers![OutputState, SeatState];
}

register_client!(Client, wayland);
