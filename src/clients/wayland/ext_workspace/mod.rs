use super::{Client, Environment, Event, Request, Response};
use crate::channels::AsyncSenderExt;
use manager::{WorkspaceManagerHandler, WorkspaceManagerState};
use tokio::sync::broadcast;
use tracing::trace;
use wayland_client::{Connection, QueueHandle};

pub use wayland_protocols::ext::workspace::v1::client::ext_workspace_handle_v1::{
    State, WorkspaceCapabilities,
};

mod diff;
pub mod group_handle;
pub mod handle;
pub mod manager;

#[derive(Debug, Clone, PartialEq)]
pub struct Workspace {
    pub id: usize,
    pub name: String,
    pub coordinates: Vec<u32>,
    pub outputs: Vec<String>,
    pub state: State,
    pub capabilities: WorkspaceCapabilities,
}

impl Workspace {
    pub fn is_active(&self) -> bool {
        self.state.contains(State::Active)
    }

    pub fn is_urgent(&self) -> bool {
        self.state.contains(State::Urgent)
    }
}

#[derive(Debug, Clone)]
pub enum WorkspaceEvent {
    Added(Workspace),
    Removed(usize),
    Updated(Workspace),
}

impl Client {
    /// Gets all workspaces, excluding those hidden by the compositor.
    /// Returns `None` if the compositor does not support ext-workspace.
    pub fn workspaces_all(&self) -> Option<Vec<Workspace>> {
        match self.send_request(Request::WorkspacesAll) {
            Response::WorkspacesAll(workspaces) => workspaces,
            _ => unreachable!(),
        }
    }

    /// Requests the compositor activates the workspace with the provided ID.
    pub fn workspace_activate(&self, id: usize) {
        match self.send_request(Request::WorkspaceActivate(id)) {
            Response::Ok => (),
            _ => unreachable!(),
        }
    }

    /// Subscribes to workspace events.
    pub fn subscribe_workspaces(&self) -> broadcast::Receiver<WorkspaceEvent> {
        self.workspace_channel.0.subscribe()
    }
}

impl WorkspaceManagerHandler for Environment {
    fn workspace_manager_state(&mut self) -> Option<&mut WorkspaceManagerState> {
        self.workspace_manager_state.as_mut()
    }

    fn done(&mut self, _conn: &Connection, _qh: &QueueHandle<Self>) {
        let Some(manager) = self.workspace_manager_state.as_mut() else {
            return;
        };

        let output_state = &self.output_state;
        let events = manager.apply(|output| output_state.info(output).and_then(|info| info.name));

        for event in events {
            trace!("{event:?}");
            self.event_tx.send_spawn(Event::Workspace(event));
        }
    }
}
