mod common;
pub mod default;
pub mod diff;
pub mod hot_reload;
mod r#impl;
mod layout;
mod marquee;
mod profiles;
mod sources;
mod truncate;

#[cfg(feature = "battery")]
use crate::modules::battery::BatteryModule;
#[cfg(feature = "bindmode")]
use crate::modules::bindmode::BindmodeModule;
#[cfg(feature = "bluetooth")]
use crate::modules::bluetooth::BluetoothModule;
#[cfg(feature = "brightness")]
use crate::modules::brightness::BrightnessModule;
#[cfg(feature = "cairo")]
use crate::modules::cairo::CairoModule;
#[cfg(feature = "clipboard")]
use crate::modules::clipboard::ClipboardModule;
#[cfg(feature = "clock")]
use crate::modules::clock::ClockModule;
#[cfg(feature = "custom")]
use crate::modules::custom::CustomModule;
#[cfg(feature = "focused")]
use crate::modules::focused::FocusedModule;
#[cfg(feature = "inhibit")]
use crate::modules::inhibit::InhibitModule;
#[cfg(feature = "keyboard")]
use crate::modules::keyboard::KeyboardModule;
#[cfg(feature = "label")]
use crate::modules::label::LabelModule;
#[cfg(feature = "launcher")]
use crate::modules::launcher::LauncherModule;
#[cfg(feature = "menu")]
use crate::modules::menu::MenuModule;
#[cfg(feature = "music")]
use crate::modules::music::MusicModule;
#[cfg(feature = "network")]
use crate::modules::network::{NetworkInterfaceDynamicModule, NetworkInterfaceFixedModule};
#[cfg(feature = "network_manager")]
use crate::modules::networkmanager::NetworkManagerModule;
#[cfg(feature = "notifications")]
use crate::modules::notifications::NotificationsModule;
#[cfg(feature = "power_profiles")]
use crate::modules::powerprofiles::PowerProfilesModule;
#[cfg(feature = "script")]
use crate::modules::script::ScriptModule;
#[cfg(feature = "sys_info")]
use crate::modules::sysinfo::SysInfoModule;
#[cfg(feature = "tray")]
use crate::modules::tray::TrayModule;
#[cfg(feature = "volume")]
use crate::modules::volume::VolumeModule;
#[cfg(feature = "workspaces")]
use crate::modules::workspaces::WorkspacesModule;

pub use self::common::{CommonConfig, ModuleJustification, ModuleOrientation, TransitionType};
pub use self::layout::LayoutConfig;
pub use self::marquee::{MarqueeMode, MarqueeOnHover};
pub use self::profiles::{Profile, ProfileUpdateEvent, Profiles, State};
pub use self::sources::{Builtin, ConfigSource, CssSource, resolve_sources};
pub use self::truncate::{EllipsizeMode, TruncateMode};

use crate::Ironbar;
use crate::modules::{AnyModuleFactory, ModuleFactory, ModuleInfo, ModuleRef};
use color_eyre::Result;
use gtk::PositionType;
use gtk::prelude::ObjectExt;
use ironbar_macros::HotReload;
use serde::Deserialize;
use std::collections::HashMap;
use std::sync::OnceLock;
use tracing::{error, warn};

/// Global double-click time setting
static DOUBLE_CLICK_TIME: OnceLock<DoubleClickTime> = OnceLock::new();

/// Track if we've set GTK's setting yet
static GTK_SETTING_INITIALIZED: OnceLock<()> = OnceLock::new();

/// Initialize the global double-click time setting
pub fn set_double_click_time(time: DoubleClickTime) {
    let _ = DOUBLE_CLICK_TIME.set(time);
}

/// Get the configured double-click time in milliseconds
pub fn get_double_click_time_ms() -> u64 {
    // Initialize GTK's setting once (after GTK is initialized)
    GTK_SETTING_INITIALIZED.get_or_init(|| {
        if let (Some(DoubleClickTime::Ms(ms)), Some(settings)) =
            (DOUBLE_CLICK_TIME.get(), gtk::Settings::default())
        {
            settings.set_property("gtk-double-click-time", *ms as i32);
        }
    });

    DOUBLE_CLICK_TIME
        .get()
        .map(|t| match t {
            DoubleClickTime::Ms(ms) => *ms,
            DoubleClickTime::Gtk => {
                // Read from GTK settings
                gtk::Settings::default().map_or(400, |settings| {
                    settings.property::<i32>("gtk-double-click-time") as u64
                }) // GTK default fallback
            }
        })
        .expect("double_click_time should be initialized during config load")
}

#[derive(Debug, Deserialize, Clone, PartialEq)]
#[serde(tag = "type", rename_all = "snake_case")]
#[cfg_attr(feature = "extras", derive(serde::Serialize, schemars::JsonSchema))]
pub enum ModuleConfig {
    #[cfg(feature = "battery")]
    Battery(Box<BatteryModule>),
    #[cfg(feature = "bindmode")]
    Bindmode(Box<BindmodeModule>),
    #[cfg(feature = "bluetooth")]
    Bluetooth(Box<BluetoothModule>),
    #[cfg(feature = "brightness")]
    Brightness(Box<BrightnessModule>),
    #[cfg(feature = "cairo")]
    Cairo(Box<CairoModule>),
    #[cfg(feature = "clipboard")]
    Clipboard(Box<ClipboardModule>),
    #[cfg(feature = "clock")]
    Clock(Box<ClockModule>),
    #[cfg(feature = "custom")]
    Custom(Box<CustomModule>),
    #[cfg(feature = "focused")]
    Focused(Box<FocusedModule>),
    #[cfg(feature = "inhibit")]
    Inhibit(Box<InhibitModule>),
    #[cfg(feature = "keyboard")]
    Keyboard(Box<KeyboardModule>),
    #[cfg(feature = "label")]
    Label(Box<LabelModule>),
    #[cfg(feature = "launcher")]
    Launcher(Box<LauncherModule>),
    #[cfg(feature = "menu")]
    Menu(Box<MenuModule>),
    #[cfg(feature = "music")]
    Music(Box<MusicModule>),
    #[cfg(feature = "network")]
    NetworkInterfaceDynamic(Box<NetworkInterfaceDynamicModule>),
    #[cfg(feature = "network")]
    NetworkInterfaceFixed(Box<NetworkInterfaceFixedModule>),
    #[cfg(feature = "network_manager")]
    NetworkManager(Box<NetworkManagerModule>),
    #[cfg(feature = "notifications")]
    Notifications(Box<NotificationsModule>),
    #[cfg(feature = "power_profiles")]
    PowerProfiles(Box<PowerProfilesModule>),
    #[cfg(feature = "script")]
    Script(Box<ScriptModule>),
    #[cfg(feature = "sys_info")]
    SysInfo(Box<SysInfoModule>),
    #[cfg(feature = "tray")]
    Tray(Box<TrayModule>),
    #[cfg(feature = "volume")]
    Volume(Box<VolumeModule>),
    #[cfg(feature = "workspaces")]
    Workspaces(Box<WorkspacesModule>),
}

impl ModuleConfig {
    pub fn create(
        self,
        module_factory: &AnyModuleFactory,
        container: &gtk::Box,
        info: &ModuleInfo,
    ) -> Result<ModuleRef> {
        macro_rules! create {
            ($module:expr) => {
                module_factory.create(*$module, container, info)
            };
        }

        match self {
            #[cfg(feature = "battery")]
            Self::Battery(module) => create!(module),
            #[cfg(feature = "bindmode")]
            Self::Bindmode(module) => create!(module),
            #[cfg(feature = "bluetooth")]
            Self::Bluetooth(module) => create!(module),
            #[cfg(feature = "brightness")]
            Self::Brightness(module) => create!(module),
            #[cfg(feature = "cairo")]
            Self::Cairo(module) => create!(module),
            #[cfg(feature = "clipboard")]
            Self::Clipboard(module) => create!(module),
            #[cfg(feature = "clock")]
            Self::Clock(module) => create!(module),
            #[cfg(feature = "custom")]
            Self::Custom(module) => create!(module),
            #[cfg(feature = "focused")]
            Self::Focused(module) => create!(module),
            #[cfg(feature = "inhibit")]
            Self::Inhibit(module) => create!(module),
            #[cfg(feature = "keyboard")]
            Self::Keyboard(module) => create!(module),
            #[cfg(feature = "label")]
            Self::Label(module) => create!(module),
            #[cfg(feature = "launcher")]
            Self::Launcher(module) => create!(module),
            #[cfg(feature = "menu")]
            Self::Menu(module) => create!(module),
            #[cfg(feature = "music")]
            Self::Music(module) => create!(module),
            #[cfg(feature = "network")]
            Self::NetworkInterfaceDynamic(module) => create!(module),
            #[cfg(feature = "network")]
            Self::NetworkInterfaceFixed(module) => create!(module),
            #[cfg(feature = "network_manager")]
            Self::NetworkManager(module) => create!(module),
            #[cfg(feature = "notifications")]
            Self::Notifications(module) => create!(module),
            #[cfg(feature = "power_profiles")]
            Self::PowerProfiles(module) => create!(module),
            #[cfg(feature = "script")]
            Self::Script(module) => create!(module),
            #[cfg(feature = "sys_info")]
            Self::SysInfo(module) => create!(module),
            #[cfg(feature = "tray")]
            Self::Tray(module) => create!(module),
            #[cfg(feature = "volume")]
            Self::Volume(module) => create!(module),
            #[cfg(feature = "workspaces")]
            Self::Workspaces(module) => create!(module),
        }
    }

    pub fn name(&self) -> String {
        match self {
            #[cfg(feature = "battery")]
            ModuleConfig::Battery(_) => "Battery",
            #[cfg(feature = "bindmode")]
            ModuleConfig::Bindmode(_) => "Bindmode",
            #[cfg(feature = "brightness")]
            ModuleConfig::Brightness(_) => "Brightness",
            #[cfg(feature = "cairo")]
            ModuleConfig::Cairo(_) => "Cairo",
            #[cfg(feature = "clipboard")]
            ModuleConfig::Clipboard(_) => "Clipboard",
            #[cfg(feature = "clock")]
            ModuleConfig::Clock(_) => "Clock",
            #[cfg(feature = "custom")]
            ModuleConfig::Custom(_) => "Custom",
            #[cfg(feature = "focused")]
            ModuleConfig::Focused(_) => "Focused",
            #[cfg(feature = "inhibit")]
            ModuleConfig::Inhibit(_) => "Inhibit",
            #[cfg(feature = "keyboard")]
            ModuleConfig::Keyboard(_) => "Keyboard",
            #[cfg(feature = "label")]
            ModuleConfig::Label(_) => "Label",
            #[cfg(feature = "launcher")]
            ModuleConfig::Launcher(_) => "Launcher",
            #[cfg(feature = "menu")]
            ModuleConfig::Menu(_) => "Menu",
            #[cfg(feature = "music")]
            ModuleConfig::Music(_) => "Music",
            #[cfg(feature = "network")]
            ModuleConfig::NetworkInterfaceDynamic(_) => "NetworkInterfaceDynamic",
            #[cfg(feature = "network")]
            ModuleConfig::NetworkInterfaceFixed(_) => "NetworkInterfaceFixed",
            #[cfg(feature = "network_manager")]
            ModuleConfig::NetworkManager(_) => "NetworkManager",
            #[cfg(feature = "notifications")]
            ModuleConfig::Notifications(_) => "Notifications",
            #[cfg(feature = "script")]
            ModuleConfig::Script(_) => "Script",
            #[cfg(feature = "sys_info")]
            ModuleConfig::SysInfo(_) => "SysInfo",
            #[cfg(feature = "tray")]
            ModuleConfig::Tray(_) => "Tray",
            #[cfg(feature = "volume")]
            ModuleConfig::Volume(_) => "Volume",
            #[cfg(feature = "workspaces")]
            ModuleConfig::Workspaces(_) => "Workspaces",
            // in case no modules are compiled
            #[allow(unreachable_patterns)]
            _ => "",
        }
        .to_string()
    }
}

#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "extras", derive(serde::Serialize, schemars::JsonSchema))]
#[cfg_attr(feature = "extras", schemars(untagged))]
pub enum MonitorConfig {
    /// # Single
    ///
    /// A single bar config for this monitor.
    /// This takes an object representing the bar config.
    ///
    /// See [Bar-level options](/configuration/bar-level-options) for bar configuration details.
    ///
    /// # Example
    ///
    /// ```corn
    /// let {
    ///     $clock = { type = "clock" }
    ///
    /// } in {
    ///     monitors = {
    ///         DP-1 = { name = "DP-1" center = [ $clock ] }
    ///         DP-2 = { name = "DP-2" center = [ $clock ] }
    ///     }
    /// }
    /// ```
    Single(BarConfig),

    /// # Multiple
    ///
    /// Multiple bars configured on this monitor.
    /// This takes an array, where each object is its own full bar config.
    ///
    /// See [Bar-level options](/configuration/bar-level-options) for bar configuration details.
    ///
    /// # Example
    ///
    /// ```corn
    /// let {
    ///     $clock = { type = "clock" }
    ///
    /// } in {
    ///     monitors = {
    ///         DP-1 = [
    ///             { name = "DP-1_A" center = [ $clock ] position = "top" }
    ///             { name = "DP-1_B" center = [ $clock ] position = "bottom" }
    ///         ]
    ///     }
    /// }
    /// ```
    Multiple(Vec<BarConfig>),
}

#[derive(Debug, Default, Deserialize, Copy, Clone, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(feature = "extras", derive(serde::Serialize, schemars::JsonSchema))]
pub enum BarPosition {
    Top,
    #[default]
    Bottom,
    Left,
    Right,
}

impl From<BarPosition> for PositionType {
    fn from(pos: BarPosition) -> Self {
        match pos {
            BarPosition::Top => PositionType::Bottom,
            BarPosition::Bottom => PositionType::Top,
            BarPosition::Left => PositionType::Right,
            BarPosition::Right => PositionType::Left,
        }
    }
}

#[derive(Debug, Default, Deserialize, Copy, Clone, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(feature = "extras", derive(serde::Serialize, schemars::JsonSchema))]
pub enum AutohideListener {
    #[default]
    Hover,
    Scroll,
    Click,
}

#[derive(Debug, Default, Deserialize, Copy, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "extras", derive(serde::Serialize, schemars::JsonSchema))]
#[serde(default)]
pub struct MarginConfig {
    /// The gap between the bar and the bottom screen edge.
    pub bottom: i32,
    /// The gap between the bar and the left screen edge.
    pub left: i32,
    /// The gap between the bar and the right screen edge.
    pub right: i32,
    /// The gap between the bar and the top screen edge.
    pub top: i32,
}

/// The following is a list of all top-level bar config options.
///
/// These options can either be written at the very top object of your config,
/// or within an object in the [monitors](#monitors) config,
/// depending on your [use-case](#2-pick-your-use-case).
#[derive(Debug, Deserialize, Clone, PartialEq, HotReload)]
#[cfg_attr(feature = "extras", derive(serde::Serialize, schemars::JsonSchema))]
#[serde(default)]
pub struct BarConfig {
    /// A unique identifier for the bar, used for controlling it over IPC.
    /// If not set, the bar will be given an automatically generated name.
    ///
    /// The name can also be used for targeting the bar from CSS.
    ///
    /// # Example
    ///
    /// ```corn
    /// { name = "my-bar" }
    /// ```
    ///
    /// ```sh
    /// ironbar bar my-bar hide
    /// ```
    #[hot_reload(recreate)]
    pub name: Option<String>,

    /// The screen edge to place the bar against.
    #[hot_reload(normal)]
    pub position: BarPosition,

    /// Whether to anchor the bar to the edges of the screen, stretching it along the full edge.
    /// Setting to `false` will reduce the bar width (or height) to only the required space,
    /// and attempts to centre the bar along its main edge.
    #[hot_reload(normal)]
    pub anchor_to_edges: bool,

    /// The bar's height in pixels.
    /// For vertical bars, this controls the width.
    ///
    /// > [!NOTE]
    /// > GTK treats this as a target minimum,
    /// > and if content inside the bar is over this,
    /// > it will automatically expand to fit.
    #[hot_reload(normal)]
    pub height: i32,

    /// The gaps to place between each bar edge and the screen edge, in pixels.
    ///
    /// If `exclusive_zone` is enabled,
    /// this also creates a gap between the bar and any windows
    /// along that edge.
    ///
    /// # Example
    ///
    /// The following would set a 10px margin around each edge.
    ///
    /// ```corn
    /// {
    ///     margin.top = 10
    ///     margin.bottom = 10
    ///     margin.left = 10
    ///     margin.right = 10
    /// }
    /// ```
    #[hot_reload(normal)]
    pub margin: MarginConfig,

    /// The layer-shell layer to place the bar on.
    ///
    /// Taken from the
    /// [wlr_layer_shell](https://wayland.app/protocols/wlr-layer-shell-unstable-v1#zwlr_layer_shell_v1:enum:layer) definition:
    ///
    /// > These values indicate which layers a surface can be rendered in.
    /// > They are ordered by z depth, bottom-most first.
    /// > Traditional shell surfaces will typically be rendered between the bottom and top layers.
    /// > Fullscreen shell surfaces are typically rendered at the top layer.
    /// > Multiple surfaces can share a single layer, and ordering within a single layer is undefined.
    #[serde(deserialize_with = "r#impl::deserialize_layer", skip_serializing)]
    #[cfg_attr(feature = "extras", schemars(schema_with = "r#impl::schema_layer"))]
    #[cfg_attr(feature = "extras", schemars(extend("default" = "top")))]
    #[hot_reload(normal)]
    pub layer: gtk_layer_shell::Layer,

    /// Whether the bar should reserve an exclusive zone around it.
    ///
    /// When true, this prevents windows from rendering in the same space
    /// as the bar, causing them to shift.
    #[cfg_attr(feature = "extras", schemars(extend("default" = "`true` unless `start_hidden` is set")))]
    #[hot_reload(recreate)]
    pub exclusive_zone: Option<bool>,

    /// The size of the gap in pixels
    /// between the bar and the popup window.
    #[hot_reload(normal)]
    pub popup_gap: i32,

    /// Whether to enable autohide behaviour on the popup.
    ///
    /// When enabled, clicking outside the popup will close it.
    /// On some compositors, this may also aggressively steal mouse/keyboard focus.
    #[hot_reload(recreate)]
    pub popup_autohide: bool,

    /// Whether the bar should be hidden when Ironbar starts.
    #[hot_reload(ignore)]
    #[cfg_attr(feature = "extras", schemars(extend("default" = "`true` if `autohide` enabled")))]
    pub start_hidden: Option<bool>,

    /// The duration in milliseconds before the bar is hidden after the cursor leaves.
    /// Leave unset to disable auto-hide behaviour.
    #[hot_reload(recreate)]
    pub autohide: Option<u64>,

    /// The height in pixels of the hotspot that reveals the bar
    /// when autohide is enabled.
    ///
    /// The default will be fine in the majority of cases for a `hover` listener,
    /// however you may want to increase it for `scroll` and `click` listeners.
    #[hot_reload(recreate)]
    pub autohide_hotspot_height: i32,

    /// The type of event that reveals the bar
    /// when autohide is enabled.
    ///
    /// For `hover`, the bar is shown as soon as the cursor enters the hotspot.
    /// For `scroll` and `click`, the bar remains hidden until the action is performed within the hotspot.
    #[hot_reload(recreate)]
    pub autohide_listener: AutohideListener,

    /// An array of modules to append to the start of the bar.
    /// Depending on the orientation, this is either the top or the left edge.
    ///
    /// This takes any module type.
    /// Refer to the modules section of the documentation for more information.
    ///
    /// Information on modules can be found [here](/modules).
    ///
    /// # Example
    ///
    /// ```corn
    /// {
    ///     start = [ { type = "workspaces" } ]
    /// }
    /// ```
    #[hot_reload(modules)]
    pub start: Option<Vec<ModuleConfig>>,

    /// An array of modules to append to the center of the bar.
    ///
    /// This takes any module type.
    /// Refer to the modules section of the documentation for more information.
    ///
    /// Information on modules can be found [here](/modules).
    ///
    /// # Example
    ///
    /// ```corn
    /// {
    ///     center = [ { type = "focused" } ]
    /// }
    /// ```
    #[hot_reload(modules)]
    pub center: Option<Vec<ModuleConfig>>,

    /// An array of modules to append to the end of the bar.
    /// Depending on the orientation, this is either the bottom or right edge.
    ///
    /// This takes any module type.
    /// Refer to the modules section of the documentation for more information.
    ///
    /// Information on modules can be found [here](/modules).
    ///
    /// # Example
    ///
    /// ```corn
    /// {
    ///     end = [ { type = "clock" } ]
    /// }
    /// ```
    #[hot_reload(modules)]
    pub end: Option<Vec<ModuleConfig>>,
}

impl Default for BarConfig {
    fn default() -> Self {
        Self {
            position: BarPosition::default(),
            margin: MarginConfig::default(),
            name: None,
            layer: gtk_layer_shell::Layer::Top,
            exclusive_zone: None,
            height: 42,
            start_hidden: None,
            autohide: None,
            autohide_hotspot_height: 5,
            autohide_listener: AutohideListener::Hover,
            start: None,
            center: None,
            end: None,
            anchor_to_edges: true,
            popup_gap: 5,
            popup_autohide: false,
        }
    }
}

#[derive(Debug, Deserialize, Clone, Default)]
#[cfg_attr(feature = "extras", derive(serde::Serialize, schemars::JsonSchema))]
#[serde(default)]
pub struct Config {
    /// The configuration for the bar.
    /// Setting through this will enable a single identical bar on each monitor.
    #[serde(flatten)]
    pub bar: BarConfig,

    /// A map of monitor names to configs.
    /// Monitor names can be supplied in two formats:
    ///
    /// - Connector names (`DP-1`, `HDMI-2`)
    /// - Descriptions (`ASUSTek COMPUTER INC PA278QV M4LMQS060475`).
    ///   A `starts_with` is applied allowing you to omit part of the description if convenient.
    ///
    /// The config values can be either:
    ///
    /// - a single object, which denotes a single bar for that monitor,
    /// - an array of multiple objects, which denotes multiple for that monitor.
    ///
    /// You can have a mix of single and multiple bars for each monitor.
    ///
    /// > [!IMPORTANT]
    /// > This key should only be included in your config if your setup varies from
    /// > the default single bar across all monitors.
    ///
    /// > Providing this option will disable the single top-level bar.
    pub monitors: Option<HashMap<String, MonitorConfig>>,

    /// The name of the GTK icon theme to use.
    /// Leave unset to use the default system theme.
    ///
    /// # Example
    ///
    /// ```corn
    /// { icon_theme = "Adwaita" }
    /// ```
    pub icon_theme: Option<String>,

    /// Map of app IDs (or classes) to icon names,
    /// overriding the app's default icon.
    ///
    /// # Example
    ///
    /// ```corn
    /// {
    ///     icon_overrides.Mailspring = "icon:mail-generic"
    ///     icon_overrides.zen = "icon:firefox"
    /// }
    /// ```
    pub icon_overrides: HashMap<String, String>,

    /// The time in milliseconds to wait for a double-click.
    /// Can be set to a number (e.g., `250`) or `"gtk"` to use GTK's setting.
    #[serde(default)]
    pub double_click_time: DoubleClickTime,

    /// A map of [ironvar](/dynamic-content/ironvars) keys and values
    /// that Ironvar should have on startup.
    ///
    /// This allows you to provide a sensible fallback on startup
    /// where a custom module might take some time to initialise otherwise.
    ///
    /// Note you do not need to specify all ironvars here -
    /// you can create/set ironvars outside of this set at runtime.
    ///
    /// # Example
    ///
    /// ```corn
    /// {
    ///   ironvar_defaults.weather = "Loading…"
    ///   ironvar_defaults.show_clock = "true"
    ///
    ///   end = [
    ///     { type = "label" label = "#weather" }
    ///     { type = "clock" show_if = "#show_clock" }
    ///   ]
    /// }
    /// ```
    ///
    /// You can read the variable straight away, without setting it first:
    ///
    /// ```sh
    /// $ ironbar get weather
    /// bar
    /// ```
    ///
    /// Variables set this way retain full functionality,
    /// including the ability to change their values via IPC or Lua.
    ///
    /// Defaults are only re-applied on reload if there is not already a value.
    /// Existing values will NOT be overwritten, including hot-reloading changes to defaults.
    pub ironvar_defaults: Option<HashMap<Box<str>, String>>,

    /// Whether hot-reload is enabled for configuration/styles.
    ///
    /// Requires restart.
    pub hot_reload: HotReload,

    // force type to be included in schema
    #[cfg(feature = "extras")]
    __common: CommonConfig,
}

#[derive(Debug, Clone, Copy, Deserialize)]
#[cfg_attr(feature = "extras", derive(serde::Serialize, schemars::JsonSchema))]
#[serde(untagged)]
pub enum HotReload {
    /// # All
    ///
    /// Enable hot-reloading for configuration and stylesheets.
    /// # Example
    ///
    /// ```corn
    /// { hot_reload = true }
    /// ```
    All(bool),
    /// # Individual
    ///
    /// Control hot-reloading per-system.
    /// # Example
    ///
    /// ```corn
    /// { hot_reload.style = false }
    /// ```
    Systems(SystemsHotReload),
}

impl Default for HotReload {
    fn default() -> Self {
        Self::All(true)
    }
}

impl HotReload {
    pub fn is_config_enabled(self) -> bool {
        match self {
            HotReload::All(enabled) => enabled,
            HotReload::Systems(systems) => systems.config,
        }
    }

    pub fn is_styles_enabled(self) -> bool {
        match self {
            HotReload::All(enabled) => enabled,
            HotReload::Systems(systems) => systems.style,
        }
    }
}

#[derive(Debug, Clone, Copy, Deserialize)]
#[cfg_attr(feature = "extras", derive(serde::Serialize, schemars::JsonSchema))]
#[serde(default)]
pub struct SystemsHotReload {
    /// Enable hot-reloading on the main bar configuration.
    config: bool,
    /// Enable hot-reloading on stylesheets.
    /// This also affects sheets loaded via IPC.
    style: bool,
}

impl Default for SystemsHotReload {
    fn default() -> Self {
        Self {
            config: true,
            style: true,
        }
    }
}

/// Double-click time configuration
#[derive(Debug, Clone, Deserialize)]
#[cfg_attr(feature = "extras", derive(serde::Serialize, schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum DoubleClickTime {
    /// Use GTK's `gtk-double-click-time` setting.
    /// This is read from the GTK4 settings file.
    ///
    /// # Example
    ///
    /// ```corn
    /// { double_click_time = "gtk" }
    /// ```
    Gtk,
    /// # Milliseconds
    ///
    /// The number of milliseconds allowed between clicks.
    ///
    /// # Example
    ///
    /// ```corn
    /// { double_click_time = 250 }
    /// ```
    #[serde(untagged)]
    Ms(u64),
}

impl Default for DoubleClickTime {
    fn default() -> Self {
        Self::Ms(250)
    }
}

#[derive(Debug, Copy, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum ErrorLevel {
    None,
    Warn,
    Error,
}

impl ErrorLevel {
    fn warn(self) -> Self {
        self.max(ErrorLevel::Warn)
    }

    fn error(self) -> Self {
        self.max(ErrorLevel::Error)
    }
}

impl Config {
    #[cfg(feature = "config")]
    pub fn load(source: &ConfigSource) -> (Config, ErrorLevel) {
        let mut error_level = ErrorLevel::None;

        let config_builder = match source {
            ConfigSource::Builtin(b) => {
                let (content, format) = b.config();
                config::Config::builder().add_source(config::File::from_str(content, format))
            }
            ConfigSource::File(path) => {
                config::Config::builder().add_source(config::File::from(path.as_path()))
            }
        };

        let mut config: Config = config_builder
            .add_source(config::Environment::with_prefix("IRONBAR_"))
            .build()
            .and_then(config::Config::try_deserialize)
            .unwrap_or_else(|err| {
                error_level = error_level.error();
                error!("Error loading config: {err:?}");
                let (content, format) = Builtin::Minimal.config();
                config::Config::builder()
                    .add_source(config::File::from_str(content, format))
                    .build()
                    .expect("should be a valid config")
                    .try_deserialize()
                    .expect("should be a valid config")
            });

        #[cfg(any(feature = "ipc", feature = "lua"))]
        if let Some(ironvars) = config.ironvar_defaults.take() {
            use crate::ironvar::WritableNamespace;

            let variable_manager = Ironbar::variable_manager();
            for (k, v) in ironvars
                .into_iter()
                .filter(|(key, _)| !variable_manager.has_key(key))
            {
                if variable_manager.set(&k, v).is_err() {
                    error_level = error_level.warn();
                    warn!("Ignoring invalid ironvar: '{k}'");
                }
            }
        }

        // Store the double-click time globally
        // GTK's setting will be set lazily on first use (after GTK is initialized)
        set_double_click_time(config.double_click_time.clone());

        (config, error_level)
    }

    #[cfg(not(feature = "config"))]
    pub fn load(config_source: &ConfigSource) -> (Config, ErrorLevel) {
        panic!(
            "Ironbar has been configured without config support. This won't work. Please reconfigure with at least one `config` feature flag enabled."
        )
    }
}
