mod config;
mod dynamic;
mod fixed;

use crate::channels::{AsyncSenderExt, BroadcastReceiverExt};
use crate::clients::Client as _;
use crate::clients::network::{self, Interface, InterfaceKind, NetworkSnapshot};
use crate::config::{CommonConfig, LayoutConfig, Profiles};
use crate::gtk_helpers::IronbarLabelExt;
use crate::image::IconLabel;
use crate::modules::{ModuleInfo, ModuleParts, WidgetContext};
use crate::spawn;
use color_eyre::Result;
use gtk::Label;
use gtk::prelude::*;
use tokio::sync::broadcast::error::RecvError;

pub use config::{NetworkInterfaceDynamicModule, NetworkInterfaceFixedModule};

use self::config::{
    ConnectionState, InterfaceType, NetworkProfile, ProfileState, WifiConnectionState,
};

/// The display options shared by both network modules.
struct Display {
    icon_size: i32,
    show_icon: bool,
    show_label: bool,
    format: String,
    tooltip_format: Option<String>,
    layout: LayoutConfig,
    profiles: Profiles<ProfileState, NetworkProfile>,
}

fn setup_defaults(
    profiles: &mut Profiles<ProfileState, NetworkProfile>,
    tooltip_format: &mut Option<String>,
    common: &Option<CommonConfig>,
) {
    profiles.setup_defaults(config::default_profiles());

    // This is so that default doesn't overwrite common's tooltip
    if tooltip_format.is_none()
        && common
            .as_ref()
            .is_none_or(|common| common.tooltip.is_none())
    {
        *tooltip_format = Some(config::DEFAULT_TOOLTIP_FORMAT.to_string());
    }
}

fn spawn_snapshot_controller(context: &WidgetContext<NetworkSnapshot, ()>) -> Result<()> {
    let tx = context.tx.clone();
    let client = context.try_client::<network::Client>()?;

    spawn(async move {
        // Subscribing first keeps a snapshot sent while `state()` runs,
        // which the client wouldn't send again on an unchanged network.
        let mut rx = client.subscribe();

        // This only fails once the client has stopped watching the network.
        match client.state().await {
            Ok(snapshot) => tx.send_update(snapshot).await,
            Err(err) => tracing::error!("Failed to fetch the initial network state: {err:?}"),
        }

        loop {
            match rx.recv().await {
                Ok(snapshot) => tx.send_update(snapshot).await,
                // Snapshots contains full state
                // anything skipped can be made up for by the next one
                Err(RecvError::Lagged(count)) => {
                    tracing::warn!("Network update channel lagged behind by {count}");
                }
                Err(RecvError::Closed) => break,
            }
        }
    });

    Ok(())
}

fn build_widget<F>(
    display: Display,
    context: &WidgetContext<NetworkSnapshot, ()>,
    info: &ModuleInfo,
    select: F,
) -> ModuleParts<gtk::Box>
where
    F: for<'a> Fn(&'a NetworkSnapshot) -> Option<&'a Interface> + 'static,
{
    let container = gtk::Box::new(display.layout.orientation(info), 5);

    let icon = display.show_icon.then(|| {
        let icon = IconLabel::new("", display.icon_size, &context.ironbar.image_provider());
        icon.add_css_class("icon");
        container.append(&*icon);
        icon
    });

    let label = display.show_label.then(|| {
        let label = Label::builder()
            .use_markup(true)
            .justify(display.layout.justify.into())
            .build();
        label.add_css_class("label");
        container.append(&label);
        label
    });

    let mut manager = display.profiles.attach(&container, move |_, event| {
        let Some(icon) = &icon else {
            return;
        };

        let icon_name = &event.profile.icon;
        if icon_name.is_empty() {
            icon.set_visible(false);
        } else {
            icon.set_label(Some(icon_name));
            icon.set_visible(true);
        }
    });

    let format = display.format;
    let tooltip_format = display.tooltip_format;

    context
        .subscribe()
        .recv_glib(&container, move |container, snapshot| {
            let interface = select(&snapshot);

            if let Some(label) = &label {
                let text = replace_tokens_and_trim(&format, interface);
                label.set_label_escaped(&text);
                label.set_visible(!text.is_empty());
            }

            if let Some(tooltip_format) = &tooltip_format {
                let tooltip = replace_tokens_and_trim(tooltip_format, interface);
                container.set_tooltip_text((!tooltip.is_empty()).then_some(tooltip.as_str()));
            }

            manager.update(profile_state(interface), ());
        });

    ModuleParts::new(container, None)
}

fn interface_type(kind: InterfaceKind) -> InterfaceType {
    match kind {
        InterfaceKind::Ethernet | InterfaceKind::Bridge => InterfaceType::Wired,
        InterfaceKind::Wifi => InterfaceType::Wifi,
        InterfaceKind::Cellular => InterfaceType::Cellular,
        InterfaceKind::Wireguard | InterfaceKind::Tun => InterfaceType::Vpn,
        InterfaceKind::Loopback | InterfaceKind::Other => InterfaceType::Unknown,
    }
}

fn connection_state(interface: &Interface) -> ConnectionState {
    if !interface.admin_up || !interface.carrier {
        ConnectionState::Disconnected
    } else if interface.ipv4.is_empty() && interface.ipv6.is_empty() {
        ConnectionState::Acquiring
    } else {
        ConnectionState::Connected
    }
}

fn profile_state(interface: Option<&Interface>) -> ProfileState {
    let Some(interface) = interface else {
        return ProfileState::None;
    };

    let state = connection_state(interface);
    match interface_type(interface.kind) {
        InterfaceType::Wired => ProfileState::Wired(state),
        InterfaceType::Wifi => ProfileState::Wifi(match state {
            ConnectionState::Disconnected => WifiConnectionState::Disconnected,
            ConnectionState::Acquiring => WifiConnectionState::Acquiring,
            // A connected interface can lack a signal, and then counts as full strength.
            ConnectionState::Connected => WifiConnectionState::Connected {
                signal_strength: interface
                    .wifi
                    .as_ref()
                    .and_then(|w| w.signal_strength)
                    .unwrap_or(100),
            },
        }),
        InterfaceType::Cellular => ProfileState::Cellular(state),
        InterfaceType::Vpn => ProfileState::Vpn(state),
        InterfaceType::Unknown => ProfileState::Unknown,
    }
}

fn replace_tokens_and_trim(format: &str, interface: Option<&Interface>) -> String {
    let address = interface.and_then(|i| i.ipv4.first());
    let address6 = interface.and_then(|i| i.ipv6.first());
    let wifi = interface.and_then(|i| i.wifi.as_ref());
    let bandwidth = interface.and_then(|i| i.bandwidth);

    format
        .replace("{ifname}", interface.map_or("", |i| &i.name))
        .replace("{ipaddr}", &to_string_or_empty(address.map(|(ip, _)| ip)))
        .replace(
            "{cidr}",
            &to_string_or_empty(address.map(|(_, prefix)| prefix)),
        )
        .replace(
            "{gwaddr}",
            &to_string_or_empty(interface.and_then(|i| i.gateway.as_ref())),
        )
        .replace("{ipaddr6}", &to_string_or_empty(address6.map(|(ip, _)| ip)))
        .replace(
            "{cidr6}",
            &to_string_or_empty(address6.map(|(_, prefix)| prefix)),
        )
        .replace(
            "{gwaddr6}",
            &to_string_or_empty(interface.and_then(|i| i.gateway6.as_ref())),
        )
        .replace("{essid}", wifi.map_or("", |w| &w.ssid))
        .replace(
            "{signal_strength}",
            &to_string_or_empty(wifi.and_then(|w| w.signal_strength)),
        )
        .replace(
            "{signal_dbm}",
            &to_string_or_empty(wifi.and_then(|w| w.signal_dbm)),
        )
        .replace(
            "{frequency}",
            &to_string_or_empty(wifi.and_then(|w| w.frequency_mhz)),
        )
        .replace(
            "{bandwidth_down}",
            &to_string_or_empty(bandwidth.map(|b| megabits_per_second(b.down_bytes_per_second))),
        )
        .replace(
            "{bandwidth_up}",
            &to_string_or_empty(bandwidth.map(|b| megabits_per_second(b.up_bytes_per_second))),
        )
        .replace(
            "{bandwidth_total}",
            &to_string_or_empty(
                bandwidth
                    .map(|b| megabits_per_second(b.down_bytes_per_second + b.up_bytes_per_second)),
            ),
        )
        .trim()
        .to_string()
}

fn to_string_or_empty(value: Option<impl ToString>) -> String {
    value.map(|v| v.to_string()).unwrap_or_default()
}

// TODO: expose to the TODO different speed display modes:
// mib, mb, kib, kb, one that switches automatically
// probably as two separate settings so combinatorics?
fn megabits_per_second(bytes_per_second: f64) -> String {
    format!("{:.1}", bytes_per_second * 8.0 / 1_000_000.0)
}
