use futures_util::TryStreamExt;
use rtnetlink::packet_route::route::{
    RouteAddress, RouteAttribute, RouteFlags, RouteHeader, RouteMessage, RouteNextHop,
    RouteNextHopFlags, RouteType,
};
use std::collections::HashMap;
use std::net::IpAddr;
use std::pin::pin;

pub struct DefaultRoute {
    interface_index: u32,
    pub metric: u32,
    pub gateway: Option<IpAddr>,
}

/// Returns the default routes for the address family that `request` asks for.
/// sorted by increasing metric.
pub async fn fetch_default_routes(
    netlink: &rtnetlink::Handle,
    request: RouteMessage,
) -> Result<Vec<DefaultRoute>, rtnetlink::Error> {
    let mut default_routes = Vec::new();
    let mut routes = pin!(netlink.route().get(request).execute());
    while let Some(route) = routes.try_next().await? {
        default_routes.extend(parse_default_routes(&route));
    }
    default_routes.sort_by_key(|route| route.metric);
    Ok(default_routes)
}

pub fn lowest_default_routes<'a>(
    default_routes: &'a [DefaultRoute],
    positions_by_index: &HashMap<u32, usize>,
) -> HashMap<usize, &'a DefaultRoute> {
    let mut lowest = HashMap::new();
    for route in default_routes {
        if let Some(&position) = positions_by_index.get(&route.interface_index) {
            // Only the lowest-metric default route of an interface sets its gateway,
            // even when that route has none.
            lowest.entry(position).or_insert(route);
        }
    }
    lowest
}

fn parse_default_routes(route: &RouteMessage) -> Vec<DefaultRoute> {
    // A dump ignores the table in the request, so it returns the routes of every table.
    // `Table` holds the full ID, as `header.table` only fits IDs up to 255.
    let table = route
        .attributes
        .iter()
        .find_map(|attribute| match attribute {
            RouteAttribute::Table(table) => Some(*table),
            _ => None,
        })
        .unwrap_or(u32::from(route.header.table));

    if route.header.destination_prefix_length != 0
        || table != u32::from(RouteHeader::RT_TABLE_MAIN)
        || route.header.kind != RouteType::Unicast
        // A route on an interface without carrier stays in the table.
        // If this was not here, it would beat a working connection with a higher metric.
        || route
            .header
            .flags
            .intersects(RouteFlags::Linkdown | RouteFlags::Dead)
    {
        return Vec::new();
    }

    let mut interface_index = None;
    let mut metric = 0;
    let mut next_hops: &[RouteNextHop] = &[];
    for attribute in &route.attributes {
        match attribute {
            RouteAttribute::Oif(index) => interface_index = Some(*index),
            RouteAttribute::Priority(priority) => metric = *priority,
            RouteAttribute::MultiPath(hops) => next_hops = hops,
            _ => {}
        }
    }

    if let Some(interface_index) = interface_index {
        return vec![DefaultRoute {
            interface_index,
            metric,
            gateway: gateway(&route.attributes),
        }];
    }

    // A multipath route lists its interfaces per next hop.
    // also contains ones without carrier!
    next_hops
        .iter()
        .filter(|hop| {
            !hop.flags
                .intersects(RouteNextHopFlags::Linkdown | RouteNextHopFlags::Dead)
        })
        .map(|hop| DefaultRoute {
            interface_index: hop.interface_index,
            metric,
            gateway: gateway(&hop.attributes),
        })
        .collect()
}

// A route such as `default dev wg0` has no gateway, but still carries the traffic.
fn gateway(attributes: &[RouteAttribute]) -> Option<IpAddr> {
    attributes.iter().find_map(|attribute| match attribute {
        RouteAttribute::Gateway(RouteAddress::Inet(ip)) => Some(IpAddr::V4(*ip)),
        RouteAttribute::Gateway(RouteAddress::Inet6(ip)) => Some(IpAddr::V6(*ip)),
        _ => None,
    })
}
