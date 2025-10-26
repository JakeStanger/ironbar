use super::manager::WorkspaceManagerState;
use crate::lock;
use std::sync::{Arc, Mutex};
use tracing::error;
use wayland_client::protocol::wl_output::WlOutput;
use wayland_client::{Connection, Dispatch, Proxy, QueueHandle};
use wayland_protocols::ext::workspace::v1::client::{
    ext_workspace_group_handle_v1::{Event, ExtWorkspaceGroupHandleV1},
    ext_workspace_handle_v1::ExtWorkspaceHandleV1,
};

#[derive(Debug, Clone)]
pub struct WorkspaceGroupHandle {
    pub handle: ExtWorkspaceGroupHandleV1,
    inner: Arc<Mutex<WorkspaceGroupHandleDataInner>>,
}

impl PartialEq for WorkspaceGroupHandle {
    fn eq(&self, other: &Self) -> bool {
        self.handle == other.handle
    }
}

impl WorkspaceGroupHandle {
    pub fn new(handle: ExtWorkspaceGroupHandleV1) -> Option<Self> {
        let inner = handle.data::<WorkspaceGroupHandleData>()?.inner.clone();
        Some(Self { handle, inner })
    }

    pub fn is_removed(&self) -> bool {
        lock!(self.inner).removed
    }

    pub fn contains(&self, workspace: &ExtWorkspaceHandleV1) -> bool {
        lock!(self.inner).workspaces.contains(workspace)
    }

    pub fn outputs(&self) -> Vec<WlOutput> {
        lock!(self.inner).outputs.clone()
    }
}

#[derive(Debug, Default)]
pub struct WorkspaceGroupHandleData {
    pub inner: Arc<Mutex<WorkspaceGroupHandleDataInner>>,
}

#[derive(Debug, Default)]
pub struct WorkspaceGroupHandleDataInner {
    outputs: Vec<WlOutput>,
    workspaces: Vec<ExtWorkspaceHandleV1>,
    removed: bool,
}

impl<D> Dispatch<ExtWorkspaceGroupHandleV1, WorkspaceGroupHandleData, D> for WorkspaceManagerState
where
    D: Dispatch<ExtWorkspaceGroupHandleV1, WorkspaceGroupHandleData> + 'static,
{
    fn event(
        _state: &mut D,
        proxy: &ExtWorkspaceGroupHandleV1,
        event: Event,
        data: &WorkspaceGroupHandleData,
        _conn: &Connection,
        _qhandle: &QueueHandle<D>,
    ) {
        let mut inner = lock!(data.inner);

        match event {
            // creating/removing workspaces is not supported
            Event::Capabilities { .. } => {}
            Event::OutputEnter { output } => inner.outputs.push(output),
            Event::OutputLeave { output } => inner.outputs.retain(|o| o != &output),
            Event::WorkspaceEnter { workspace } => inner.workspaces.push(workspace),
            Event::WorkspaceLeave { workspace } => inner.workspaces.retain(|w| w != &workspace),
            Event::Removed => {
                inner.removed = true;
                proxy.destroy();
            }
            _ => error!("received unimplemented event {event:?}"),
        }
    }
}
