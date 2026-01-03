use crate::clients::networkmanager::DeviceState;
use crate::clients::networkmanager::DeviceType;
use crate::config::{CommonConfig, Profiles, State, default};
use crate::profiles;
use serde::Deserialize;

#[derive(Debug, Deserialize, Clone, PartialEq)]
#[cfg_attr(feature = "extras", derive(serde::Serialize, schemars::JsonSchema))]
#[serde(default)]
pub struct NetworkManagerModule {
    /// The size of the icon for each network device, in pixels.
    pub(super) icon_size: i32,

    /// See [profiles](/configuration/profiles).
    #[serde(flatten)]
    pub(super) profiles: Profiles<ProfileState, NetworkManagerProfile>,

    /// Any device with a type in this list will not be shown. The type is a string matching
    /// [`DeviceType`] variants (e.g. `"wifi"`, `"ethernet", etc.).
    ///
    /// You can find the type of the devices on your system by running `nmcli device status`.
    /// (note ironbar uses `snake_case` for all types).
    ///
    /// See [here](#device-types) for information on device types.
    ///
    /// # Example
    ///
    /// ```corn
    /// { types_blacklist = [ "wifi" "bt" ] }
    /// ```
    #[serde(default)]
    pub(super) types_blacklist: Vec<DeviceType>,

    /// If not empty, only devices with a type in this list will be shown. The type is a string
    /// matching [DeviceType](#device-types) variants (e.g. `"wifi"`, `"ethernet"`, etc.).
    ///
    /// You can find the type of the devices on your system by running `nmcli device status`.
    /// (note ironbar uses `snake_case` for all types).
    ///
    /// # Example
    ///
    /// ```corn
    /// { types_whitelist = [ "ethernet" "wifi" ] }
    /// ```
    #[serde(default)]
    pub(super) types_whitelist: Vec<DeviceType>,

    /// Any device whose interface name is in this list will not be shown.
    ///
    /// # Example
    ///
    /// ```corn
    /// { interface_blacklist = [ "wlp2s0" "enp0s25" ] }
    /// ```
    #[serde(default)]
    pub(super) interface_blacklist: Vec<String>,

    /// If not empty, only devices whose interface name is in this list will be shown.
    ///
    /// # Example
    ///
    /// ```corn
    /// { interface_whitelist = ["enp4s0"] }
    /// ```
    #[serde(default)]
    pub(super) interface_whitelist: Vec<String>,

    #[serde(flatten)]
    pub common: Option<CommonConfig>,
}

impl Default for NetworkManagerModule {
    fn default() -> Self {
        Self {
            icon_size: default::IconSize::Small as i32,
            common: Some(CommonConfig::default()),
            profiles: Profiles::default(),
            types_blacklist: Vec::new(),
            types_whitelist: Vec::new(),
            interface_blacklist: Vec::new(),
            interface_whitelist: Vec::new(),
        }
    }
}

#[derive(Default, Debug, Deserialize, Clone, Copy, PartialOrd, PartialEq, Eq)]
#[cfg_attr(feature = "extras", derive(serde::Serialize, schemars::JsonSchema))]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum ConnectionState {
    /// The device is not connected to any network.
    #[default]
    Disconnected,
    /// The device is currently establishing a connection.
    Acquiring,
    /// The device is connected to a network.
    /// This does not necessarily guarantee internet connectivity.
    Connected,
}

impl From<DeviceState> for ConnectionState {
    fn from(state: DeviceState) -> Self {
        match state {
            DeviceState::Unknown
            | DeviceState::Unmanaged
            | DeviceState::Unavailable
            | DeviceState::Deactivating
            | DeviceState::Failed
            | DeviceState::Disconnected => ConnectionState::Disconnected,
            DeviceState::Prepare
            | DeviceState::Config
            | DeviceState::NeedAuth
            | DeviceState::IpConfig
            | DeviceState::IpCheck
            | DeviceState::Secondaries => ConnectionState::Acquiring,
            DeviceState::Activated => ConnectionState::Connected,
        }
    }
}

#[derive(Default, Debug, Deserialize, Clone, Copy, PartialOrd, PartialEq, Eq)]
#[cfg_attr(feature = "extras", derive(serde::Serialize, schemars::JsonSchema))]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum WifiConnectionState {
    /// The device is not connected to any network.
    #[default]
    Disconnected,
    /// The device is currently establishing a connection.
    Acquiring,
    /// The device is connected to a network.
    /// This does not necessarily guarantee internet connectivity.
    Connected {
        /// The signal strength of the WiFi connection, from 0 to 100.
        #[serde(default = "default_signal_strength")]
        signal_strength: u8,
    },
}

const fn default_signal_strength() -> u8 {
    100
}

/// The Network Manager module allows you to match on a connection type.
/// Depending on the type, you can then further match on the connection state or strength.
#[derive(Default, Debug, Deserialize, Clone, Copy, PartialOrd, PartialEq, Eq)]
#[cfg_attr(feature = "extras", derive(serde::Serialize, schemars::JsonSchema))]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ProfileState {
    /// Unknown connection types.
    #[default]
    Unknown,
    /// A wired connection.
    Wired(ConnectionState),
    /// A connection to a WiFi network.
    Wifi(WifiConnectionState),
    /// A connection to a cellular network.
    Cellular(ConnectionState),
    /// A connection to a VPN.
    /// This overrules any other connection type.
    Vpn(ConnectionState),
}

impl State for ProfileState {
    fn matches(&self, value: &Self) -> bool {
        match (self, value) {
            (ProfileState::Wifi(self_state), ProfileState::Wifi(value_state)) => {
                match (self_state, value_state) {
                    (
                        WifiConnectionState::Connected {
                            signal_strength: self_signal,
                        },
                        WifiConnectionState::Connected {
                            signal_strength: value_signal,
                        },
                    ) => value_signal <= self_signal,
                    (WifiConnectionState::Acquiring, WifiConnectionState::Acquiring) => true,
                    (WifiConnectionState::Disconnected, WifiConnectionState::Disconnected) => true,
                    _ => false,
                }
            }
            _ => self == value,
        }
    }
}

#[derive(Clone, Default, Deserialize, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "extras", derive(serde::Serialize, schemars::JsonSchema))]
#[serde(default)]
pub struct NetworkManagerProfile {
    /// The configuration for the icons used to represent network devices.
    pub icon: String,
}

pub(super) fn default_profiles() -> Profiles<ProfileState, NetworkManagerProfile> {
    use ProfileState::*;

    let i = |icon: &str| NetworkManagerProfile {
        icon: icon.to_string(),
    };
    profiles!(
        "wired_disconnected": Wired(ConnectionState::Disconnected) => i(""),
        "wired_acquiring": Wired(ConnectionState::Acquiring) => i("icon:network-wired-acquiring-symbolic"),
        "wired_connected": Wired(ConnectionState::Connected) => i("icon:network-wired-symbolic"),

        "wifi_disconnected": Wifi(WifiConnectionState::Disconnected) => i(""),
        "wifi_acquiring": Wifi(WifiConnectionState::Acquiring) => i("icon:network-wireless-acquiring-symbolic"),

        // Thresholds based on GNOME's wifi icon thresholds: https://gitlab.gnome.org/GNOME/gnome-shell/-/blob/449a4e354af82a2412cfb1ee2fe26451631aeae6/js/ui/status/network.js#L46-57
        "wifi_connected_none": Wifi(WifiConnectionState::Connected{signal_strength:20}) => i("icon:network-wireless-signal-none-symbolic"),
        "wifi_connected_weak": Wifi(WifiConnectionState::Connected{signal_strength:40}) => i("icon:network-wireless-signal-weak-symbolic"),
        "wifi_connected_ok": Wifi(WifiConnectionState::Connected{signal_strength:50}) => i("icon:network-wireless-signal-ok-symbolic"),
        "wifi_connected_good": Wifi(WifiConnectionState::Connected{signal_strength:80}) => i("icon:network-wireless-signal-good-symbolic"),
        "wifi_connected_excellent": Wifi(WifiConnectionState::Connected{signal_strength:100}) => i("icon:network-wireless-signal-excellent-symbolic"),

        "cellular_disconnected": Cellular(ConnectionState::Disconnected) => i(""),
        "cellular_acquiring": Cellular(ConnectionState::Acquiring) => i("icon:network-cellular-acquiring-symbolic"),
        "cellular_connected": Cellular(ConnectionState::Connected) => i("icon:network-cellular-connected-symbolic"),

        "vpn_disconnected": Vpn(ConnectionState::Disconnected) => i(""),
        "vpn_acquiring": Vpn(ConnectionState::Acquiring) => i("icon:network-vpn-acquiring-symbolic"),
        "vpn_connected": Vpn(ConnectionState::Connected) => i("icon:network-vpn-symbolic"),

        "unknown": Unknown => i("icon:dialog-question-symbolic")
    )
}
