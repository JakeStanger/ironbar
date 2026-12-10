use super::bandwidth::ByteCounters;
use super::routes::{fetch_default_routes, lowest_default_routes};
use super::wifi::fetch_wifi_info;
use super::{Interface, InterfaceKind, NetworkSnapshot, Sockets};
use futures_util::TryStreamExt;
use rtnetlink::RouteMessageBuilder;
use rtnetlink::packet_route::address::{
    AddressAttribute, AddressHeaderFlags, AddressMessage, AddressScope,
};
use rtnetlink::packet_route::link::{
    InfoKind, LinkAttribute, LinkFlags, LinkInfo, LinkLayerType, LinkMessage,
};
use std::collections::HashMap;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::pin::pin;
use tracing::warn;

pub async fn fetch_snapshot(
    sockets: &Sockets,
) -> Result<(NetworkSnapshot, HashMap<String, ByteCounters>), rtnetlink::Error> {
    let Sockets { netlink, nl80211 } = sockets;

    let mut interfaces = Vec::new();
    let mut positions_by_index = HashMap::new();
    // These stay out of the snapshot, as they change with every packet,
    // which would break equality checking.
    let mut byte_counters = HashMap::new();

    let mut links = pin!(netlink.link().get().execute());
    while let Some(link) = links.try_next().await? {
        let Some(name) = link
            .attributes
            .iter()
            .find_map(|attribute| match attribute {
                LinkAttribute::IfName(name) => Some(name.clone()),
                _ => None,
            })
        else {
            continue;
        };

        if let Some(stats) = link
            .attributes
            .iter()
            .find_map(|attribute| match attribute {
                LinkAttribute::Stats64(stats) => Some(stats),
                _ => None,
            })
        {
            byte_counters.insert(
                name.clone(),
                ByteCounters {
                    received: stats.rx_bytes,
                    sent: stats.tx_bytes,
                },
            );
        }

        let kind = interface_kind(&link, &name);
        positions_by_index.insert(link.header.index, interfaces.len());
        interfaces.push(Interface {
            kind,
            // Hardware drivers report no link kind, except for WWAN modems.
            // Loopback reports none either.
            is_virtual: kind == InterfaceKind::Loopback
                || link_info_kind(&link).is_some_and(|kind| *kind != InfoKind::Wwan),
            name,
            admin_up: link.header.flags.contains(LinkFlags::Up),
            carrier: link.header.flags.contains(LinkFlags::LowerUp),
            ipv4: Vec::new(),
            ipv6: Vec::new(),
            gateway: None,
            gateway6: None,
            default_route_metric: None,
            default_route_metric6: None,
            wifi: None,
            bandwidth: None,
        });
    }

    let mut ipv6_addresses = Vec::new();
    let mut addresses = pin!(netlink.address().get().execute());
    while let Some(address) = addresses.try_next().await? {
        let Some(&position) = positions_by_index.get(&address.header.index) else {
            continue;
        };

        let prefix_len = address.header.prefix_len;
        match local_address(&address) {
            Some(IpAddr::V4(ip)) => interfaces[position].ipv4.push((ip, prefix_len)),
            Some(IpAddr::V6(ip)) if is_usable_global_ipv6(&address) => {
                // For IPv6, `Secondary` is `IFA_F_TEMPORARY`.
                let is_temporary = address.header.flags.contains(AddressHeaderFlags::Secondary);
                ipv6_addresses.push((is_temporary, position, ip, prefix_len));
            }
            _ => {}
        }
    }

    ipv6_addresses.sort_by_key(|&(is_temporary, ..)| is_temporary);
    for (_, position, ip, prefix_len) in ipv6_addresses {
        interfaces[position].ipv6.push((ip, prefix_len));
    }

    let ipv4_routes =
        fetch_default_routes(netlink, RouteMessageBuilder::<Ipv4Addr>::new().build()).await?;
    let ipv6_routes =
        fetch_default_routes(netlink, RouteMessageBuilder::<Ipv6Addr>::new().build()).await?;

    for (position, route) in lowest_default_routes(&ipv4_routes, &positions_by_index) {
        interfaces[position].default_route_metric = Some(route.metric);
        if let Some(IpAddr::V4(gateway)) = route.gateway {
            interfaces[position].gateway = Some(gateway);
        }
    }
    for (position, route) in lowest_default_routes(&ipv6_routes, &positions_by_index) {
        interfaces[position].default_route_metric6 = Some(route.metric);
        if let Some(IpAddr::V6(gateway)) = route.gateway {
            interfaces[position].gateway6 = Some(gateway);
        }
    }

    if interfaces.iter().any(|i| i.kind == InterfaceKind::Wifi) {
        match fetch_wifi_info(nl80211).await {
            Ok(wifi_by_index) => {
                for (index, wifi) in wifi_by_index {
                    if let Some(&position) = positions_by_index.get(&index) {
                        interfaces[position].wifi = Some(wifi);
                    }
                }
            }
            Err(err) => warn!("Failed to fetch wifi details: {err}"),
        }
    }

    let snapshot = NetworkSnapshot { interfaces };
    Ok((snapshot, byte_counters))
}

fn interface_kind(link: &LinkMessage, name: &str) -> InterfaceKind {
    if link.header.link_layer_type == LinkLayerType::Loopback {
        return InterfaceKind::Loopback;
    }

    match link_info_kind(link) {
        Some(InfoKind::Bridge) => return InterfaceKind::Bridge,
        Some(InfoKind::Tun) => return InterfaceKind::Tun,
        Some(InfoKind::Wireguard) => return InterfaceKind::Wireguard,
        Some(InfoKind::Wwan) => return InterfaceKind::Cellular,
        _ => {}
    }

    // rtnetlink reports a wifi interface as plain Ethernet.
    // we use DEVTYPE that cfg80211 sets in sysfs to tell them apart
    match sysfs_device_type(name).as_deref() {
        Some("wlan") => InterfaceKind::Wifi,
        Some("wwan") => InterfaceKind::Cellular,
        _ if link.header.link_layer_type == LinkLayerType::Ether => InterfaceKind::Ethernet,
        _ => InterfaceKind::Other,
    }
}

fn link_info_kind(link: &LinkMessage) -> Option<&InfoKind> {
    link.attributes
        .iter()
        .find_map(|attribute| match attribute {
            LinkAttribute::LinkInfo(infos) => infos.iter().find_map(|info| match info {
                LinkInfo::Kind(kind) => Some(kind),
                _ => None,
            }),
            _ => None,
        })
}

fn sysfs_device_type(name: &str) -> Option<String> {
    let uevent = std::fs::read_to_string(format!("/sys/class/net/{name}/uevent")).ok()?;
    uevent
        .lines()
        .find_map(|line| line.strip_prefix("DEVTYPE="))
        .map(str::to_string)
}

fn local_address(address: &AddressMessage) -> Option<IpAddr> {
    let mut local = None;
    let mut peer_or_local = None;
    for attribute in &address.attributes {
        match attribute {
            AddressAttribute::Local(ip) => local = Some(*ip),
            AddressAttribute::Address(ip) => peer_or_local = Some(*ip),
            _ => {}
        }
    }

    // On point-to-point links, `Address` holds the peer, and `Local` this end.
    local.or(peer_or_local)
}

fn is_usable_global_ipv6(address: &AddressMessage) -> bool {
    // link local address (which all interfaces have) says nothing about being connected.
    address.header.scope == AddressScope::Universe
        && !address.header.flags.intersects(
            // A tentative address is still going through duplicate address detection, and can't be used yet.
            AddressHeaderFlags::Tentative
                | AddressHeaderFlags::Dadfailed
                | AddressHeaderFlags::Deprecated,
        )
}
