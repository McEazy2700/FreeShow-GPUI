//! Memory-only local operator chat. User strings never become commands, URLs,
//! markup, element IDs, presentation content, log messages or disk paths.
use super::wire::{Delivery, Event, Waiter};
use anyhow::{Context as _, Result, ensure};
use serde_json::{Value as V, json};
use std::{
    collections::VecDeque,
    time::{Duration, Instant},
};
mod view;
pub(super) use view::Chat;
#[cfg(test)]
mod network;
#[cfg(test)]
mod tests;

const LIMIT: usize = 80;
const TEXT: usize = 2048;
struct Entry {
    key: u64,
    id: String,
    sender: String,
    text: String,
    outgoing: bool,
    timestamp: i64,
    options: Vec<String>,
    response: Option<(String, i64)>,
    waiter: Option<Waiter>,
}
impl Entry {
    fn expired(&self, now: Instant) -> bool {
        self.waiter.as_ref().is_some_and(|w| now >= w.until)
    }
}
fn plain(s: &str, bytes: usize, multiline: bool) -> Result<String> {
    ensure!(
        s.len() <= bytes && !s.trim().is_empty(),
        "Empty or oversized chat field"
    );
    ensure!(s.chars().all(|c| {
        (multiline && c=='\n') || (!c.is_control() && !matches!(c,'\u{2028}'..='\u{202e}'|'\u{2066}'..='\u{2069}'|'\u{200e}'|'\u{200f}'))
    }),"Invalid chat character");
    if multiline {
        ensure!(s.lines().count() <= 12, "Use at most twelve lines");
    }
    Ok(s.trim().to_owned())
}

fn incoming(v: &V, waiter: Option<Waiter>) -> Result<Entry> {
    let fields = v.as_object().context("Missing chat data")?;
    ensure!(
        v["action"] == "send_chat_message"
            && fields
                .keys()
                .all(|k| matches!(k.as_str(), "action" | "id" | "text" | "sender" | "options")),
        "Only plain chat messages and options are supported"
    );
    let text = plain(v["text"].as_str().context("Missing chat text")?, TEXT, true)?;
    let id = match v.get("id") {
        Some(value) => {
            let id = value.as_str().context("Invalid message ID")?;
            ensure!(
                !id.is_empty()
                    && id.len() <= 128
                    && id
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b"-._:".contains(&b)),
                "Invalid message ID"
            );
            id.to_owned()
        }
        None => crate::id(),
    };
    let sender = match v.get("sender") {
        Some(s) => plain(s.as_str().context("Invalid sender")?, 80, false)?,
        None => "External".into(),
    };
    let mut options = vec![];
    if let Some(opts) = v.get("options") {
        let opts = opts.as_array().context("Expected a list of choices")?;
        ensure!(opts.len() <= 8, "Use up to eight choices");
        for o in opts {
            let label = plain(o.as_str().context("Choices must be text")?, 96, false)?;
            ensure!(!options.contains(&label), "Duplicate chat choice");
            options.push(label);
        }
    }
    ensure!(waiter.is_none() || !options.is_empty(), "Missing choices");
    Ok(Entry {
        key: 0,
        id,
        sender,
        text,
        outgoing: false,
        timestamp: chrono::Utc::now().timestamp_millis(),
        options,
        response: None,
        waiter,
    })
}

#[derive(Default)]
struct Log {
    entries: VecDeque<Entry>,
    unread: usize,
    last_received: Option<Instant>,
}
impl Log {
    fn push(&mut self, mut entry: Entry) {
        // A delayed UI event from before Clear or Stop may never answer
        // a different question, even if a sender reuses a message ID.
        use std::sync::atomic::{AtomicU64, Ordering};
        static NEXT: AtomicU64 = AtomicU64::new(1);
        entry.key = NEXT.fetch_add(1, Ordering::Relaxed);
        if self.entries.len() == LIMIT {
            self.entries.pop_back(); // also cancels a pending REST response
        }
        self.entries.push_front(entry);
    }
    fn receive(&mut self, v: &V, waiter: Option<Waiter>, visible: bool, now: Instant) -> Result<V> {
        ensure!(
            self.last_received
                .is_none_or(|t| now.saturating_duration_since(t) >= Duration::from_millis(150)),
            "Chat is busy"
        );
        let entry = incoming(v, waiter)?;
        ensure!(
            !self.entries.iter().any(|m| m.id == entry.id),
            "Duplicate message ID"
        );
        let ack = json!({"id":entry.id,"status":"received"});
        self.push(entry);
        self.last_received = Some(now);
        self.unread = if visible {
            0
        } else {
            (self.unread + 1).min(LIMIT)
        };
        Ok(ack)
    }
    fn send(&mut self, text: &str, publish: impl FnOnce(Event) -> Delivery) -> Result<Delivery> {
        let entry = Entry {
            key: 0,
            id: crate::id(),
            sender: "FreeShow".into(),
            text: plain(text, TEXT, true)?,
            timestamp: chrono::Utc::now().timestamp_millis(),
            outgoing: true,
            options: vec![],
            response: None,
            waiter: None,
        };
        let result = publish(Event::Message(
            json!({"id":entry.id,"sender":entry.sender,"direction":"outgoing","text":entry.text,"timestamp":entry.timestamp}),
        ));
        ensure!(
            result.accepted > 0,
            "No authenticated WebSocket client accepted this message"
        );
        self.push(entry);
        Ok(result)
    }
    fn respond(
        &mut self,
        key: u64,
        index: usize,
        now: Instant,
        publish: impl FnOnce(Event) -> Delivery,
    ) -> Result<Delivery> {
        let entry = self
            .entries
            .iter_mut()
            .find(|m| m.key == key)
            .context("Message expired")?;
        ensure!(
            !entry.outgoing && entry.response.is_none() && !entry.expired(now),
            "This prompt is closed"
        );
        let value = entry.options.get(index).context("Missing choice")?;
        let at = chrono::Utc::now().timestamp_millis();
        let response =
            json!({"messageId":entry.id,"sender":entry.sender,"value":value,"timestamp":at});
        let mut sent = publish(Event::Response(response.clone()));
        if let Some(waiter) = &entry.waiter {
            sent.clients += 1;
            if waiter.answer.try_send(response).is_ok() {
                sent.accepted += 1;
            }
        }
        ensure!(
            sent.accepted > 0,
            "No authenticated client accepted this reply"
        );
        entry.response = Some((value.clone(), at));
        entry.waiter = None;
        Ok(sent)
    }
    fn history(&self) -> V {
        let mut unread = self.unread;
        let mut items = Vec::with_capacity(self.entries.len());
        for e in &self.entries {
            let read = e.outgoing || unread == 0;
            if !read {
                unread -= 1;
            }
            let mut item = json!({"id":e.id,"direction":if e.outgoing{"outgoing"}else{"incoming"},"sender":e.sender,"text":e.text,"timestamp":e.timestamp,"read":read});
            if !e.options.is_empty() {
                item["options"] = json!(e.options);
            }
            if let Some((v, at)) = &e.response {
                item["response"] = json!({"value":v,"timestamp":at});
                item["read"] = json!(true);
            }
            items.push(item);
        }
        items.reverse();
        V::Array(items)
    }
    fn clear(&mut self) {
        self.entries.clear();
        self.unread = 0;
    }
}
