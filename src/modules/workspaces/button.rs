use super::open_state::OpenState;
use crate::channels::AsyncSenderExt;
use crate::image::IconButton;
use crate::modules::workspaces::WorkspaceItemContext;
use glib::signal::SignalHandlerId;
use gtk::Button as GtkButton;
use gtk::prelude::*;
use tokio::sync::mpsc;

#[derive(Debug)]
pub struct Button {
    button: IconButton,
    workspace_id: Option<usize>,
    open_state: OpenState,
    conn_id: Option<SignalHandlerId>,
    tx: mpsc::Sender<usize>,
}

impl Button {
    pub fn new(
        id: Option<usize>,
        index: i64,
        name: &str,
        open_state: OpenState,
        context: &WorkspaceItemContext,
    ) -> Self {
        let label = context.format_label(name, index);

        let button = IconButton::new(&label, context.icon_size, &context.image_provider);
        button.set_widget_name(name);
        button.add_css_class("item");

        let mut btn = Self {
            button,
            workspace_id: None,
            open_state,
            conn_id: None,
            tx: context.tx.clone(),
        };

        btn.set_workspace_id(id);
        btn.apply_open_state();
        btn
    }

    pub fn button(&self) -> &GtkButton {
        &self.button
    }

    pub fn set_label(&self, label: &str) {
        self.button.set_label(label);
    }

    pub fn set_open_state(&mut self, open_state: OpenState) {
        if self.open_state == open_state {
            return;
        }
        self.open_state = open_state;
        self.apply_open_state();
    }

    fn apply_open_state(&self) {
        let open_state = self.open_state;

        if open_state.is_visible() {
            self.button.add_css_class("visible");
        } else {
            self.button.remove_css_class("visible");
        }

        if open_state == OpenState::Focused {
            self.button.add_css_class("focused");
        } else {
            self.button.remove_css_class("focused");
        }

        if open_state == OpenState::Closed {
            self.button.add_css_class("inactive");
        } else {
            self.button.remove_css_class("inactive");
        }
    }

    pub fn set_urgent(&self, urgent: bool) {
        if urgent {
            self.button.add_css_class("urgent");
        } else {
            self.button.remove_css_class("urgent");
        }
    }

    pub fn workspace_id(&self) -> Option<usize> {
        self.workspace_id
    }

    /// Sets the workspace activated on click,
    /// or `None` for a closed favourite.
    pub fn set_workspace_id(&mut self, id: Option<usize>) {
        if self.workspace_id == id {
            return;
        }

        self.workspace_id = id;
        if let Some(conn_id) = self.conn_id.take() {
            self.button.disconnect(conn_id);
        }

        if let Some(id) = id {
            let tx = self.tx.clone();
            let conn_id = self.button.connect_clicked(move |_item| {
                tx.send_spawn(id);
            });
            self.conn_id = Some(conn_id);
        }
    }
}
