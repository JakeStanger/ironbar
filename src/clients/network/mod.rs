use crate::channels::{BroadcastChannel, SyncSenderExt};
use crate::{register_fallible_client, spawn, stop_basic};
use bandwidth::BandwidthMeter;
use futures_util::StreamExt;
use rtnetlink::MulticastGroup;
use snapshot::fetch_snapshot;
use std::io;
use std::net::{Ipv4Addr, Ipv6Addr};
use std::time::Duration;
use tokio::sync::{broadcast, watch};
use tokio::task::JoinHandle;
use tokio::time::MissedTickBehavior;
use tracing::{debug, error};

mod bandwidth;
mod routes;
mod snapshot;
mod wifi;

#[derive(Debug, Clone, PartialEq)]
pub struct NetworkSnapshot {
    pub interfaces: Vec<Interface>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Interface {
    pub name: String,
    pub kind: InterfaceKind,
    pub is_virtual: bool,
    pub admin_up: bool,
    pub carrier: bool,
    /// IPv4 addresses with prefix lengths.
    pub ipv4: Vec<(Ipv4Addr, u8)>,
    /// Usable global IPv6 addresses with prefix lengths
    /// stable first.
    pub ipv6: Vec<(Ipv6Addr, u8)>,
    pub gateway: Option<Ipv4Addr>,
    pub gateway6: Option<Ipv6Addr>,
    /// The lowest metric of the IPv4 default routes through this interface.
    pub default_route_metric: Option<u32>,
    /// The lowest metric of the IPv6 default routes through this interface.
    pub default_route_metric6: Option<u32>,
    pub wifi: Option<WifiInfo>,
    /// The rate between the last two polls
    /// `None` before the second poll.
    pub bandwidth: Option<Bandwidth>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct WifiInfo {
    pub ssid: String,
    pub signal_dbm: Option<i32>,
    /// Percentage from 0 to 100
    pub signal_strength: Option<u8>,
    pub frequency_mhz: Option<u32>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Bandwidth {
    pub down_bytes_per_second: f64,
    pub up_bytes_per_second: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InterfaceKind {
    Ethernet,
    Wifi,
    Cellular,
    Wireguard,
    Tun,
    Bridge,
    Loopback,
    Other,
}

const POLL_INTERVAL: Duration = Duration::from_secs(5);

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("failed to open netlink socket: {0}")]
    Socket(#[source] io::Error),
}

#[derive(Debug)]
pub enum Client {
    Stopped(BroadcastChannel<NetworkSnapshot>),
    Started {
        channel: BroadcastChannel<NetworkSnapshot>,
        /// The last snapshot sent
        /// `None` before first fetch.
        latest_snapshot: watch::Receiver<Option<NetworkSnapshot>>,
        handle: JoinHandle<()>,
    },
}

struct Sockets {
    netlink: rtnetlink::Handle,
    nl80211: wl_nl80211::Nl80211Handle,
}

impl Client {
    pub(super) fn new() -> Self {
        Self::Stopped(BroadcastChannel::new(8))
    }

    fn tx(&self) -> &broadcast::Sender<NetworkSnapshot> {
        match self {
            Client::Stopped(channel) => channel,
            Client::Started { channel, .. } => channel,
        }
    }
}

impl super::Client for Client {
    type State = NetworkSnapshot;
    type Event = NetworkSnapshot;
    type Error = Error;

    fn is_started(&self) -> bool {
        matches!(self, Self::Started { .. })
    }

    async fn start(self) -> Result<Self, Self::Error> {
        let Self::Stopped(channel) = self else {
            return Ok(self);
        };

        let (connection, netlink, mut messages) = rtnetlink::new_multicast_connection(&[
            MulticastGroup::Link,
            MulticastGroup::Ipv4Ifaddr,
            MulticastGroup::Ipv4Route,
            MulticastGroup::Ipv6Ifaddr,
            MulticastGroup::Ipv6Route,
        ])
        .map_err(Error::Socket)?;

        // Connecting to or leaving a wifi network toggles the carrier, which arrives as a link event.
        // No nl80211 events are therefore needed.
        let (nl80211_connection, nl80211, _) =
            wl_nl80211::new_connection().map_err(Error::Socket)?;

        let sockets = Sockets { netlink, nl80211 };
        let (latest_snapshot_tx, latest_snapshot) = watch::channel(None);

        let handle = spawn({
            let tx = channel.clone();

            async move {
                // state() relies on it being dropped when loop ends
                let watch_changes = async move {
                    let mut bandwidth_meter = BandwidthMeter::default();
                    let mut poll = tokio::time::interval(POLL_INTERVAL);
                    poll.set_missed_tick_behavior(MissedTickBehavior::Delay);

                    loop {
                        let is_poll = tokio::select! {
                            message = messages.next() => {
                                // full receive buffer arrives as message,
                                // so the stream only ends on an unrecoverable socket error.
                                if message.is_none() {
                                    error!("Netlink event stream ended, network modules stop updating");
                                    break;
                                }
                                // A single change usually arrives as a burst of messages
                                while messages.try_recv().is_ok() {}
                                false
                            }
                            _ = poll.tick() => true,
                        };

                        let (mut snapshot, byte_counters) = match fetch_snapshot(&sockets).await {
                            Ok(fetched) => fetched,
                            Err(err) => {
                                error!("Failed to fetch network state: {err}");
                                continue;
                            }
                        };

                        // rate is sampled between two polls
                        // rather than over the few milliseconds between two bursts of events.
                        if is_poll {
                            bandwidth_meter.measure(byte_counters);
                        }
                        bandwidth_meter.fill_in_bandwidth(&mut snapshot);

                        let is_new = latest_snapshot_tx.send_if_modified(|latest| {
                            if latest.as_ref() == Some(&snapshot) {
                                return false;
                            }
                            *latest = Some(snapshot.clone());
                            true
                        });
                        if is_new {
                            debug!("Sending network snapshot: {snapshot:?}");
                            tx.send_expect(snapshot);
                        }
                    }
                };

                tokio::join!(connection, nl80211_connection, watch_changes);
            }
        });

        Ok(Self::Started {
            channel,
            latest_snapshot,
            handle,
        })
    }

    async fn stop(self) -> Result<Self, Self::Error> {
        stop_basic!(self)
    }

    async fn state(&self) -> super::Result<Self::State, Self::Error> {
        let Self::Started {
            latest_snapshot, ..
        } = self
        else {
            return Err(super::Error::InvalidState);
        };

        // waits for the first fetch
        let mut latest_snapshot = latest_snapshot.clone();
        let snapshot = latest_snapshot
            .wait_for(Option::is_some)
            .await
            .map_err(|_| super::Error::InvalidState)?;
        Ok(snapshot.clone().expect("`wait_for` waited for a snapshot"))
    }

    fn subscribe(&self) -> broadcast::Receiver<Self::Event> {
        self.tx().subscribe()
    }
}

register_fallible_client!(Client, network);
