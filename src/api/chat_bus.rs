//! Operator-originated events are ephemeral. Register only after a complete
//! authenticated websocket handshake, without replay to new connections.
use super::{Shared, V, json};
use anyhow::{Result, ensure};
use std::sync::{
    Arc, Mutex,
    atomic::Ordering,
    mpsc::{self, Receiver, SyncSender},
};
use std::time::{Duration, Instant};

pub(in crate::api) const RESPONSE_TIME: Duration = Duration::from_secs(60);

pub(in crate::api) struct Waiter {
    pub until: Instant,
    pub answer: SyncSender<V>,
}

#[derive(Clone)]
pub(in crate::api) enum Event {
    Message(V),
    Response(V),
}
impl Event {
    pub(super) fn encode(self, socket_io: bool) -> String {
        let (name, data) = match self {
            Self::Message(v) => ("chat_message", v),
            Self::Response(v) => ("chat_response", v),
        };
        if socket_io {
            format!("42{}", json!([name, data]))
        } else {
            json!({"action":name,"data":data}).to_string()
        }
    }
}
#[derive(Default)]
pub(super) struct Bus(Mutex<Vec<(usize, SyncSender<Event>)>>);
#[derive(Default, Debug)]
pub(in crate::api) struct Delivery {
    pub accepted: usize,
    pub clients: usize,
}
impl Bus {
    pub(super) fn broadcast(&self, event: Event) -> Delivery {
        let mut report = Delivery::default();
        if let Ok(clients) = self.0.lock() {
            report.clients = clients.len();
            for (_, tx) in clients.iter() {
                if tx.try_send(event.clone()).is_ok() {
                    report.accepted += 1;
                }
            }
        }
        report
    }
}

pub(super) struct Authenticated {
    shared: Arc<Shared>,
    id: usize,
    pub events: Receiver<Event>,
}
impl Authenticated {
    pub(super) fn register(id: usize, shared: &Arc<Shared>) -> Result<Self> {
        let (tx, events) = mpsc::sync_channel(16);
        let mut peers = shared
            .chat
            .0
            .lock()
            .map_err(|_| anyhow::anyhow!("Chat unavailable"))?;
        ensure!(
            !shared.stopped.load(Ordering::Acquire) && peers.len() < super::MAX_CLIENTS,
            "API stopped or busy"
        );
        peers.push((id, tx));
        shared.clients.fetch_add(1, Ordering::AcqRel);
        Ok(Self {
            shared: shared.clone(),
            id,
            events,
        })
    }
}
impl Drop for Authenticated {
    fn drop(&mut self) {
        if let Ok(mut peers) = self.shared.chat.0.lock() {
            peers.retain(|(id, _)| *id != self.id);
        }
        self.shared.clients.fetch_sub(1, Ordering::AcqRel);
    }
}

#[cfg(test)]
mod tests {
    use super::{Arc, Authenticated, Event, Shared, json};
    use std::sync::atomic::Ordering;

    #[test]
    fn full_chat_queue_cannot_block_another_peer_or_replay_to_a_new_session() {
        let shared = Arc::new(Shared::default());
        let slow = Authenticated::register(1, &shared).unwrap();
        let normal = Authenticated::register(2, &shared).unwrap();
        for n in 0..17 {
            let delivery = shared.chat.broadcast(Event::Message(json!({"text":n})));
            assert_eq!(delivery.clients, 2);
            assert_eq!(delivery.accepted, if n < 16 { 2 } else { 1 });
            assert!(normal.events.try_recv().is_ok());
        }
        drop(slow);
        let fresh = Authenticated::register(3, &shared).unwrap();
        assert!(fresh.events.try_recv().is_err());
        drop(fresh);
        drop(normal);
        assert_eq!(shared.clients.load(Ordering::Acquire), 0);
        shared.stopped.store(true, Ordering::Release);
        assert!(Authenticated::register(4, &shared).is_err());
    }
}
