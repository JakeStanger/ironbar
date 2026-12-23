#[cfg(any(feature = "keyboard", feature = "bindmode"))]
use crate::register_fallible_client;
use std::fmt::{Debug, Display, Formatter};
use std::sync::Arc;
#[cfg(any(feature = "keyboard", feature = "bindmode"))]
use thiserror::Error;
use tokio::sync::broadcast;
use tracing::debug;

#[cfg(feature = "hyprland")]
pub mod hyprland;
#[cfg(feature = "niri")]
pub mod niri;
#[cfg(feature = "sway")]
pub mod sway;

#[cfg(any(feature = "keyboard", feature = "bindmode"))]
#[derive(Debug, Error)]
pub enum Error {
    #[error("{0} is unsupported by compositor. The following are supported: {1:?}")]
    Unsupported(&'static str, &'static [&'static str]),
    #[error("{0} feature flag is disabled for compositor")]
    Disabled(&'static str),
    #[error(transparent)]
    Other(#[from] Box<dyn std::error::Error + Send + Sync>),
}

#[cfg(any(feature = "keyboard", feature = "bindmode"))]
pub type Result<T> = std::result::Result<T, Error>;

pub enum Compositor {
    #[cfg(feature = "sway")]
    Sway,
    #[cfg(feature = "hyprland")]
    Hyprland,
    #[cfg(feature = "niri")]
    Niri,
    Unsupported,
}

impl Display for Compositor {
    fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "{}",
            match self {
                #[cfg(any(feature = "sway"))]
                Self::Sway => "Sway",
                #[cfg(any(feature = "hyprland"))]
                Self::Hyprland => "Hyprland",
                #[cfg(feature = "workspaces+niri")]
                Self::Niri => "Niri",
                Self::Unsupported => "Unsupported",
            }
        )
    }
}

impl Compositor {
    /// Attempts to get the current compositor.
    /// This is done by checking system env vars.
    fn get_current() -> Self {
        if std::env::var("SWAYSOCK").is_ok() {
            cfg_select! {
                feature = "sway" => Self::Sway,
                _ => {tracing::error!("Not compiled with Sway support"); Self::Unsupported}
            }
        } else if std::env::var("HYPRLAND_INSTANCE_SIGNATURE").is_ok() {
            cfg_select! {
                feature = "hyprland" => Self::Hyprland,
                _ => {tracing::error!("Not compiled with Hyprland support"); Self::Unsupported}
            }
        } else if std::env::var("NIRI_SOCKET").is_ok() {
            cfg_select! {
                feature = "niri" => Self::Niri,
                _ => {tracing::error!("Not compiled with Niri support"); Self::Unsupported }
            }
        } else {
            Self::Unsupported
        }
    }

    #[cfg(feature = "bindmode")]
    pub fn create_bindmode_client(
        clients: &mut super::Clients,
    ) -> Result<Arc<dyn BindModeClient + Send + Sync>> {
        let current = Self::get_current();
        debug!("Getting keyboard_layout client for: {current}");
        match current {
            #[cfg(feature = "bindmode+sway")]
            Self::Sway => Ok(clients.sway().map_err(|err| Error::Other(err.into()))?),
            #[cfg(feature = "bindmode+hyprland")]
            Self::Hyprland => Ok(clients.hyprland()),
            #[cfg(feature = "niri")]
            Self::Niri => Err(Error::Unsupported("bindmode", &["sway", "hyprland"])),
            Self::Unsupported => Err(Error::Unsupported("bindmode", &["sway", "hyprland"])),
            #[allow(unreachable_patterns)]
            _ => Err(Error::Disabled("bindmode")),
        }
    }

    #[cfg(feature = "keyboard")]
    pub fn create_keyboard_layout_client(
        clients: &mut super::Clients,
    ) -> Result<Arc<dyn KeyboardLayoutClient + Send + Sync>> {
        let current = Self::get_current();
        debug!("Getting keyboard_layout client for: {current}");
        match current {
            #[cfg(feature = "keyboard+sway")]
            Self::Sway => Ok(clients.sway().map_err(|err| Error::Other(err.into()))?),
            #[cfg(feature = "keyboard+hyprland")]
            Self::Hyprland => Ok(clients.hyprland()),
            #[cfg(feature = "niri")]
            Self::Niri => Err(Error::Unsupported("keyboard", &["sway", "hyprland"])),
            Self::Unsupported => Err(Error::Unsupported("keyboard", &["sway", "hyprland"])),
            #[allow(unreachable_patterns)]
            _ => Err(Error::Disabled("keyboard")),
        }
    }

    /// Creates the IPC client supplementing ext-workspace,
    /// if supported for the current compositor.
    #[cfg(feature = "workspaces")]
    #[allow(unused_variables, reason = "only used by some compositors")]
    pub fn create_workspace_client(
        clients: &mut super::Clients,
    ) -> Option<Arc<dyn WorkspaceClient>> {
        let current = Self::get_current();
        debug!("Getting workspace client for: {current}");
        match current {
            #[cfg(feature = "workspaces+sway")]
            Self::Sway => match clients.sway() {
                Ok(client) => Some(client),
                Err(err) => {
                    tracing::error!("failed to connect to sway IPC: {err:?}");
                    None
                }
            },
            #[cfg(feature = "workspaces+hyprland")]
            Self::Hyprland => Some(clients.hyprland()),
            #[cfg(feature = "workspaces+niri")]
            Self::Niri => Some(Arc::new(niri::Client::new())),
            _ => None,
        }
    }
}

#[derive(Debug, Clone)]
#[cfg(feature = "keyboard")]
pub struct KeyboardLayoutUpdate(pub String);

#[derive(Clone, Debug)]
#[cfg(feature = "bindmode")]
pub struct BindModeUpdate {
    /// The binding mode that became active.
    pub name: String,
    /// Whether the mode should be parsed as pango markup.
    pub pango_markup: bool,
}

/// Identifies a workspace across IPC and ext-workspace.
#[cfg(feature = "workspaces")]
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct WorkspaceKey {
    pub output: String,
    // names alone are not unique on niri, where unnamed workspaces are named by per-output index
    pub name: String,
}

#[cfg(feature = "workspaces")]
impl WorkspaceKey {
    pub fn new(output: impl Into<String>, name: impl Into<String>) -> Self {
        Self {
            output: output.into(),
            name: name.into(),
        }
    }
}

#[cfg(feature = "workspaces")]
#[derive(Debug, Clone)]
pub enum WorkspaceUpdate {
    Focused(WorkspaceKey),
    /// Workspace position, for compositors without reliable ext-workspace coordinates.
    Index(WorkspaceKey, i64),
}

#[cfg(feature = "workspaces")]
#[derive(Debug, Clone, Default)]
pub struct WorkspaceState {
    pub focused: Option<WorkspaceKey>,
    pub indices: Vec<(WorkspaceKey, i64)>,
}

/// Supplies information the ext-workspace protocol lacks, via compositor IPC.
#[cfg(feature = "workspaces")]
pub trait WorkspaceClient: Debug + Send + Sync {
    /// Gets the current focus and index hints.
    /// Call after `subscribe` to avoid missing events in between.
    fn state(&self) -> WorkspaceState;

    fn subscribe(&self) -> broadcast::Receiver<WorkspaceUpdate>;
}

#[cfg(feature = "keyboard")]
pub trait KeyboardLayoutClient: Debug + Send + Sync {
    /// Switches to the next layout.
    fn set_next_active(&self);

    /// Creates a new to keyboard layout event receiver.
    fn subscribe(&self) -> broadcast::Receiver<KeyboardLayoutUpdate>;
}

#[cfg(feature = "keyboard")]
register_fallible_client!(dyn KeyboardLayoutClient, keyboard_layout);

#[cfg(feature = "bindmode")]
pub trait BindModeClient: Debug + Send + Sync {
    /// Add a callback for bindmode updates.
    fn subscribe(&self) -> Result<broadcast::Receiver<BindModeUpdate>>;
}

#[cfg(feature = "bindmode")]
register_fallible_client!(dyn BindModeClient, bindmode);
