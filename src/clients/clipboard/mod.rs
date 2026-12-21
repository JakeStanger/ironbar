mod history;
#[cfg(feature = "lua")]
mod lua;

use super::wayland::{self, ClipboardItem};
use crate::channels::BroadcastChannel;
#[cfg(feature = "lua")]
use crate::clients::lua::LuaClient;
use crate::{arc_mut, lock, register_fallible_client, spawn};
use history::History;
use std::fmt::{Display, Formatter};
use std::sync::{Arc, Mutex};
use thiserror::Error;
use tokio::sync::broadcast;
use tokio::sync::broadcast::error::RecvError;
use tokio::task::JoinHandle;
use tracing::{debug, error, warn};

#[derive(Debug, Error)]
pub enum Error {
    #[error("no clipboard item with ID {0}")]
    ItemNotFound(usize),
}

#[derive(Debug, Clone)]
pub enum Event {
    /// A new item was added to the history.
    /// This is followed by an `Activate` event.
    Add(ClipboardItem),
    /// The item with this ID was removed from the history.
    Remove(usize),
    /// An item in the history became the active item.
    Activate(ClipboardItem),
    /// The clipboard changed to something which cannot be stored,
    /// so no item is active.
    Deactivate,
}

impl Display for Event {
    fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Add(_) => "add",
            Self::Remove(_) => "remove",
            Self::Activate(_) => "activate",
            Self::Deactivate => "deactivate",
        })
    }
}

#[derive(Debug, Clone)]
#[cfg_attr(feature = "lua", derive(mlua::UserData))]
pub struct State {
    /// Items in the history, oldest first.
    #[cfg_attr(feature = "lua", lua(get))]
    pub items: Vec<ClipboardItem>,
    /// The item currently on the system clipboard, if it is in the history.
    #[cfg_attr(feature = "lua", lua(get))]
    pub active: Option<ClipboardItem>,
}

/// Clipboard client singleton,
/// which keeps a history of copied items shared between all consumers.
#[derive(Debug)]
pub enum Client {
    Stopped {
        channel: BroadcastChannel<Event>,
        wayland: Arc<wayland::Client>,
    },
    Started {
        channel: BroadcastChannel<Event>,
        wayland: Arc<wayland::Client>,
        history: Arc<Mutex<History>>,
        handle: JoinHandle<()>,
    },
}

impl Client {
    pub(super) fn new(wayland: Arc<wayland::Client>) -> Self {
        Self::Stopped {
            channel: BroadcastChannel::new(32),
            wayland,
        }
    }

    fn tx(&self) -> &broadcast::Sender<Event> {
        match self {
            Self::Stopped { channel, .. } | Self::Started { channel, .. } => channel,
        }
    }

    fn history(&self) -> super::Result<&Mutex<History>, Error> {
        match self {
            Self::Stopped { .. } => Err(super::Error::InvalidState),
            Self::Started { history, .. } => Ok(history),
        }
    }

    /// Requests that the history holds at least `max_items`.
    pub fn request_capacity(&self, max_items: usize) -> super::Result<(), Error> {
        lock!(self.history()?).request_capacity(max_items);
        Ok(())
    }

    /// Copies the item with the provided ID to the system clipboard.
    pub fn copy(&self, id: usize) -> super::Result<(), Error> {
        let Self::Started {
            wayland, history, ..
        } = self
        else {
            return Err(super::Error::InvalidState);
        };

        debug!("Copying item with id {id}");

        let item = lock!(history).get(id).ok_or(Error::ItemNotFound(id))?;
        wayland.copy_to_clipboard(item);

        // the wayland client ignores selections made by ironbar,
        // so this will not be picked up by the listener
        lock!(history).activate(id);
        Ok(())
    }

    /// Removes the item with the provided ID from the history
    /// if it exists.
    pub fn remove(&self, id: usize) -> super::Result<(), Error> {
        lock!(self.history()?).remove(id);
        Ok(())
    }

    /// Removes all items from the history.
    pub fn clear(&self) -> super::Result<(), Error> {
        lock!(self.history()?).clear();
        Ok(())
    }
}

impl super::Client for Client {
    type State = State;
    type Event = Event;
    type Error = Error;

    fn is_started(&self) -> bool {
        matches!(self, Self::Started { .. })
    }

    async fn start(self) -> Result<Self, Self::Error> {
        let Self::Stopped { channel, wayland } = self else {
            return Ok(self);
        };

        let history = arc_mut!(History::new(channel.clone()));

        // subscribe before getting the current item to avoid missing any in-between
        let mut rx = wayland.subscribe_clipboard();

        if let Some(item) = wayland.clipboard_item() {
            lock!(history).push(item);
        }

        let handle = spawn({
            let history = history.clone();

            async move {
                loop {
                    match rx.recv().await {
                        Ok(item) => {
                            debug!("Received clipboard item (ID: {})", item.id);
                            lock!(history).push(item);
                        }
                        Err(RecvError::Lagged(count)) => {
                            warn!("Clipboard client lagged behind by {count} items");
                        }
                        Err(RecvError::Closed) => {
                            error!("Wayland clipboard channel unexpectedly closed");
                            break;
                        }
                    }
                }
            }
        });

        Ok(Self::Started {
            channel,
            wayland,
            history,
            handle,
        })
    }

    async fn stop(self) -> Result<Self, Self::Error> {
        let Self::Started {
            channel,
            wayland,
            handle,
            ..
        } = self
        else {
            return Ok(self);
        };

        handle.abort();

        Ok(Self::Stopped { channel, wayland })
    }

    async fn state(&self) -> super::Result<Self::State, Self::Error> {
        Ok(lock!(self.history()?).state())
    }

    fn subscribe(&self) -> broadcast::Receiver<Self::Event> {
        self.tx().subscribe()
    }

    #[cfg(feature = "lua")]
    fn add_lua_methods<M: mlua::UserDataMethods<LuaClient<Self>>>(methods: &mut M) {
        lua::add_methods(methods);
    }
}

register_fallible_client!(Client, clipboard);
