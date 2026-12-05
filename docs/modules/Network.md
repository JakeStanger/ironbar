---
title: Network
description: Displays the state of a single network interface, read directly from the kernel.
profiles: true
---

Displays the state of a single network interface, such as WiFi signal strength,
connection status, or its address.
It reads this information directly from the kernel, so it works with any network stack.

Of the interfaces that `interface` and `interface_type` allow, it shows the one with the lowest-metric default route.
It prefers a hardware interface over a virtual one (such as a Docker bridge or a VPN),
even when only the virtual one is connected.
To show wifi and wired connections separately, add two instances of the module, each with its own `interface_type`.

## Example

```corn
{
  end = [
    {
      type = "network"
      interface_type = "wifi"
      format = "{essid}"
      tooltip_format = "{ifname}\n{ipaddr}"
      profiles = {
        wifi_disconnected = {
          when = { type = "wifi" state = "disconnected" }
          icon = "icon:network-wireless-offline-symbolic"
        }
      }
    }
  ]
}
```

## Configuration

> Type: `network`

%properties%

---

### IPv6 Tokens

`{ipaddr6}` prefers a stable address, as temporary ones (from privacy extensions) change regularly.
`{gwaddr6}` is usually link-local, even when `{ipaddr6}` is global,
because routers advertise themselves from their link-local address.

### bandwidth

The bandwidth tokens show the average rate over the last 5 seconds,
so they stay empty for up to 5 seconds after the bar starts.
The displayed megabits are SI (1,000,000 bits) like link speeds.

### Interface types

`interface_type` takes one of the types below.
Profiles match on the same types, and on the connection state of the interface within that type.
An interface is `acquiring` once it has a carrier,
and `connected` once it also has an IPv4 address or a global IPv6 address.
When no interface matches the configuration, profiles see the type `none`.

%properties:InterfaceType%

### Default profiles

<details>
<summary>Show</summary>

```corn
{
    profiles = {
        wired_disconnected = {
            when = { type = "wired" state = "disconnected" }
            icon = ""
        }
        wired_acquiring = {
            when = { type = "wired" state = "acquiring" }
            icon = "icon:network-wired-acquiring-symbolic"
        }
        wired_connected = {
            when = { type = "wired" state = "connected" }
            icon = "icon:network-wired-symbolic"
        }
        wifi_disconnected = {
            when = { type = "wifi" state = "disconnected" }
            icon = ""
        }
        wifi_acquiring = {
            when = { type = "wifi" state = "acquiring" }
            icon = "icon:network-wireless-acquiring-symbolic"
        }
        wifi_connected_none = {
            when = { type = "wifi" state = "connected" signal_strength = 20 }
            icon = "icon:network-wireless-signal-none-symbolic"
        }
        wifi_connected_weak = {
            when = { type = "wifi" state = "connected" signal_strength = 40 }
            icon = "icon:network-wireless-signal-weak-symbolic"
        }
        wifi_connected_ok = {
            when = { type = "wifi" state = "connected" signal_strength = 50 }
            icon = "icon:network-wireless-signal-ok-symbolic"
        }
        wifi_connected_good = {
            when = { type = "wifi" state = "connected" signal_strength = 80 }
            icon = "icon:network-wireless-signal-good-symbolic"
        }
        wifi_connected_excellent = {
            when = { type = "wifi" state = "connected" signal_strength = 100 }
            icon = "icon:network-wireless-signal-excellent-symbolic"
        }
        cellular_disconnected = {
            when = { type = "cellular" state = "disconnected" }
            icon = ""
        }
        cellular_acquiring = {
            when = { type = "cellular" state = "acquiring" }
            icon = "icon:network-cellular-acquiring-symbolic"
        }
        cellular_connected = {
            when = { type = "cellular" state = "connected" }
            icon = "icon:network-cellular-connected-symbolic"
        }
        vpn_disconnected = {
            when = { type = "vpn" state = "disconnected" }
            icon = ""
        }
        vpn_acquiring = {
            when = { type = "vpn" state = "acquiring" }
            icon = "icon:network-vpn-acquiring-symbolic"
        }
        vpn_connected = {
            when = { type = "vpn" state = "connected" }
            icon = "icon:network-vpn-symbolic"
        }
        unknown = {
            when = { type = "unknown" }
            icon = "icon:dialog-question-symbolic"
        }
        none = {
            when = { type = "none" }
            icon = "icon:network-offline-symbolic"
        }
    }
}
```

</details>

## Styling

| Selector                  | Description                                                     |
|---------------------------|-----------------------------------------------------------------|
| `.network`                | Network widget container.                                       |
| `.network.profile-<name>` | Network widget container, while `<name>` is the active profile. |
| `.network .icon`          | Network widget icon.                                            |
| `.network .label`         | Network widget label.                                           |

For more information on styling, please see the [styling guide](/guides/styling-guide).
