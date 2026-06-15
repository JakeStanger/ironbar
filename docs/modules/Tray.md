---
title: Tray
description: Displays a fully interactive icon tray using the KDE libappindicator and com.canonical.dbusmenu protocols.
---

Displays a fully interactive icon tray using the KDE `libappindicator` and `com.canonical.dbusmenu` protocols.

![Screenshot showing icon tray widget](https://f.jstanger.dev/github/ironbar/modules/tray.png)

## Example

```corn
{
  end = [{
    type = "tray"
    direction = "horizontal"
  }]
}
```

## Configuration

> Type: `tray`

%properties%

### Click Actions

Click actions can be one of the following built-in actions, or any custom shell command.

[//]: # (NB we blacklist this type from displaying in properties to avoid repetition)
%properties:TrayClickAction%

## Styling

| Selector             | Description                        |
|----------------------|------------------------------------|
| `.tray`              | Tray widget box                    |
| `.tray .item`        | Tray icon button                   |
| `.tray .item.urgent` | Tray icon button (needs attention) |

For more information on styling, please see the [styling guide](/guides/styling-guide).
