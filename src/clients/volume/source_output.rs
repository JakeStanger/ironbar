use super::{ArcMutVec, Client, Event, HasIndex, PulseObject, Request, VolumeLevels};
use crate::channels::SyncSenderExt;
use crate::lock;
use libpulse_binding::context::Context;
use libpulse_binding::context::introspect::SourceOutputInfo;
use libpulse_binding::context::subscribe::Operation;
use std::sync::{Arc, Mutex};
use tokio::sync::broadcast;
use tracing::{debug, instrument};

#[derive(Debug, Clone)]
pub struct SourceOutput {
    pub index: u32,
    pub desc: Box<str>,
    pub app: Option<Box<str>>,
    pub volume: VolumeLevels,
    pub muted: bool,

    pub can_set_volume: bool,
}

impl From<&SourceOutputInfo<'_>> for SourceOutput {
    fn from(value: &SourceOutputInfo) -> Self {
        let mut desc = value.name.as_ref().map(ToString::to_string);
        let app = value
            .proplist
            .get_str("node.name")
            .or_else(|| value.proplist.get_str("application.process.binary"))
            .or_else(|| value.proplist.get_str("application.name"))
            .map(|s| s.to_lowercase());

        if desc.is_none()
            || desc.as_ref().is_some_and(|s| s.starts_with("audio stream"))
            || desc
                .as_ref()
                .is_some_and(|s| s.starts_with("Playback Stream"))
        {
            desc = app.clone();
        }

        Self {
            index: value.index,
            desc: Box::from(
                desc.unwrap_or_else(|| format!("input {}", value.index))
                    .as_str(),
            ),
            app: app.map(|s| Box::from(s.as_str())),
            muted: value.mute,
            volume: value.volume.into(),
            can_set_volume: value.has_volume && value.volume_writable,
        }
    }
}

impl HasIndex for SourceOutputInfo<'_> {
    fn index(&self) -> u32 {
        self.index
    }
}

impl HasIndex for SourceOutput {
    fn index(&self) -> u32 {
        self.index
    }
}

impl<'a> PulseObject<'a> for SourceOutput {
    type Inner = SourceOutputInfo<'a>;

    #[inline]
    fn add_event(info: Self) -> Event {
        Event::AddOutput(info)
    }
    #[inline]
    fn update_event(info: Self) -> Event {
        Event::UpdateOutput(info)
    }
    #[inline]
    fn remove_event(info: Self) -> Event {
        Event::RemoveOutput(info.index)
    }
}

impl Client {
    #[instrument(level = "trace")]
    pub fn source_outputs(&self) -> ArcMutVec<SourceOutput> {
        self.data.source_outputs.clone()
    }

    #[instrument(level = "trace")]
    pub fn set_output_volume(&self, index: u32, volume_percent: f64) {
        let Some(mut volume_levels) = ({
            let outputs = self.source_outputs();
            lock!(outputs).iter().find_map(|s| {
                if s.index == index {
                    Some(s.volume.clone())
                } else {
                    None
                }
            })
        }) else {
            return;
        };

        volume_levels.set_percent(volume_percent);

        self.req_tx
            .send_expect(Request::SourceOutputVolume(index, volume_levels));
    }

    #[instrument(level = "trace")]
    pub fn set_output_muted(&self, index: u32, muted: bool) {
        self.req_tx
            .send_expect(Request::SourceOutputMuted(index, muted));
    }
}

impl SourceOutput {
    pub(super) fn on_event(
        context: &Arc<Mutex<Context>>,
        outputs: &ArcMutVec<SourceOutput>,
        tx: &broadcast::Sender<Event>,
        op: Operation,
        i: u32,
    ) {
        let introspect = lock!(context).introspect();

        match op {
            Operation::New => {
                debug!("new source output");
                introspect.get_source_output_info(i, {
                    let outputs = outputs.clone();
                    let tx = tx.clone();

                    move |info| Self::add(info, &outputs, &tx)
                });
            }
            Operation::Changed => {
                debug!("source output changed");
                introspect.get_source_output_info(i, {
                    let outputs = outputs.clone();
                    let tx = tx.clone();

                    move |info| Self::update(info, &outputs, &tx)
                });
            }
            Operation::Removed => {
                debug!("source output removed");
                Self::remove(i, outputs, tx);
            }
        }
    }
}
