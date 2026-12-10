use super::WifiInfo;
use futures_util::TryStreamExt;
use std::collections::HashMap;
use std::pin::pin;
use tracing::warn;
use wl_nl80211::{Nl80211Attr, Nl80211Error, Nl80211InterfaceType, Nl80211StationInfo};

pub async fn fetch_wifi_info(
    nl80211: &wl_nl80211::Nl80211Handle,
) -> Result<HashMap<u32, WifiInfo>, Nl80211Error> {
    let mut associated = Vec::new();
    // TODO: on a Wi-Fi 7 connection, wl-nl80211 logs a warning for everything it can't parse.
    // spamms the log. Fix this upstream, or filter those warnings.
    let mut wifi_interfaces = pin!(nl80211.interface().get(Vec::new()).execute().await);
    while let Some(message) = wifi_interfaces.try_next().await? {
        let mut index = None;
        let mut is_station = false;
        let mut ssid = None;
        let mut frequency_mhz = None;
        for attribute in message.payload.attributes {
            match attribute {
                Nl80211Attr::IfIndex(i) => index = Some(i),
                Nl80211Attr::IfType(kind) => is_station = kind == Nl80211InterfaceType::Station,
                // The parser always stores the SSID in `SsidRaw`, and only adds `Ssid` when it is valid UTF-8.
                Nl80211Attr::SsidRaw(raw) => {
                    ssid = Some(String::from_utf8_lossy(&raw).into_owned())
                }
                // multi-link (Wi-Fi 7) connection:
                // kernel sends the frequency per link, which wl-nl80211 doesn't parse.
                Nl80211Attr::WiphyFreq(frequency) => frequency_mhz = Some(frequency),
                _ => {}
            }
        }

        // An interface without an SSID isn't connected to a network, duh
        if is_station
            && let Some(index) = index
            && let Some(ssid) = ssid
        {
            associated.push((index, ssid, frequency_mhz));
        }
    }

    let mut wifi_by_index = HashMap::new();
    for (index, ssid, frequency_mhz) in associated {
        let signal_dbm = match access_point_signal_dbm(nl80211, index).await {
            Ok(signal_dbm) => signal_dbm,
            Err(err) => {
                warn!("Failed to fetch the wifi signal of interface {index}: {err}");
                None
            }
        };
        wifi_by_index.insert(
            index,
            WifiInfo {
                ssid,
                signal_dbm,
                signal_strength: signal_dbm.map(signal_strength_percent),
                frequency_mhz,
            },
        );
    }

    Ok(wifi_by_index)
}

async fn access_point_signal_dbm(
    nl80211: &wl_nl80211::Nl80211Handle,
    index: u32,
) -> Result<Option<i32>, Nl80211Error> {
    // In station mode, the only station is the access point.
    let mut stations = pin!(nl80211.station().dump(index).execute().await);
    let Some(station) = stations.try_next().await? else {
        return Ok(None);
    };

    let mut signal = None;
    let mut signal_avg = None;
    for attribute in station.payload.attributes {
        if let Nl80211Attr::StationInfo(infos) = attribute {
            for info in infos {
                match info {
                    Nl80211StationInfo::Signal(dbm) => signal = Some(dbm),
                    Nl80211StationInfo::SignalAvg(dbm) => signal_avg = Some(dbm),
                    _ => {}
                }
            }
        }
    }

    // The average makes the icon flicker less between levels.
    Ok(signal_avg.or(signal).map(i32::from))
}

// Based on the NetworkManager module's scale, so we can reuse default icons.
fn signal_strength_percent(signal_dbm: i32) -> u8 {
    let loss = -40 - signal_dbm.clamp(-100, -40);
    u8::try_from(100 - loss * 100 / 60).expect("percentage fits in u8")
}
