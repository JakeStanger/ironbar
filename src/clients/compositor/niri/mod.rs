use super::{WorkspaceClient, WorkspaceKey, WorkspaceState, WorkspaceUpdate};
use crate::channels::SyncSenderExt;
use crate::{arc_mut, await_sync, lock, spawn};
use connection::{Connection, Event, Request, Response};
use std::sync::{Arc, Mutex};
use tokio::sync::broadcast;
use tracing::error;

mod connection;

#[derive(Debug)]
pub struct Client {
    tx: broadcast::Sender<WorkspaceUpdate>,
    /// Focused workspace as last sent to subscribers.
    focused: Arc<Mutex<Option<WorkspaceKey>>>,
}

impl Client {
    pub fn new() -> Self {
        let (tx, _) = broadcast::channel(16);
        let focused = arc_mut!(None);

        spawn({
            let tx = tx.clone();
            let focused = focused.clone();

            async move {
                if let Err(err) = listen(&tx, &focused).await {
                    error!("niri event stream failed: {err:?}");
                }
            }
        });

        Self { tx, focused }
    }
}

/// Sends focus changes from the niri event stream.
async fn listen(
    tx: &broadcast::Sender<WorkspaceUpdate>,
    focused: &Mutex<Option<WorkspaceKey>>,
) -> std::io::Result<()> {
    let mut conn = Connection::connect().await?;
    let (_, mut next_event) = conn.send(Request::EventStream).await?;
    let mut workspaces = vec![];

    loop {
        match next_event()? {
            Event::WorkspacesChanged { workspaces: new } => workspaces = new,
            Event::WorkspaceActivated { id, focused: true } => {
                for workspace in &mut workspaces {
                    workspace.is_focused = workspace.id == id;
                }
            }
            _ => continue,
        }

        // re-sent when the focused workspace's key changes, eg on reorder
        let key = focused_key(&workspaces);
        let mut focused = lock!(focused);
        if let Some(key) = key
            && focused.as_ref() != Some(&key)
        {
            *focused = Some(key.clone());
            tx.send_expect(WorkspaceUpdate::Focused(key));
        }
    }
}

impl WorkspaceClient for Client {
    fn state(&self) -> WorkspaceState {
        let reply = await_sync(async {
            let mut conn = Connection::connect().await?;
            let (reply, _) = conn.send(Request::Workspaces).await?;
            Ok::<_, std::io::Error>(reply)
        });

        let focused = match reply {
            Ok(Ok(Response::Workspaces(workspaces))) => focused_key(&workspaces),
            Ok(Ok(response)) => {
                error!("unexpected niri response: {response:?}");
                None
            }
            Ok(Err(err)) => {
                error!("failed to get niri workspaces: {err}");
                None
            }
            Err(err) => {
                error!("failed to get niri workspaces: {err:?}");
                None
            }
        };

        lock!(self.focused).clone_from(&focused);

        WorkspaceState {
            focused,
            indices: vec![],
        }
    }

    fn subscribe(&self) -> broadcast::Receiver<WorkspaceUpdate> {
        self.tx.subscribe()
    }
}

fn focused_key(workspaces: &[connection::Workspace]) -> Option<WorkspaceKey> {
    let workspace = workspaces.iter().find(|w| w.is_focused)?;

    // unnamed workspaces are named by their per-output index over ext-workspace
    let name = workspace
        .name
        .clone()
        .unwrap_or_else(|| workspace.idx.to_string());

    Some(WorkspaceKey::new(workspace.output.clone()?, name))
}
