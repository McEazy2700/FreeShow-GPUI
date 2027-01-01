//! WHIP signaling and the native WebRTC sender. Both share the audience
//! review, live window guard and bounded encoder queue with RTMP.
pub(crate) mod http;
mod peer;
use freeshow_media::broadcast::record::live::Packet;
use std::sync::{
    atomic::{AtomicBool, AtomicU64},
    mpsc::Receiver,
};
#[derive(Default)]
pub(crate) struct State {
    pub(crate) stop: AtomicBool,
    pub(crate) ready: AtomicBool,
    pub(crate) sent: AtomicU64,
}
pub(crate) fn publish(
    target: http::Target,
    audio: bool,
    state: &State,
    rx: Receiver<Receiver<Packet>>,
) -> anyhow::Result<()> {
    peer::publish(target, audio, state, rx)
}
