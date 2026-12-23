---
title: Network Interface (Fixed)
description: Displays the state of a single, fixed network interface, read directly from the kernel.
profiles: true
---

Displays the state of a single network interface, selected by name, such as WiFi signal strength,
connection status, or its address.
It reads this information directly from the kernel, so it works with any network stack.

To show whichever interface currently carries traffic, use the [network_interface_dynamic](/modules/network-interface-dynamic) module instead.
To show several interfaces, add one instance per interface.

## Example

```corn
{
  end = [
    {
      type = "network_interface_fixed"
      interface = "wlan0"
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

> Type: `network_interface_fixed`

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

Profiles match on the type of the interface, and on its connection state within that type.

| Type       | Interfaces                                                                        |
|------------|-----------------------------------------------------------------------------------|
| `wired`    | Ethernet interfaces, including virtual ones such as bridges, bonds, VLANs, and veth pairs. |
| `wifi`     | Wireless interfaces.                                                              |
| `cellular` | Mobile broadband interfaces.                                                      |
| `vpn`      | WireGuard, TUN, and TAP interfaces.                                               |
| `unknown`  | Any other interface, such as loopback.                                            |
| `none`     | No interface: it doesn't exist, or for `network_interface_dynamic`, none is selected. |

An interface is `disconnected` while it is down or has no carrier,
`acquiring` once it has a carrier,
and `connected` once it also has an IPv4 address or a global IPv6 address.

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

| Selector                                  | Description                                                     |
|-------------------------------------------|-----------------------------------------------------------------|
| `.network_interface_fixed`                | Widget container.                                               |
| `.network_interface_fixed.profile-<name>` | Widget container, while `<name>` is the active profile.         |
| `.network_interface_fixed .icon`          | Widget icon.                                                    |
| `.network_interface_fixed .label`         | Widget label.                                                   |

For more information on styling, please see the [styling guide](/guides/styling-guide).
