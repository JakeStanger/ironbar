mod button;
mod button_map;
mod open_state;

use self::button::Button;
use crate::channels::{AsyncSenderExt, BroadcastReceiverExt};
use crate::clients::Client as _;
use crate::clients::workspaces::{self, Event, Workspace};
use crate::config::{CommonConfig, LayoutConfig, default};
use crate::gtk_helpers::{IronbarGlibExt, IronbarGtkExt};
use crate::modules::workspaces::button_map::{ButtonMap, Identifier};
use crate::modules::workspaces::open_state::OpenState;
use crate::modules::{Module, ModuleInfo, ModuleParts, WidgetContext};
use crate::{image, module_impl, spawn};
use color_eyre::Result;
use gtk::prelude::*;
use serde::Deserialize;
use std::cmp::Ordering;
use std::collections::HashMap;
use std::rc::Rc;
use tokio::sync::broadcast::error::RecvError;
use tokio::sync::mpsc;
use tracing::{error, trace, warn};

#[derive(Debug, Deserialize, Default, Clone, Copy, Eq, PartialEq)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(feature = "extras", derive(serde::Serialize, schemars::JsonSchema))]
pub enum SortOrder {
    /// Shows workspaces in the order they're added.
    Added,

    /// Shows workspaces in the order of their displayed labels,
    /// accounting for any mappings supplied in `name_map`.
    /// In most cases, this is likely their number.
    ///
    /// Workspaces are sorted numerically first,
    /// and named workspaces are added to the end in alphabetical order.
    #[default]
    Label,

    /// Shows workspaces in the order of their real names,
    /// as supplied by the compositor.
    /// In most cases, this is likely their number.
    ///
    /// Workspaces are sorted numerically first,
    /// and named workspaces are added to the end in alphabetical order.
    Name,

    /// Shows workspaces in the order of their index within the compositor.
    ///
    /// :::note
    /// This is only supported on Sway, Hyprland and Niri
    /// due to limitations of the protocol.
    /// :::
    Index,
}

#[derive(Debug, Deserialize, Clone, PartialEq)]
#[serde(untagged)]
#[cfg_attr(feature = "extras", derive(serde::Serialize, schemars::JsonSchema))]
pub enum Favorites {
    /// A map of monitor names, where each value is a list of favourites.
    ///
    /// # Example
    ///
    /// ```corn
    /// let {
    ///
    ///   $map_format = {
    ///     type = "workspaces"
    ///     favorites.'DP-1' = ["1" "2" "3"]
    ///     favorites.'DP-2' = ["4" "5" "6"]
    ///   }
    /// } in {
    ///   start = [ $map_format ]
    /// }
    /// ```
    ByMonitor(HashMap<String, Vec<String>>),
    /// A list of favourites shared across all monitors.
    ///
    /// # Example
    ///
    /// ```corn
    /// let {
    ///   $array_format = {
    ///     type = "workspaces"
    ///     favorites = [ "1" "2" "3" ]
    ///   }
    /// } in {
    ///   start = [ $array_format ]
    /// }
    /// ```
    Global(Vec<String>),
}

impl Default for Favorites {
    fn default() -> Self {
        Self::Global(vec![])
    }
}

#[derive(Debug, Deserialize, Clone, PartialEq, Eq)]
#[serde(untagged)]
#[cfg_attr(feature = "extras", derive(serde::Serialize, schemars::JsonSchema))]
pub enum Format {
    /// # All
    ///
    /// Format shared by both named and unnamed workspaces.
    ///
    /// # Example
    ///
    /// ```corn
    /// { format = "{label}" }
    /// ```
    String(String),
    /// # Per Format
    ///
    /// Allows setting named and unnamed workspace formats individually.
    ///
    /// # Example
    ///
    /// ```corn
    /// {
    ///   format.named = "{index} {label}"
    ///   format.unnamed = "{index}"
    /// }
    /// ```
    Pair {
        /// Named workspaces.
        #[serde(default = "default_format")]
        named: String,
        /// Unnamed workspaces.
        /// These are usually numerical.
        #[serde(default = "default_format")]
        unnamed: String,
    },
}

impl Default for Format {
    fn default() -> Self {
        Self::String(default_format())
    }
}

impl Format {
    pub fn resolve(&self) -> (String, String) {
        match self {
            Self::String(s) => (s.clone(), s.clone()),
            Self::Pair { named, unnamed } => (named.clone(), unnamed.clone()),
        }
    }
}

#[derive(Debug, Deserialize, Clone, PartialEq)]
#[cfg_attr(feature = "extras", derive(serde::Serialize, schemars::JsonSchema))]
#[serde(default)]
pub struct WorkspacesModule {
    /// Map of actual workspace names to custom names.
    ///
    /// Custom names can be [images](/configuration/images).
    ///
    /// If a workspace is not present in the map,
    /// it will fall back to using its actual name.
    #[serde(default)]
    name_map: HashMap<String, String>,

    /// Workspaces which should always be shown.
    /// This can either be an array of workspace names,
    /// or a map of monitor names to arrays of workspace names.
    #[serde(default)]
    favorites: Favorites,

    /// A list of workspace names to never show.
    ///
    /// This may be useful for scratchpad/special workspaces, for example.
    ///
    /// # Example
    ///
    /// ```corn
    /// { hidden = [ "1" "2" "3" ] }
    /// ```
    #[serde(default)]
    hidden: Vec<String>,

    /// Whether to display workspaces from all monitors.
    /// When false, only shows workspaces on the current monitor.
    all_monitors: bool,

    /// The method used for sorting workspaces.
    #[serde(default)]
    sort: SortOrder,

    /// The size to render icons at (image icons only).
    icon_size: i32,

    /// The format string for displaying workspaces.
    ///
    /// Two syntaxes are supported,
    /// allowing you to control which workspace types the format is applied to if desired.
    ///
    /// The following tokens are supported:
    ///
    /// | Token | Description                                      |
    /// |-------------|--------------------------------------------------|
    /// | `{label}`   | The display label (from `name_map` or the name). |
    /// | `{name}`    | The actual workspace name.                       |
    /// | `{index}`   | The workspace index.                             |
    #[serde(default)]
    format: Format,

    // -- Common --
    /// See [layout options](module-level-options#layout)
    #[serde(default, flatten)]
    layout: LayoutConfig,

    /// See [common options](module-level-options#common-options).
    #[serde(flatten)]
    pub common: Option<CommonConfig>,
}

fn default_format() -> String {
    "{label}".to_string()
}

impl Default for WorkspacesModule {
    fn default() -> Self {
        Self {
            name_map: HashMap::default(),
            favorites: Favorites::default(),
            hidden: vec![],
            all_monitors: false,
            sort: SortOrder::default(),
            icon_size: default::IconSize::Normal as i32,
            format: Format::default(),
            layout: LayoutConfig::default(),
            common: Some(CommonConfig::default()),
        }
    }
}

#[derive(Debug, Clone)]
pub struct WorkspaceItemContext {
    name_map: HashMap<String, String>,
    icon_size: i32,
    image_provider: image::Provider,
    tx: mpsc::Sender<usize>,
    format_named: String,
    format_unnamed: String,
}

impl WorkspaceItemContext {
    pub fn format_label(&self, name: &str, index: i64) -> String {
        let label = self.name_map.get(name).map_or(name, String::as_str);

        let is_named = name != index.to_string();
        let format = if is_named {
            &self.format_named
        } else {
            &self.format_unnamed
        };

        format
            .replace("{label}", label)
            .replace("{name}", name)
            .replace("{index}", &index.to_string())
    }
}

/// Re-orders the container children alphabetically,
/// using their widget names.
///
/// Named workspaces are always sorted before numbered ones.
fn reorder_workspaces(container: &gtk::Box, sort_order: SortOrder) {
    let mut buttons: Vec<(String, Option<gtk::Widget>)> = container
        .children()
        .map(|child| {
            let label = match sort_order {
                SortOrder::Label => child
                    .downcast_ref::<gtk::Button>()
                    .and_then(ButtonExt::label)
                    .unwrap_or_else(|| child.widget_name())
                    .to_string(),
                SortOrder::Index => {
                    let index = child.get_tag::<i64>("workspace_index").copied();

                    index.map_or_else(|| i64::MAX.to_string(), |v| v.to_string())
                }
                _ => child.widget_name().to_string(),
            };

            (label, Some(child))
        })
        .collect();

    buttons.sort_by(|(label_a, _), (label_b, _)| {
        match (label_a.parse::<i64>(), label_b.parse::<i64>()) {
            (Ok(a), Ok(b)) => a.cmp(&b),
            (Ok(_), Err(_)) => Ordering::Less,
            (Err(_), Ok(_)) => Ordering::Greater,
            (Err(_), Err(_)) => label_a.cmp(label_b),
        }
    });

    // Ensure we have an even number of elements for window size
    if buttons.len() % 2 == 1 {
        buttons.push((String::new(), None));
    }

    for window in buttons.windows(2) {
        if let [(_, a), (_, Some(b))] = window {
            container.reorder_child_after(b, a.as_ref());
        }
    }
}

impl Module<gtk::Box> for WorkspacesModule {
    type SendMessage = Event;
    type ReceiveMessage = usize;

    module_impl!("workspaces");

    fn spawn_controller(
        &self,
        _info: &ModuleInfo,
        context: &WidgetContext<Self::SendMessage, Self::ReceiveMessage>,
        mut rx: mpsc::Receiver<Self::ReceiveMessage>,
    ) -> Result<()> {
        let client = context.try_client::<workspaces::Client>()?;

        // listen to workspace events
        {
            let client = client.clone();
            let mut rx = client.subscribe();
            let tx = context.tx.clone();

            spawn(async move {
                match client.state().await {
                    Ok(state) => {
                        for workspace in state.workspaces {
                            tx.send_update(Event::Add(workspace)).await;
                        }
                    }
                    Err(err) => error!("{err:?}"),
                }

                loop {
                    match rx.recv().await {
                        Ok(event) => tx.send_update(event).await,
                        Err(RecvError::Lagged(count)) => {
                            warn!("Workspaces module lagged behind by {count} events");
                        }
                        Err(RecvError::Closed) => {
                            error!("Workspaces client unexpectedly closed");
                            break;
                        }
                    }
                }
            });
        }

        // listen to ui events
        spawn(async move {
            trace!("Setting up UI event handler");

            while let Some(id) = rx.recv().await {
                if let Err(err) = client.focus(id) {
                    error!("{err:?}");
                }
            }
        });

        Ok(())
    }

    fn into_widget(
        self,
        context: WidgetContext<Self::SendMessage, Self::ReceiveMessage>,
        info: &ModuleInfo,
    ) -> Result<ModuleParts<gtk::Box>> {
        let container = gtk::Box::new(self.layout.orientation(info), 0);

        let mut button_map = ButtonMap::new();

        let (format_named, format_unnamed) = self.format.resolve();

        let item_context = WorkspaceItemContext {
            name_map: self.name_map.clone(),
            icon_size: self.icon_size,
            image_provider: context.ironbar.image_provider(),
            tx: context.controller_tx.clone(),
            format_named,
            format_unnamed,
        };

        // setup favorites
        let favorites = match self.favorites {
            Favorites::ByMonitor(map) => map.get(info.output_name).cloned(),
            Favorites::Global(vec) => Some(vec),
        }
        .unwrap_or_default();
        let favorites = Rc::new(favorites);

        for favorite in &*favorites {
            let index = favorite.parse::<i64>().unwrap_or_default();
            let btn = Button::new(None, index, favorite, OpenState::Closed, &item_context);

            btn.button().set_tag("workspace_index", index);
            container.append(btn.button());
            button_map.insert(Identifier::Name(favorite.clone()), btn);
        }

        {
            let container = container.clone();
            let output_name = info.output_name.to_string();

            let update_workspace = {
                let container = container.clone();
                let favorites = favorites.clone();
                move |workspace: Workspace, button_map: &mut ButtonMap| {
                    let shown = !self.hidden.contains(&workspace.name)
                        && (self.all_monitors || workspace.monitors.contains(&output_name));

                    let identifier = if favorites.contains(&workspace.name) {
                        Identifier::Name(workspace.name.clone())
                    } else {
                        Identifier::Id(workspace.id)
                    };

                    // the workspace may have been renamed or moved away from its previous button
                    let keep = shown.then_some(&identifier);
                    release_workspace(&container, button_map, workspace.id, keep);

                    if !shown {
                        return;
                    }

                    let btn = button_map.entry(identifier).or_insert_with(|| {
                        let btn = Button::new(
                            None,
                            workspace.index,
                            &workspace.name,
                            OpenState::Hidden,
                            &item_context,
                        );
                        container.append(btn.button());
                        btn
                    });

                    btn.set_workspace_id(Some(workspace.id));
                    btn.set_label(&item_context.format_label(&workspace.name, workspace.index));
                    btn.button().set_widget_name(&workspace.name);
                    btn.button().set_tag("workspace_index", workspace.index);
                    btn.set_open_state(workspace.visibility.into());
                    btn.set_urgent(workspace.urgent);

                    if self.sort != SortOrder::Added {
                        reorder_workspaces(&container, self.sort);
                    }
                }
            };

            context
                .subscribe()
                .recv_glib((), move |(), event| match event {
                    Event::Add(workspace) | Event::Update(workspace) => {
                        update_workspace(workspace, &mut button_map);
                    }
                    Event::Remove(id) => release_workspace(&container, &mut button_map, id, None),
                });
        }

        Ok(ModuleParts {
            widget: container,
            popup: None,
        })
    }
}

/// Detaches workspace `id` from all buttons except `keep`,
/// removing its button, or closing it for favourites.
fn release_workspace(
    container: &gtk::Box,
    button_map: &mut ButtonMap,
    id: usize,
    keep: Option<&Identifier>,
) {
    for identifier in button_map.identifiers_for(id) {
        if Some(&identifier) == keep {
            continue;
        }

        match identifier {
            Identifier::Id(_) => {
                if let Some(button) = button_map.remove(&identifier) {
                    container.remove(button.button());
                }
            }
            Identifier::Name(_) => {
                if let Some(button) = button_map.get_mut(&identifier) {
                    button.set_workspace_id(None);
                    button.set_open_state(OpenState::Closed);
                    button.set_urgent(false);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_format_deserialization() {
        // Test string format
        let json = r#""{label}""#;
        let format: Format =
            serde_json::from_str(json).expect("failed to deserialize string format");
        assert_eq!(
            format.resolve(),
            ("{label}".to_string(), "{label}".to_string())
        );

        // Test object format
        let json = r#"
        {
            "named": "{name}",
            "unnamed": "{index}"
        }
        "#;
        let format: Format =
            serde_json::from_str(json).expect("failed to deserialize object format");
        assert_eq!(
            format.resolve(),
            ("{name}".to_string(), "{index}".to_string())
        );

        // Test object format with defaults
        let json = r#"
        {
            "named": "{name}"
        }
        "#;
        let format: Format =
            serde_json::from_str(json).expect("failed to deserialize object format with defaults");
        assert_eq!(
            format.resolve(),
            ("{name}".to_string(), "{label}".to_string())
        );
    }
}
