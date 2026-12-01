use crate::channels::{AsyncSenderExt, Dependency, MpscReceiverExt};
use crate::script::Script;
use crate::spawn;
use serde::Deserialize;
use tokio::sync::mpsc;

#[derive(Debug, Deserialize, Clone, PartialEq)]
#[serde(untagged)]
#[cfg_attr(feature = "extras", derive(serde::Serialize, schemars::JsonSchema))]
pub enum DynamicBool {
    /// Either a script or variable, to be determined.
    ///
    #[cfg_attr(feature = "extras", schemars(skip))]
    Unknown(String),

    /// # Script
    ///
    /// A polling or watching script.
    ///
    /// This can be provided in shorthand syntax,
    /// or as a full object as described below.
    /// See [here](/dynamic-content/scripts) for more information.
    ///
    /// ```corn
    /// { show_if = "[ -e my_file ]" }
    /// ```
    Script(Script),

    /// # Ironvar
    ///
    /// An ironvar reference.
    /// This should start with a `#`, e.g.  `#var_name`.
    ///
    /// ```corn
    /// { show_if = "#show_module" }
    /// ```
    #[cfg(any(feature = "ipc", feature = "lua"))]
    Variable(Box<str>),
}

impl DynamicBool {
    pub fn subscribe<D, F>(self, deps: D, f: F)
    where
        D: Dependency,
        D::Target: Clone + 'static,
        F: FnMut(&D::Target, bool) + 'static,
    {
        let value = match self {
            Self::Unknown(input) => {
                if input.starts_with('#') {
                    cfg_select! {
                        feature = "ipc" => Self::Variable(input.into()),
                        _ => Self::Unknown(input)
                    }
                } else {
                    let script = Script::from(input.as_str());
                    Self::Script(script)
                }
            }
            _ => self,
        };

        let (tx, rx) = mpsc::channel(32);

        rx.recv_glib(deps, f);

        spawn(async move {
            match value {
                DynamicBool::Script(script) => {
                    script
                        .run(None, |_, success| {
                            tx.send_spawn(success);
                        })
                        .await;
                }
                #[cfg(any(feature = "ipc", feature = "lua"))]
                DynamicBool::Variable(variable) => {
                    let variable_manager = crate::Ironbar::variable_manager();

                    let variable_name = variable[1..].into(); // remove hash
                    let mut rx = variable_manager.subscribe(variable_name);

                    while let Ok(value) = rx.recv().await {
                        let has_value = value.is_some_and(|s| is_truthy(&s));
                        tx.send_expect(has_value).await;
                    }
                }
                DynamicBool::Unknown(_) => unreachable!(),
            }
        });
    }
}

/// Check if a string ironvar is 'truthy',
/// i.e should be evaluated to true.
///
/// This loosely follows the common JavaScript cases.
#[cfg(any(feature = "ipc", feature = "lua"))]
fn is_truthy(string: &str) -> bool {
    !(string.is_empty() || string == "0" || string == "false")
}
