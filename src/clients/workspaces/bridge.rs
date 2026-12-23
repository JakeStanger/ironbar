use super::{Event, State, Visibility, Workspace};
use crate::clients::compositor::{WorkspaceKey, WorkspaceState, WorkspaceUpdate};
use crate::clients::wayland::{self, WorkspaceEvent};
use std::collections::HashMap;

/// Combines ext-workspace state with compositor IPC
/// into module-facing workspaces.
#[derive(Debug, Default)]
pub struct Bridge {
    workspaces: Vec<wayland::Workspace>,
    /// Focused workspace as last reported over IPC.
    /// Use IPC key as event ordering is not guaranteed, and names are unstable.
    focus: Option<WorkspaceKey>,
    indices: HashMap<usize, i64>,
    /// Indices received over IPC that do not match a workspace yet.
    pending_indices: HashMap<WorkspaceKey, i64>,
}

impl Bridge {
    pub fn new(workspaces: Vec<wayland::Workspace>, ipc: Option<WorkspaceState>) -> Self {
        let ipc = ipc.unwrap_or_default();

        let mut bridge = Self {
            focus: ipc.focused,
            pending_indices: ipc.indices.into_iter().collect(),
            ..Self::default()
        };

        for workspace in &workspaces {
            bridge.apply_index(workspace);
        }
        bridge.workspaces = workspaces;

        // sway may have left a stale `active` before startup
        #[cfg(feature = "workspaces+sway")]
        if let Some(id) = bridge.focused() {
            bridge.claim_output(id);
        }

        bridge
    }

    pub fn state(&self) -> State {
        State {
            workspaces: self.workspaces.iter().map(|w| self.workspace(w)).collect(),
        }
    }

    pub fn on_wayland_event(&mut self, event: WorkspaceEvent) -> Vec<Event> {
        let focused = self.focused();

        let mut events = match event {
            WorkspaceEvent::Added(workspace) => {
                let id = workspace.id;
                self.apply_index(&workspace);

                // may already be known if added between subscribing and fetching initial state
                self.workspaces.retain(|w| w.id != id);
                self.workspaces.push(workspace);

                self.get(id).map(Event::Add).into_iter().collect()
            }
            WorkspaceEvent::Removed(id) => {
                self.workspaces.retain(|w| w.id != id);
                self.indices.remove(&id);
                vec![Event::Remove(id)]
            }
            WorkspaceEvent::Updated(workspace) => {
                let id = workspace.id;
                let Some(position) = self.workspaces.iter().position(|w| w.id == id) else {
                    return vec![];
                };

                self.apply_index(&workspace);
                self.workspaces[position] = workspace;

                self.update_event(id).into_iter().collect()
            }
        };

        events.extend(self.refocus(focused));
        events
    }

    pub fn on_ipc_event(&mut self, event: WorkspaceUpdate) -> Vec<Event> {
        match event {
            WorkspaceUpdate::Focused(key) => {
                let focused = self.focused();
                self.focus = Some(key);
                self.refocus(focused)
            }
            WorkspaceUpdate::Index(key, index) => {
                let Some(id) = self.workspace_id(&key) else {
                    self.pending_indices.insert(key, index);
                    return vec![];
                };

                if self.indices.insert(id, index) == Some(index) {
                    return vec![];
                }

                self.update_event(id).into_iter().collect()
            }
        }
    }

    /// Moves a pending index hint onto the workspace if it now matches.
    fn apply_index(&mut self, workspace: &wayland::Workspace) {
        if let Some(index) = key_of(workspace).and_then(|key| self.pending_indices.remove(&key)) {
            self.indices.insert(workspace.id, index);
        }
    }

    fn focused(&self) -> Option<usize> {
        self.workspace_id(self.focus.as_ref()?)
    }

    fn workspace_id(&self, key: &WorkspaceKey) -> Option<usize> {
        self.workspaces
            .iter()
            .find(|w| key_of(w).as_ref() == Some(key))
            .map(|w| w.id)
    }

    /// Sends updates for the previously and newly focused workspaces,
    /// if focus changed.
    fn refocus(&mut self, before: Option<usize>) -> Vec<Event> {
        let after = self.focused();
        if after == before {
            return vec![];
        }

        let mut events = vec![];

        #[cfg(feature = "workspaces+sway")]
        if let Some(id) = after {
            events.extend(self.claim_output(id));
        }

        events.extend(before.and_then(|id| self.update_event(id)));
        events.extend(after.and_then(|id| self.update_event(id)));
        events
    }

    /// Clears `active` from the other workspaces on the output of workspace `id`.
    // sway (1.12) does not clear `active` on the workspace displaced by a move onto its output.
    // harmless elsewhere, as all IPC-backed compositors show one workspace per output
    #[cfg(feature = "workspaces+sway")]
    fn claim_output(&mut self, id: usize) -> Vec<Event> {
        let Some(output) = self
            .workspaces
            .iter()
            .find(|w| w.id == id)
            .and_then(|w| w.outputs.first().cloned())
        else {
            return vec![];
        };

        let displaced = self
            .workspaces
            .iter_mut()
            .filter(|w| w.id != id && w.is_active() && w.outputs.first() == Some(&output))
            .map(|w| {
                w.state.remove(wayland::WorkspaceState::Active);
                w.id
            })
            .collect::<Vec<_>>();

        displaced
            .into_iter()
            .filter_map(|id| self.update_event(id))
            .collect()
    }

    fn update_event(&self, id: usize) -> Option<Event> {
        self.get(id).map(Event::Update)
    }

    fn get(&self, id: usize) -> Option<Workspace> {
        let workspace = self.workspaces.iter().find(|w| w.id == id)?;
        Some(self.workspace(workspace))
    }

    fn visibility(&self, workspace: &wayland::Workspace) -> Visibility {
        if self.focused() == Some(workspace.id) {
            Visibility::focused()
        } else if workspace.is_active() {
            Visibility::visible()
        } else {
            Visibility::Hidden
        }
    }

    fn workspace(&self, workspace: &wayland::Workspace) -> Workspace {
        // hints are only sent where coordinates are missing or unreliable (eg Hyprland)
        let index = self
            .indices
            .get(&workspace.id)
            .copied()
            .or_else(|| workspace.coordinates.last().map(|&c| i64::from(c)))
            // ids increase as workspaces are added
            .unwrap_or_else(|| i64::try_from(workspace.id).unwrap_or(i64::MAX));

        Workspace {
            id: workspace.id,
            index,
            name: workspace.name.clone(),
            monitors: workspace.outputs.clone(),
            visibility: self.visibility(workspace),
            urgent: workspace.is_urgent(),
        }
    }
}

fn key_of(workspace: &wayland::Workspace) -> Option<WorkspaceKey> {
    Some(WorkspaceKey::new(
        workspace.outputs.first()?,
        &workspace.name,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clients::wayland::WorkspaceCapabilities;

    fn workspace(id: usize, name: &str, output: &str, active: bool) -> wayland::Workspace {
        wayland::Workspace {
            id,
            name: name.to_string(),
            coordinates: vec![],
            outputs: vec![output.to_string()],
            state: if active {
                wayland::WorkspaceState::Active
            } else {
                wayland::WorkspaceState::empty()
            },
            capabilities: WorkspaceCapabilities::empty(),
        }
    }

    fn key(output: &str, name: &str) -> WorkspaceKey {
        WorkspaceKey::new(output, name)
    }

    fn visibility(bridge: &Bridge, id: usize) -> Visibility {
        bridge.get(id).expect("workspace to exist").visibility
    }

    #[test]
    fn without_ipc_active_is_visible() {
        let bridge = Bridge::new(
            vec![workspace(1, "1", "A", true), workspace(2, "2", "A", true)],
            None,
        );

        assert_eq!(visibility(&bridge, 1), Visibility::visible());
        assert_eq!(visibility(&bridge, 2), Visibility::visible());
    }

    #[test]
    fn focus_received_before_workspace() {
        let state = WorkspaceState {
            focused: Some(key("A", "2")),
            ..WorkspaceState::default()
        };
        let mut bridge = Bridge::new(vec![workspace(1, "1", "A", true)], Some(state));

        bridge.on_wayland_event(WorkspaceEvent::Added(workspace(2, "2", "A", false)));

        assert_eq!(visibility(&bridge, 2), Visibility::focused());
    }

    #[test]
    fn focus_follows_key_on_swap() {
        let state = WorkspaceState {
            focused: Some(key("A", "2")),
            ..WorkspaceState::default()
        };
        let mut bridge = Bridge::new(
            vec![workspace(1, "1", "A", false), workspace(2, "2", "A", true)],
            Some(state),
        );

        // focus arrives before the swap
        bridge.on_ipc_event(WorkspaceUpdate::Focused(key("A", "1")));
        bridge.on_wayland_event(WorkspaceEvent::Updated(workspace(2, "1", "A", true)));
        bridge.on_wayland_event(WorkspaceEvent::Updated(workspace(1, "2", "A", false)));

        assert_eq!(visibility(&bridge, 1), Visibility::Hidden);
        assert_eq!(visibility(&bridge, 2), Visibility::focused());
    }

    #[test]
    fn index_kept_on_rename() {
        let state = WorkspaceState {
            indices: vec![(key("A", "3"), 3)],
            ..WorkspaceState::default()
        };
        let mut bridge = Bridge::new(vec![workspace(1, "3", "A", true)], Some(state));

        bridge.on_wayland_event(WorkspaceEvent::Updated(workspace(1, "3: chat", "A", true)));

        assert_eq!(bridge.get(1).expect("workspace to exist").index, 3);
    }

    #[test]
    #[cfg(feature = "workspaces+sway")]
    fn displaced_workspace_stays_hidden() {
        let state = WorkspaceState {
            focused: Some(key("A", "1")),
            ..WorkspaceState::default()
        };
        let mut bridge = Bridge::new(
            vec![workspace(1, "1", "A", true), workspace(2, "2", "B", true)],
            Some(state),
        );

        // workspace 1 moves onto B, where sway leaves 2 active
        bridge.on_wayland_event(WorkspaceEvent::Updated(workspace(1, "1", "B", true)));
        bridge.on_ipc_event(WorkspaceUpdate::Focused(key("B", "1")));
        bridge.on_ipc_event(WorkspaceUpdate::Focused(key("A", "3")));

        assert_eq!(visibility(&bridge, 1), Visibility::visible());
        assert_eq!(visibility(&bridge, 2), Visibility::Hidden);
    }
}
