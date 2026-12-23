use super::manager::WorkspaceManagerState;
use super::{State, Workspace, WorkspaceCapabilities};
use crate::{Ironbar, lock};
use std::sync::{Arc, Mutex};
use tracing::{error, warn};
use wayland_client::{Connection, Dispatch, Proxy, QueueHandle, WEnum};
use wayland_protocols::ext::workspace::v1::client::ext_workspace_handle_v1::{
    Event, ExtWorkspaceHandleV1,
};

#[derive(Debug, Clone)]
pub struct WorkspaceHandle {
    pub handle: ExtWorkspaceHandleV1,
    inner: Arc<Mutex<WorkspaceHandleDataInner>>,
}

impl PartialEq for WorkspaceHandle {
    fn eq(&self, other: &Self) -> bool {
        self.handle == other.handle
    }
}

impl WorkspaceHandle {
    pub fn new(handle: ExtWorkspaceHandleV1) -> Option<Self> {
        let inner = handle.data::<WorkspaceHandleData>()?.inner.clone();
        Some(Self { handle, inner })
    }

    pub fn id(&self) -> usize {
        lock!(self.inner).id
    }

    pub fn is_removed(&self) -> bool {
        lock!(self.inner).removed
    }

    pub fn activate(&self) {
        self.handle.activate();
    }

    pub fn workspace(&self, outputs: Vec<String>) -> Workspace {
        let inner = lock!(self.inner);
        Workspace {
            id: inner.id,
            name: inner.name.clone(),
            coordinates: inner.coordinates.clone(),
            outputs,
            state: inner.state,
            capabilities: inner.capabilities,
        }
    }
}

#[derive(Debug, Default)]
pub struct WorkspaceHandleData {
    pub inner: Arc<Mutex<WorkspaceHandleDataInner>>,
}

#[derive(Debug)]
pub struct WorkspaceHandleDataInner {
    id: usize,
    name: String,
    coordinates: Vec<u32>,
    state: State,
    capabilities: WorkspaceCapabilities,
    removed: bool,
}

impl Default for WorkspaceHandleDataInner {
    fn default() -> Self {
        Self {
            id: Ironbar::unique_id(),
            name: String::new(),
            coordinates: vec![],
            state: State::empty(),
            capabilities: WorkspaceCapabilities::empty(),
            removed: false,
        }
    }
}

impl<D> Dispatch<ExtWorkspaceHandleV1, WorkspaceHandleData, D> for WorkspaceManagerState
where
    D: Dispatch<ExtWorkspaceHandleV1, WorkspaceHandleData>,
{
    fn event(
        _state: &mut D,
        proxy: &ExtWorkspaceHandleV1,
        event: Event,
        data: &WorkspaceHandleData,
        _conn: &Connection,
        _qhandle: &QueueHandle<D>,
    ) {
        let mut inner = lock!(data.inner);

        match event {
            // ids are assigned locally since compositors do not guarantee unique ids
            Event::Id { .. } => {}
            Event::Name { name } => inner.name = name,
            Event::Coordinates { coordinates } => {
                // received as a `Vec<u8>` where every 4 bytes make up a `u32`
                inner.coordinates = coordinates
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .map(|b| u32::from_ne_bytes(*b))
                    .collect();
            }
            Event::State { state } => match state {
                WEnum::Value(state) => inner.state = state,
                WEnum::Unknown(value) => warn!("received unknown state: {value}"),
            },
            Event::Capabilities { capabilities } => match capabilities {
                WEnum::Value(capabilities) => inner.capabilities = capabilities,
                WEnum::Unknown(value) => warn!("received unknown capabilities: {value}"),
            },
            Event::Removed => {
                inner.removed = true;
                proxy.destroy();
            }
            _ => error!("received unimplemented event {event:?}"),
        }
    }
}
