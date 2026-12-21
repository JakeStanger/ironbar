---
title: Clipboard
description: Shows recent clipboard items, allowing you to switch between them to re-copy previous values. Clicking the icon button opens the popup containing all functionality.
required_protocols: ['wlr_data_control']
---

> [!NOTE]
> This module requires the [wlr data control](https://wayland.app/protocols/wlr-data-control-unstable-v1) protocol.

Shows recent clipboard items, allowing you to switch between them to re-copy previous values.
Clicking the icon button opens the popup containing all functionality.

Supports plain text and images.

![Screenshot of clipboard popup open, with two textual values and an image copied. Several other unrelated widgets are visible on the bar.](https://f.jstanger.dev/github/ironbar/modules/clipboard.png)

## Example

```corn
{
    end = [ { 
        type = "clipboard" 
        max_items = 3 
        truncate.mode = "end" 
        truncate.length = 50 
    } ] 
}
```

## Configuration

> Type: `clipboard`

%properties%

## Styling

| Selector                             | Description                                          |
|--------------------------------------|------------------------------------------------------|
| `.clipboard`                         | Clipboard widget.                                    |
| `.clipboard .btn`                    | Clipboard widget button.                             |
| `.clipboard .btn .icon`              | Clipboard widget button icon (any type).             |
| `.clipboard .btn .text-icon`         | Clipboard widget button icon (textual only).         |
| `.clipboard .btn .image`             | Clipboard widget button icon (image only).           |
| `.popup-clipboard`                   | Clipboard popup box.                                 |
| `.popup-clipboard .btn-clear`        | Clipboard "Clear All" button.                        |
| `.popup-clipboard .item`             | Clipboard row item inside the popup.                 |
| `.popup-clipboard .item .btn`        | Clipboard row item radio button.                     |
| `.popup-clipboard .item .btn.text`   | Clipboard row item radio button (text values only).  |
| `.popup-clipboard .item .btn.image`  | Clipboard row item radio button (image values only). |
| `.popup-clipboard .item .btn-remove` | Clipboard row item remove button.                    |

For more information on styling, please see the [styling guide](/guides/styling-guide).

## Lua API

> [!WARNING]
> The clipboard may contain sensitive information, such as passwords.
> Take care when logging or storing its contents.

### `<client>:state()`

Returns the clipboard history:

- `state.items` - A table of items, oldest first.
- `state.active` - The item currently on the clipboard, or `nil` if it is not in the history.

Each item has the following fields:

- `<item>.id` - The unique ID of the item.
- `<item>.mime_type` - The MIME type of the item, for example `text/plain` or `image/png`.
- `<item>.value` - The text, or raw image data, as a string.

The history holds as many items as the largest `max_items` across all clipboard modules,
or 10 if there are none.

### `<client>:subscribe(cb)`

Sends an event each time the clipboard or its history changes.

- `ev.kind` - The type of event, from the table below.
- `ev.id` - The ID of the affected item, if any.
- `ev.item` - The affected item. Only present for `add` and `activate`.

| Kind         | Description                                                                |
|--------------|----------------------------------------------------------------------------|
| `add`        | A new item was copied. This is followed by an `activate` event.            |
| `activate`   | An item in the history is now on the clipboard.                            |
| `remove`     | An item was removed from the history.                                      |
| `deactivate` | Something unsupported was copied, so no item is active.                    |

```lua
local clipboard = ironbar.clients.clipboard

clipboard:subscribe(function(ev)
    if ev.kind == "add" then
        print("copied a new " .. ev.item.mime_type .. " item")
    end
end)
```

### `<client>:copy(id)`

Copies an item from the history back to the clipboard.
Raises an error if there is no item with that ID.

### `<client>:remove(id)`

Removes an item from the history. This does not clear the system clipboard.

### `<client>:clear()`

Removes all items from the history. This does not clear the system clipboard.
