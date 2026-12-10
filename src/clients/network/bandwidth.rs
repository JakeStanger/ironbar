use super::{Bandwidth, NetworkSnapshot};
use std::collections::HashMap;
use std::time::Instant;

#[derive(Debug, Clone, Copy)]
pub struct ByteCounters {
    pub received: u64,
    pub sent: u64,
}

#[derive(Debug, Default)]
pub struct BandwidthMeter {
    previous: Option<(Instant, HashMap<String, ByteCounters>)>,
    rates: HashMap<String, Bandwidth>,
}

impl BandwidthMeter {
    pub fn measure(&mut self, byte_counters: HashMap<String, ByteCounters>) {
        let now = Instant::now();
        if let Some((previous_at, previous_counters)) = &self.previous {
            let seconds = now.duration_since(*previous_at).as_secs_f64();
            self.rates = byte_counters
                .iter()
                .filter_map(|(name, counters)| {
                    let previous = previous_counters.get(name)?;
                    // A counter goes down when its interface is recreated, or its driver resets it.
                    let received = counters.received.checked_sub(previous.received)?;
                    let sent = counters.sent.checked_sub(previous.sent)?;
                    let bandwidth = Bandwidth {
                        down_bytes_per_second: received as f64 / seconds,
                        up_bytes_per_second: sent as f64 / seconds,
                    };
                    Some((name.clone(), bandwidth))
                })
                .collect();
        }
        self.previous = Some((now, byte_counters));
    }

    pub fn fill_in_bandwidth(&self, snapshot: &mut NetworkSnapshot) {
        for interface in &mut snapshot.interfaces {
            interface.bandwidth = self.rates.get(&interface.name).copied();
        }
    }
}
