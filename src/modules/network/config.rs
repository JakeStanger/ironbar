use crate::config::{CommonConfig, LayoutConfig, Profiles, State, default};
use crate::profiles;
use serde::Deserialize;

#[derive(Debug, Deserialize, Clone, PartialEq)]
#[cfg_attr(feature = "extras", derive(serde::Serialize, schemars::JsonSchema))]
#[serde(default)]
pub struct NetworkModule {
    /// The name of the interface to show, or a glob pattern such as `wl*` or `enp[0-9]s0`.
    ///
    /// If more than a single interface matches, or `interface` is unset,
    /// the interface is selected automatically.
    /// Automatic selection picks with preference in the following order:
    /// 1. the lowest-metric IPv4 default route,
    /// 2. the one with the lowest-metric IPv6 default route,
    /// 3. a hardware interface over a virtual one (such as a bridge or a VPN),
    /// 4. the one with the best connection state,
    /// 5. the first by name.
    ///
    /// Only the main routing table counts,
    /// so a VPN that routes all traffic through a table of its own (such as wg-quick)
    /// doesn't count as having a default route.
    /// Loopback cannot be selected automatically.
    ///
    /// # Example
    ///
    /// ```corn
    /// { interface = "wl*" }
    /// ```
    pub interface: Option<String>,

    /// Limits selection to interfaces of this type.
    ///
    /// See [here](#interface-types) for the available types.
    ///
    /// # Example
    ///
    /// ```corn
    /// { interface_type = "wifi" }
    /// ```
    pub interface_type: Option<InterfaceType>,

    /// The size to render the icon at, in pixels.
    pub icon_size: i32,

    /// Whether to show the icon.
    pub show_icon: bool,

    /// Whether to show the label.
    pub show_label: bool,

    /// The format string to use for the label.
    /// Leading and trailing whitespace is trimmed from the formatted text.
    /// The label is hidden while the formatted text is empty
    /// (so something like `{essid}` on a wired interface)
    ///
    /// The following tokens can be used:
    ///
    /// | Token               | Description                                                          |
    /// |---------------------|----------------------------------------------------------------------|
    /// | `{ifname}`          | The interface name.                                                  |
    /// | `{ipaddr}`          | The first IPv4 address.                                              |
    /// | `{cidr}`            | The prefix length of that address.                                   |
    /// | `{gwaddr}`          | The gateway address.                                                 |
    /// | `{ipaddr6}`         | The first global IPv6 address, preferring stable over temporary ones. |
    /// | `{cidr6}`           | The prefix length of that address.                                   |
    /// | `{gwaddr6}`         | The IPv6 gateway address.                                            |
    /// | `{essid}`           | The wifi network name.                                               |
    /// | `{signal_strength}` | The wifi signal strength, in %, from -100 dBm (0%) to -40 dBm (100%). Empty when the driver doesn't report it. |
    /// | `{signal_dbm}`      | The wifi signal strength, in dBm. Empty when the driver doesn't report it. |
    /// | `{frequency}`       | The wifi frequency, in MHz. Empty on a multi-link (Wi-Fi 7) connection. |
    /// | `{bandwidth_down}`  | The download rate, in Mb/s.                                          |
    /// | `{bandwidth_up}`    | The upload rate, in Mb/s.                                            |
    /// | `{bandwidth_total}` | The download and upload rates combined, in Mb/s.                     |
    ///
    pub format: String,

    /// The format string to use for the tooltip.
    /// Supports the same tokens as `format`.
    /// Defaults to `{ifname}\n{ipaddr}\n{essid}`, unless the common `tooltip` option is set.
    /// If both are set, this is given higher priority.
    pub tooltip_format: Option<String>,

    /// See [layout options](module-level-options#layout).
    #[serde(flatten)]
    pub layout: LayoutConfig,

    /// See [profiles](/configuration/profiles).
    #[serde(flatten)]
    pub profiles: Profiles<ProfileState, NetworkProfile>,

    /// See [common options](module-level-options#common-options).
    #[serde(flatten)]
    pub common: Option<CommonConfig>,
}

pub(super) const DEFAULT_TOOLTIP_FORMAT: &str = "{ifname}\n{ipaddr}\n{essid}";

impl Default for NetworkModule {
    fn default() -> Self {
        Self {
            interface: None,
            interface_type: None,
            icon_size: default::IconSize::Small as i32,
            show_icon: true,
            show_label: true,
            format: String::new(),
            tooltip_format: None,
            layout: LayoutConfig::default(),
            profiles: Profiles::default(),
            common: Some(CommonConfig::default()),
        }
    }
}

#[derive(Debug, Deserialize, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "extras", derive(serde::Serialize, schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum InterfaceType {
    /// Ethernet interfaces, including virtual ones such as bridges, bonds, VLANs, and veth pairs.
    Wired,
    /// Wireless interfaces.
    Wifi,
    /// Mobile broadband interfaces.
    Cellular,
    /// WireGuard, TUN, and TAP interfaces.
    Vpn,
    /// Any other interface, such as loopback.
    Unknown,
}

#[derive(Default, Debug, Deserialize, Clone, Copy, PartialOrd, Ord, PartialEq, Eq)]
#[cfg_attr(feature = "extras", derive(serde::Serialize, schemars::JsonSchema))]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum ConnectionState {
    /// The interface is down, or has no carrier.
    #[default]
    Disconnected,
    /// The interface has a carrier, but no IPv4 address or global IPv6 address yet.
    Acquiring,
    /// The interface has an IPv4 address or a global IPv6 address.
    /// This does not necessarily guarantee internet connectivity.
    Connected,
}

#[derive(Default, Debug, Deserialize, Clone, Copy, PartialOrd, PartialEq, Eq)]
#[cfg_attr(feature = "extras", derive(serde::Serialize, schemars::JsonSchema))]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum WifiConnectionState {
    /// See [`ConnectionState::Disconnected`].
    #[default]
    Disconnected,
    /// See [`ConnectionState::Acquiring`].
    Acquiring,
    /// See [`ConnectionState::Connected`].
    Connected {
        /// The signal strength of the wifi connection, from 0 to 100.
        #[serde(default = "default_signal_strength")]
        signal_strength: u8,
    },
}

// FIXME: turn this into a const value instead of a function
const fn default_signal_strength() -> u8 {
    100
}

#[derive(Default, Debug, Deserialize, Clone, Copy, PartialOrd, PartialEq, Eq)]
#[cfg_attr(feature = "extras", derive(serde::Serialize, schemars::JsonSchema))]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ProfileState {
    /// Any other interface, such as loopback.
    #[default]
    Unknown,
    Wired(ConnectionState),
    Wifi(WifiConnectionState),
    /// A mobile broadband interface.
    Cellular(ConnectionState),
    Vpn(ConnectionState),
    /// No interface matches the configuration.
    None,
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
pub struct NetworkProfile {
    /// The icon to show for the interface.
    /// If this is empty, the icon is hidden.
    pub icon: String,
}

pub(super) fn default_profiles() -> Profiles<ProfileState, NetworkProfile> {
    use ConnectionState as C;
    use ProfileState as P;
    use WifiConnectionState as W;

    let i = |icon: &str| NetworkProfile {
        icon: icon.to_string(),
    };
    profiles!(
        "wired_disconnected": P::Wired(C::Disconnected) => i(""),
        "wired_acquiring": P::Wired(C::Acquiring) => i("icon:network-wired-acquiring-symbolic"),
        "wired_connected": P::Wired(C::Connected) => i("icon:network-wired-symbolic"),

        "wifi_disconnected": P::Wifi(W::Disconnected) => i(""),
        "wifi_acquiring": P::Wifi(W::Acquiring) => i("icon:network-wireless-acquiring-symbolic"),

        // match GNOME's wifi icons
        "wifi_connected_none": P::Wifi(W::Connected{signal_strength:20}) => i("icon:network-wireless-signal-none-symbolic"),
        "wifi_connected_weak": P::Wifi(W::Connected{signal_strength:40}) => i("icon:network-wireless-signal-weak-symbolic"),
        "wifi_connected_ok": P::Wifi(W::Connected{signal_strength:50}) => i("icon:network-wireless-signal-ok-symbolic"),
        "wifi_connected_good": P::Wifi(W::Connected{signal_strength:80}) => i("icon:network-wireless-signal-good-symbolic"),
        "wifi_connected_excellent": P::Wifi(W::Connected{signal_strength:100}) => i("icon:network-wireless-signal-excellent-symbolic"),

        "cellular_disconnected": P::Cellular(C::Disconnected) => i(""),
        "cellular_acquiring": P::Cellular(C::Acquiring) => i("icon:network-cellular-acquiring-symbolic"),
        "cellular_connected": P::Cellular(C::Connected) => i("icon:network-cellular-connected-symbolic"),

        "vpn_disconnected": P::Vpn(C::Disconnected) => i(""),
        "vpn_acquiring": P::Vpn(C::Acquiring) => i("icon:network-vpn-acquiring-symbolic"),
        "vpn_connected": P::Vpn(C::Connected) => i("icon:network-vpn-symbolic"),

        "unknown": P::Unknown => i("icon:dialog-question-symbolic"),
        "none": P::None => i("icon:network-offline-symbolic")
    )
}
