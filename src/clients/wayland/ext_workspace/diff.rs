use super::{Workspace, WorkspaceEvent};

/// Compares the previous workspace state to the incoming one
/// and computes the events needed to move from `prev` to `next`.
pub fn diff(prev: &[Workspace], next: &[Workspace]) -> Vec<WorkspaceEvent> {
    // handle removals first
    // to avoid duplicates when a workspace is replaced (eg niri unsetting a name)
    let removed = prev
        .iter()
        .filter(|old| !next.iter().any(|new| new.id == old.id))
        .map(|old| WorkspaceEvent::Removed(old.id));

    let added_or_updated =
        next.iter()
            .filter_map(|new| match prev.iter().find(|old| old.id == new.id) {
                None => Some(WorkspaceEvent::Added(new.clone())),
                Some(old) if old != new => Some(WorkspaceEvent::Updated(new.clone())),
                Some(_) => None,
            });

    removed.chain(added_or_updated).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clients::wayland::ext_workspace::{State, WorkspaceCapabilities};

    fn workspace(id: usize, name: &str) -> Workspace {
        Workspace {
            id,
            name: name.to_string(),
            coordinates: vec![],
            outputs: vec![],
            state: State::empty(),
            capabilities: WorkspaceCapabilities::empty(),
        }
    }

    #[test]
    fn unchanged_is_empty() {
        let snapshot = [workspace(1, "1")];
        assert!(diff(&snapshot, &snapshot).is_empty());
    }

    #[test]
    fn removal_before_addition() {
        let events = diff(&[workspace(1, "1")], &[workspace(2, "1")]);
        assert!(matches!(
            events.as_slice(),
            [WorkspaceEvent::Removed(1), WorkspaceEvent::Added(w)] if w.id == 2
        ));
    }

    #[test]
    fn changed_is_updated() {
        let events = diff(&[workspace(1, "1")], &[workspace(1, "renamed")]);
        assert!(matches!(events.as_slice(), [WorkspaceEvent::Updated(w)] if w.name == "renamed"));
    }
}
