use super::{Client, Event};
use crate::clients::lua::LuaClient;
use crate::clients::wayland::{ClipboardItem, ClipboardValue};
use mlua::{Error, UserData, UserDataFields, UserDataMethods};

pub(super) fn add_methods<M: UserDataMethods<LuaClient<Client>>>(methods: &mut M) {
    methods.add_method("copy", |_, client, id: usize| {
        client.0.copy(id).map_err(Error::external)
    });

    methods.add_method("remove", |_, client, id: usize| {
        client.0.remove(id).map_err(Error::external)
    });

    methods.add_method("clear", |_, client, ()| {
        client.0.clear().map_err(Error::external)
    });
}

impl UserData for Event {
    fn add_fields<F: UserDataFields<Self>>(fields: &mut F) {
        fields.add_field_method_get("kind", |_, this| Ok(this.to_string()));
        fields.add_field_method_get("id", |_, this| {
            Ok(match this {
                Self::Add(item) | Self::Activate(item) => Some(item.id),
                Self::Remove(id) => Some(*id),
                Self::Deactivate => None,
            })
        });
        fields.add_field_method_get("item", |_, this| {
            Ok(match this {
                Self::Add(item) | Self::Activate(item) => Some(item.clone()),
                Self::Remove(_) | Self::Deactivate => None,
            })
        });
    }
}

impl UserData for ClipboardItem {
    fn add_fields<F: UserDataFields<Self>>(fields: &mut F) {
        fields.add_field_method_get("id", |_, this| Ok(this.id));
        fields.add_field_method_get("mime_type", |_, this| Ok(this.mime_type.to_string()));
        // Lua strings are arbitrary bytes, so can hold image data too
        fields.add_field_method_get("value", |lua, this| {
            Ok(match this.value.as_ref() {
                ClipboardValue::Text(text) => Some(lua.create_string(text)?),
                ClipboardValue::Image(bytes) => Some(lua.create_string(bytes)?),
                ClipboardValue::Other => None,
            })
        });
    }
}
