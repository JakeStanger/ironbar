use super::config::ConnectionState;
use super::{
    Display, NetworkInterfaceDynamicModule, build_widget, connection_state, setup_defaults,
    spawn_snapshot_controller,
};
use crate::clients::network::{Interface, InterfaceKind, NetworkSnapshot};
use crate::module_impl;
use crate::modules::{Module, ModuleInfo, ModuleParts, WidgetContext};
use color_eyre::Result;
use tokio::sync::mpsc;

impl Module<gtk::Box> for NetworkInterfaceDynamicModule {
    type SendMessage = NetworkSnapshot;
    type ReceiveMessage = ();

    module_impl!("network_interface_dynamic");

    fn on_create(&mut self) {
        setup_defaults(&mut self.profiles, &mut self.tooltip_format, &self.common);
    }

    fn spawn_controller(
        &self,
        _info: &ModuleInfo,
        context: &WidgetContext<Self::SendMessage, Self::ReceiveMessage>,
        _rx: mpsc::Receiver<Self::ReceiveMessage>,
    ) -> Result<()> {
        spawn_snapshot_controller(context)
    }

    fn into_widget(
        self,
        context: WidgetContext<Self::SendMessage, Self::ReceiveMessage>,
        info: &ModuleInfo,
    ) -> Result<ModuleParts<gtk::Box>> {
        let display = Display {
            icon_size: self.icon_size,
            show_icon: self.show_icon,
            show_label: self.show_label,
            format: self.format,
            tooltip_format: self.tooltip_format,
            layout: self.layout,
            profiles: self.profiles,
        };

        Ok(build_widget(display, &context, info, select_active))
    }
}

/// Selects the interface that currently carries traffic.
///
/// This is the one with the lowest-metric default route.
/// Without any default route, an interface that is still acquiring is selected instead,
/// so that reconnecting shows up.
fn select_active(snapshot: &NetworkSnapshot) -> Option<&Interface> {
    // Disconnected interfaces are skipped, as their routes may linger.
    let candidates = || {
        snapshot.interfaces.iter().filter(|i| {
            i.kind != InterfaceKind::Loopback
                && connection_state(i) != ConnectionState::Disconnected
        })
    };

    // Metrics of different families aren't comparable,
    // so any IPv4 default route beats every IPv6 one.
    candidates()
        .filter(|i| i.default_route_metric.is_some())
        .min_by_key(|i| (i.default_route_metric, &i.name))
        .or_else(|| {
            candidates()
                .filter(|i| i.default_route_metric6.is_some())
                .min_by_key(|i| (i.default_route_metric6, &i.name))
        })
        .or_else(|| {
            candidates()
                .filter(|i| connection_state(i) == ConnectionState::Acquiring)
                .min_by_key(|i| (i.is_virtual, &i.name))
        })
}
