mod bridge;

use super::Client as _;
use super::compositor::{WorkspaceClient, WorkspaceUpdate};
use super::wayland;
use crate::channels::{BroadcastChannel, SyncSenderExt};
use crate::{arc_mut, lock, register_fallible_client, spawn};
use bridge::Bridge;
use std::sync::{Arc, Mutex};
use thiserror::Error;
use tokio::sync::broadcast;
use tokio::sync::broadcast::error::RecvError;
use tokio::task::JoinHandle;
use tracing::{error, trace, warn};

#[derive(Debug, Clone, PartialEq)]
pub struct Workspace {
    pub id: usize,
    /// Position used for `sort = index`.
    pub index: i64,
    pub name: String,
    /// Names of the outputs the workspace is shown on.
    /// Usually one, but some compositors share workspaces across outputs (eg labwc).
    pub monitors: Vec<String>,
    pub visibility: Visibility,
    pub urgent: bool,
}

#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub enum Visibility {
    Visible { focused: bool },
    Hidden,
}

impl Visibility {
    pub fn visible() -> Self {
        Self::Visible { focused: false }
    }

    pub fn focused() -> Self {
        Self::Visible { focused: true }
    }
}

#[derive(Debug, Clone)]
pub enum Event {
    Add(Workspace),
    Remove(usize),
    /// Something about the workspace changed.
    Update(Workspace),
}

#[derive(Debug, Clone)]
pub struct State {
    /// All workspaces, in the order they were added.
    pub workspaces: Vec<Workspace>,
}

#[derive(Debug, Error)]
pub enum Error {
    #[error("compositor does not support the ext-workspace protocol")]
    Unsupported,
}

/// Workspaces client singleton,
/// combining ext-workspace with compositor IPC where available.
#[derive(Debug)]
pub struct Client {
    channel: BroadcastChannel<Event>,
    wayland: Arc<wayland::Client>,
    ipc: Option<Arc<dyn WorkspaceClient>>,
    inner: Inner,
}

#[derive(Debug)]
enum Inner {
    Stopped,
    Started {
        bridge: Arc<Mutex<Bridge>>,
        handle: JoinHandle<()>,
    },
}

impl Client {
    pub(super) fn new(
        wayland: Arc<wayland::Client>,
        ipc: Option<Arc<dyn WorkspaceClient>>,
    ) -> Self {
        Self {
            channel: BroadcastChannel::new(32),
            wayland,
            ipc,
            inner: Inner::Stopped,
        }
    }

    /// Requests the compositor activates the workspace with the provided ID.
    pub fn focus(&self, id: usize) -> super::Result<(), Error> {
        if !self.is_started() {
            return Err(super::Error::InvalidState);
        }

        self.wayland.workspace_activate(id);
        Ok(())
    }
}

impl super::Client for Client {
    type State = State;
    type Event = Event;
    type Error = Error;

    fn is_started(&self) -> bool {
        matches!(self.inner, Inner::Started { .. })
    }

    async fn start(self) -> Result<Self, Self::Error> {
        if self.is_started() {
            return Ok(self);
        }

        // subscribe before getting the current state to avoid missing any in-between
        let wayland_rx = self.wayland.subscribe_workspaces();
        let ipc_rx = self.ipc.as_ref().map(|ipc| ipc.subscribe());

        let workspaces = self.wayland.workspaces_all().ok_or(Error::Unsupported)?;

        if self.ipc.is_none() {
            warn!("no IPC client for this compositor, so workspaces cannot show as focused");
        }

        let bridge = arc_mut!(Bridge::new(
            workspaces,
            self.ipc.as_ref().map(|ipc| ipc.state())
        ));

        let handle = spawn(run(
            bridge.clone(),
            wayland_rx,
            ipc_rx,
            self.channel.clone(),
        ));

        Ok(Self {
            inner: Inner::Started { bridge, handle },
            ..self
        })
    }

    async fn stop(self) -> Result<Self, Self::Error> {
        if let Inner::Started { handle, .. } = &self.inner {
            handle.abort();
        }

        Ok(Self {
            inner: Inner::Stopped,
            ..self
        })
    }

    async fn state(&self) -> super::Result<Self::State, Self::Error> {
        let Inner::Started { bridge, .. } = &self.inner else {
            return Err(super::Error::InvalidState);
        };

        Ok(lock!(bridge).state())
    }

    fn subscribe(&self) -> broadcast::Receiver<Self::Event> {
        self.channel.subscribe()
    }
}

/// Passes events from `ext-workspace` and IPC to the bridge
/// until either channel closes.
async fn run(
    bridge: Arc<Mutex<Bridge>>,
    mut wayland_rx: broadcast::Receiver<wayland::WorkspaceEvent>,
    mut ipc_rx: Option<broadcast::Receiver<WorkspaceUpdate>>,
    tx: broadcast::Sender<Event>,
) {
    loop {
        let events = tokio::select! {
            event = wayland_rx.recv() => match event {
                Ok(event) => lock!(bridge).on_wayland_event(event),
                Err(RecvError::Lagged(count)) => {
                    warn!("workspaces client lagged behind wayland by {count} events");
                    continue;
                }
                Err(RecvError::Closed) => {
                    error!("wayland workspace channel unexpectedly closed");
                    break;
                }
            },
            // `ipc_rx` will be `None` for unsupported compositors
            Some(event) = async { Some(ipc_rx.as_mut()?.recv().await) } => match event {
                Ok(event) => lock!(bridge).on_ipc_event(event),
                Err(RecvError::Lagged(count)) => {
                    warn!("workspaces client lagged behind IPC by {count} events");
                    continue;
                }
                Err(RecvError::Closed) => {
                    error!("workspace IPC channel unexpectedly closed");
                    break;
                }
            },
        };

        for event in events {
            trace!("{event:?}");
            tx.send_expect(event);
        }
    }
}

register_fallible_client!(Client, workspaces);
