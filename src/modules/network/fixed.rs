use super::{
    Display, NetworkInterfaceFixedModule, build_widget, setup_defaults, spawn_snapshot_controller,
};
use crate::clients::network::{Interface, NetworkSnapshot};
use crate::module_impl;
use crate::modules::{Module, ModuleInfo, ModuleParts, WidgetContext};
use color_eyre::Result;
use color_eyre::eyre::eyre;
use tokio::sync::mpsc;

impl Module<gtk::Box> for NetworkInterfaceFixedModule {
    type SendMessage = NetworkSnapshot;
    type ReceiveMessage = ();

    module_impl!("network_interface_fixed");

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
        let name = self
            .interface
            .filter(|name| !name.is_empty())
            .ok_or_else(|| eyre!("`interface` is required for network_interface_fixed"))?;

        let display = Display {
            icon_size: self.icon_size,
            show_icon: self.show_icon,
            show_label: self.show_label,
            format: self.format,
            tooltip_format: self.tooltip_format,
            layout: self.layout,
            profiles: self.profiles,
        };

        Ok(build_widget(display, &context, info, move |snapshot| {
            select_named(snapshot, &name)
        }))
    }
}

/// Selects the interface with exactly this name.
fn select_named<'a>(snapshot: &'a NetworkSnapshot, name: &str) -> Option<&'a Interface> {
    snapshot.interfaces.iter().find(|i| i.name == name)
}
