---
title: Network Interface (Dynamic)
description: Displays the state of the network interface that currently carries traffic, read directly from the kernel.
profiles: true
---

Displays the state of the network interface that currently carries traffic, such as WiFi signal strength,
connection status, or its address.
It reads this information directly from the kernel, so it works with any network stack.

The module follows the interface in use, and switches live as that changes.
For example, on a laptop it shows wifi, switches to ethernet when a cable is plugged in
(as the ethernet route has the lower metric), and back to wifi when it is unplugged.

To always show one specific interface, use the [network_interface_fixed](/modules/network-interface-fixed) module instead.

## Example

```corn
{
  end = [
    {
      type = "network_interface_dynamic"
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

> Type: `network_interface_dynamic`

%properties%

---

### Interface selection

Disconnected interfaces and loopback are never selected. Of the rest, the module shows:

1. the one with the lowest-metric IPv4 default route,
2. otherwise, the one with the lowest-metric IPv6 default route,
3. otherwise, one that is still acquiring an address (preferring a hardware interface over a virtual one),
   so that reconnecting shows up,
4. otherwise nothing, and profiles see the type `none`.

Ties are broken by interface name.

Only default routes in the main routing table are considered.
Something like a VPN or wg-quick, which does not replace the main route,
will never be picked by this module.

### More

The tokens, interface types, default profiles and styling are the same as for the
[network_interface_fixed](/modules/network-interface-fixed) module, with `.network_interface_dynamic` as the CSS class
instead of `.network_interface_fixed`.
