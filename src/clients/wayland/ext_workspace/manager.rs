use super::diff::diff;
use super::group_handle::{WorkspaceGroupHandle, WorkspaceGroupHandleData};
use super::handle::{WorkspaceHandle, WorkspaceHandleData};
use super::{State, Workspace, WorkspaceCapabilities, WorkspaceEvent};
use smithay_client_toolkit::error::GlobalError;
use smithay_client_toolkit::globals::{GlobalData, ProvidesBoundGlobal};
use tracing::{debug, error, warn};
use wayland_client::globals::{BindError, GlobalList};
use wayland_client::protocol::wl_output::WlOutput;
use wayland_client::{Connection, Dispatch, QueueHandle, event_created_child};
use wayland_protocols::ext::workspace::v1::client::{
    ext_workspace_group_handle_v1::ExtWorkspaceGroupHandleV1,
    ext_workspace_handle_v1::ExtWorkspaceHandleV1,
    ext_workspace_manager_v1::{Event, ExtWorkspaceManagerV1},
};

#[derive(Debug)]
pub struct WorkspaceManagerState {
    manager: ExtWorkspaceManagerV1,
    groups: Vec<WorkspaceGroupHandle>,
    workspaces: Vec<WorkspaceHandle>,
    /// Workspaces as of the last `done` event.
    snapshot: Vec<Workspace>,
}

impl WorkspaceManagerState {
    pub fn bind<State>(globals: &GlobalList, qh: &QueueHandle<State>) -> Result<Self, BindError>
    where
        State: Dispatch<ExtWorkspaceManagerV1, GlobalData, State> + 'static,
    {
        let manager = globals.bind(qh, 1..=1, GlobalData)?;
        debug!("Bound to ExtWorkspaceManagerV1 global");

        Ok(Self {
            manager,
            groups: vec![],
            workspaces: vec![],
            snapshot: vec![],
        })
    }

    pub fn workspaces(&self) -> &[Workspace] {
        &self.snapshot
    }

    /// Requests the compositor activates the workspace.
    pub fn activate(&self, id: usize) {
        let Some(workspace) = self.snapshot.iter().find(|w| w.id == id) else {
            warn!("cannot activate unknown workspace {id}");
            return;
        };

        // eg Hyprland does not allow activating the already-active workspace
        if !workspace
            .capabilities
            .contains(WorkspaceCapabilities::Activate)
        {
            debug!("workspace {id} cannot be activated");
            return;
        }

        if let Some(handle) = self.workspaces.iter().find(|w| w.id() == id) {
            handle.activate();
            self.manager.commit();
        }
    }

    /// Applies the pending changes received since the last `done`,
    /// returning the resulting events.
    pub fn apply(
        &mut self,
        output_name: impl Fn(&WlOutput) -> Option<String>,
    ) -> Vec<WorkspaceEvent> {
        self.groups.retain(|g| !g.is_removed());
        self.workspaces.retain(|w| !w.is_removed());

        let next = self
            .workspaces
            .iter()
            .map(|handle| {
                let outputs = self
                    .groups
                    .iter()
                    .find(|g| g.contains(&handle.handle))
                    .map(|g| g.outputs().iter().filter_map(&output_name).collect())
                    .unwrap_or_default();

                handle.workspace(outputs)
            })
            .filter(|w| !w.state.contains(State::Hidden))
            .collect::<Vec<_>>();

        let events = diff(&self.snapshot, &next);
        self.snapshot = next;
        events
    }
}

pub trait WorkspaceManagerHandler: Sized {
    fn workspace_manager_state(&mut self) -> Option<&mut WorkspaceManagerState>;

    /// Indicates the compositor has finished sending a batch of changes.
    fn done(&mut self, conn: &Connection, qh: &QueueHandle<Self>);
}

impl ProvidesBoundGlobal<ExtWorkspaceManagerV1, 1> for WorkspaceManagerState {
    fn bound_global(&self) -> Result<ExtWorkspaceManagerV1, GlobalError> {
        Ok(self.manager.clone())
    }
}

impl<D> Dispatch<ExtWorkspaceManagerV1, GlobalData, D> for WorkspaceManagerState
where
    D: Dispatch<ExtWorkspaceManagerV1, GlobalData>
        + Dispatch<ExtWorkspaceGroupHandleV1, WorkspaceGroupHandleData>
        + Dispatch<ExtWorkspaceHandleV1, WorkspaceHandleData>
        + WorkspaceManagerHandler
        + 'static,
{
    event_created_child!(D, ExtWorkspaceManagerV1, [
        0 => (ExtWorkspaceGroupHandleV1, WorkspaceGroupHandleData::default()),
        1 => (ExtWorkspaceHandleV1, WorkspaceHandleData::default())
    ]);

    fn event(
        state: &mut D,
        _proxy: &ExtWorkspaceManagerV1,
        event: Event,
        _data: &GlobalData,
        conn: &Connection,
        qhandle: &QueueHandle<D>,
    ) {
        match event {
            Event::WorkspaceGroup { workspace_group } => {
                if let (Some(manager), Some(group)) = (
                    state.workspace_manager_state(),
                    WorkspaceGroupHandle::new(workspace_group),
                ) {
                    manager.groups.push(group);
                }
            }
            Event::Workspace { workspace } => {
                if let (Some(manager), Some(workspace)) = (
                    state.workspace_manager_state(),
                    WorkspaceHandle::new(workspace),
                ) {
                    manager.workspaces.push(workspace);
                }
            }
            Event::Done => state.done(conn, qhandle),
            Event::Finished => {
                warn!("workspace manager finished, workspaces will no longer update")
            }
            _ => error!("received unimplemented event {event:?}"),
        }
    }
}
