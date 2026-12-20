use crate::channels::{AsyncSenderExt, BroadcastReceiverExt};
use crate::clients::Client;
use crate::clients::clipboard::{self, Event};
use crate::clients::wayland::ClipboardValue;
use crate::config::{CommonConfig, LayoutConfig, TruncateMode};
use crate::gtk_helpers::IronbarPaintableExt;
use crate::gtk_helpers::{IronbarLabelExt, encapsulate_vertical_viewport};
use crate::image::IconButton;
use crate::modules::{
    Module, ModuleInfo, ModuleParts, ModulePopup, ModuleUpdateEvent, PopupButton, WidgetContext,
};
use crate::{module_impl, spawn};
use gtk::gdk::{BUTTON_PRIMARY, Texture};
use gtk::prelude::*;
use gtk::{Button, CheckButton, ContentFit, GestureClick, Label, Orientation, Picture};
use indexmap::IndexMap;
use serde::Deserialize;
use std::ops::Deref;
use tokio::sync::broadcast::error::RecvError;
use tokio::sync::mpsc;
use tracing::{debug, error, warn};

#[derive(Debug, Deserialize, Clone, PartialEq)]
#[cfg_attr(feature = "extras", derive(serde::Serialize, schemars::JsonSchema))]
#[serde(default)]
pub struct ClipboardModule {
    /// The icon to show on the bar widget button.
    /// Supports [image](/configuration/images) icons.
    icon: String,

    /// The size to render the icon at.
    /// Note this only applies to image-type icons.
    icon_size: i32,

    /// The maximum number of items to keep in the history,
    /// and to show in the popup.
    max_items: usize,

    /// The maximum width to render copied images at.
    image_max_width: f64,

    /// The maximum height to render copied images at.
    image_max_height: f64,

    /// Text to show in the popup when there are no items in the history.
    empty_label: String,

    /// Whether to show a clear button for the clipboard history.
    show_clear_button: bool,

    /// The icon to show on the clipboard clear button.
    /// Supports [image](/configuration/images) icons.
    clear_button_icon: String,

    /// The size to render the icon at.
    /// Note this only applies to image-type icons.
    clear_button_icon_size: i32,

    // -- Common --
    /// The truncation options to apply to each entry in the clipboard history.
    truncate: Option<TruncateMode>,

    #[serde(default, flatten)]
    layout: LayoutConfig,

    #[serde(flatten)]
    pub common: Option<CommonConfig>,
}

impl Default for ClipboardModule {
    fn default() -> Self {
        Self {
            icon: "󰨸".to_string(),
            icon_size: 32,
            max_items: 10,
            image_max_width: 256.0,
            image_max_height: 64.0,
            truncate: None,
            layout: LayoutConfig::default(),
            common: Some(CommonConfig::default()),
            empty_label: "No items".to_string(),
            show_clear_button: true,
            clear_button_icon: "🗑".to_string(),
            clear_button_icon_size: 32,
        }
    }
}

#[derive(Debug, Clone)]
pub enum UIEvent {
    Copy(usize),
    Remove(usize),
    Clear,
}

impl Module<Button> for ClipboardModule {
    type SendMessage = Event;
    type ReceiveMessage = UIEvent;

    module_impl!("clipboard");

    fn spawn_controller(
        &self,
        _info: &ModuleInfo,
        context: &WidgetContext<Self::SendMessage, Self::ReceiveMessage>,
        mut rx: mpsc::Receiver<Self::ReceiveMessage>,
    ) -> color_eyre::Result<()> {
        let client = context.try_client::<clipboard::Client>()?;
        client.request_capacity(self.max_items)?;

        // listen to clipboard events
        {
            let client = client.clone();
            let mut rx = client.subscribe();
            let tx = context.tx.clone();

            spawn(async move {
                match client.state().await {
                    Ok(state) => {
                        for item in state.items {
                            tx.send_update(Event::Add(item)).await;
                        }

                        if let Some(item) = state.active {
                            tx.send_update(Event::Activate(item)).await;
                        }
                    }
                    Err(err) => error!("{err:?}"),
                }

                loop {
                    match rx.recv().await {
                        Ok(event) => tx.send_update(event).await,
                        Err(RecvError::Lagged(count)) => {
                            warn!("Clipboard module lagged behind by {count} events");
                        }
                        Err(RecvError::Closed) => {
                            error!("Clipboard client unexpectedly closed");
                            break;
                        }
                    }
                }
            });
        }

        // listen to ui events
        spawn(async move {
            while let Some(event) = rx.recv().await {
                let res = match event {
                    UIEvent::Copy(id) => client.copy(id),
                    UIEvent::Remove(id) => client.remove(id),
                    UIEvent::Clear => client.clear(),
                };

                if let Err(err) = res {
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
    ) -> color_eyre::Result<ModuleParts<Button>> {
        let button = IconButton::new(
            &self.icon,
            self.icon_size,
            &context.ironbar.image_provider(),
        );

        button.label().set_justify(self.layout.justify.into());
        button.add_css_class("btn");

        let tx = context.tx.clone();
        button.connect_clicked(move |button| {
            tx.send_spawn(ModuleUpdateEvent::TogglePopup(button.popup_id()));
        });

        let popup = self
            .into_popup(context, info)
            .into_popup_parts(vec![&button]);

        Ok(ModuleParts::new(button.deref().clone(), popup))
    }

    fn into_popup(
        self,
        context: WidgetContext<Self::SendMessage, Self::ReceiveMessage>,
        _info: &ModuleInfo,
    ) -> Option<gtk::Box>
    where
        Self: Sized,
    {
        let container = gtk::Box::new(Orientation::Vertical, 10);

        let clear_button = IconButton::new(
            &self.clear_button_icon,
            self.clear_button_icon_size,
            &context.ironbar.image_provider(),
        );
        clear_button.add_css_class("btn-clear");
        clear_button.set_tooltip_text(Some("Clear clipboard history."));
        clear_button.set_visible(false);

        let empty_label = Label::new(Some(&self.empty_label));
        container.append(&empty_label);

        {
            let tx = context.controller_tx.clone();
            clear_button.connect_clicked(move |_| {
                debug!("Clearing clipboard history");
                tx.send_spawn(UIEvent::Clear);
            });
        }

        container.prepend(clear_button.deref());
        let clear_button_ui = clear_button.clone();

        let entries = gtk::Box::new(Orientation::Vertical, 5);
        encapsulate_vertical_viewport(&container, &entries, None, None);

        let hidden_option = CheckButton::new();
        entries.append(&hidden_option);

        // the client's history is shared and may be larger than `max_items`,
        // so the popup must limit what it shows
        let mut items = IndexMap::<usize, (gtk::Box, CheckButton)>::new();

        context
            .subscribe()
            .recv_glib(&hidden_option, move |hidden_option, event| {
                let activate = matches!(event, Event::Activate(_));

                match event {
                    Event::Add(item) | Event::Activate(item) => {
                        let id = item.id;

                        if !items.contains_key(&id) {
                            debug!("Adding new value with ID {}", id);

                            let row = gtk::Box::new(Orientation::Horizontal, 0);
                            row.add_css_class("item");

                            let button = match item.value.as_ref() {
                                ClipboardValue::Text(value) => {
                                    let button =
                                        CheckButton::builder().group(hidden_option).build();

                                    let label = Label::new(Some(value));
                                    label.set_xalign(0.1);
                                    button.set_child(Some(&label));

                                    if let Some(truncate) = self.truncate {
                                        label.truncate(truncate);
                                    }

                                    button.add_css_class("text");
                                    button
                                }
                                ClipboardValue::Image(bytes) => match Texture::from_bytes(bytes) {
                                    Ok(texture) => {
                                        let texture = texture
                                            .scale(self.image_max_width, self.image_max_height);

                                        let image = Picture::new();
                                        image.set_content_fit(ContentFit::ScaleDown);
                                        image.set_paintable(texture.as_ref());

                                        let button =
                                            CheckButton::builder().group(hidden_option).build();
                                        button.set_child(Some(&image));
                                        button.add_css_class("image");

                                        button
                                    }
                                    Err(err) => {
                                        error!("{err:?}");
                                        return;
                                    }
                                },
                                ClipboardValue::Other => unreachable!(),
                            };

                            button.add_css_class("btn");
                            {
                                let tx = context.controller_tx.clone();

                                let event_handler =
                                    GestureClick::builder().button(BUTTON_PRIMARY).build();

                                event_handler.connect_pressed(move |_, _, _, _| {
                                    debug!("Copying item with id: {id}");
                                    tx.send_spawn(UIEvent::Copy(id));
                                });

                                button.add_controller(event_handler);
                            }

                            let remove_button = Button::with_label("x");
                            remove_button.add_css_class("btn-remove");

                            {
                                let tx = context.controller_tx.clone();

                                remove_button.connect_clicked(move |_| {
                                    debug!("Removing item with id: {id}");
                                    tx.send_spawn(UIEvent::Remove(id));
                                });
                            }

                            row.prepend(&button);
                            row.append(&remove_button);
                            button.set_hexpand(true);

                            entries.prepend(&row);

                            items.insert(id, (row, button));

                            if items.len() > self.max_items
                                && let Some((id, (row, _))) = items.shift_remove_index(0)
                            {
                                debug!("Removing oldest option with ID {id}");
                                entries.remove(&row);
                            }

                            empty_label.set_visible(items.is_empty());

                            if self.show_clear_button {
                                clear_button_ui.set_visible(!items.is_empty());
                            }
                        }

                        if activate && let Some((_, button)) = items.get(&id) {
                            debug!("Activating option with ID {id}");
                            button.set_active(true);
                        }
                    }
                    Event::Remove(id) => {
                        debug!("Removing option with ID {id}");
                        let row = items.shift_remove(&id);
                        if let Some((row, button)) = row {
                            if button.is_active() {
                                hidden_option.set_active(true);
                            }

                            entries.remove(&row);
                        }

                        empty_label.set_visible(items.is_empty());

                        if self.show_clear_button {
                            clear_button_ui.set_visible(!items.is_empty());
                        }
                    }
                    Event::Deactivate => {
                        debug!("Deactivating current option");
                        hidden_option.set_active(true);
                    }
                }
            });

        hidden_option.set_visible(false);

        Some(container)
    }
}
