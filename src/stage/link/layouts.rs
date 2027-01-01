//! The legacy SWITCH action addresses a connected stage client. Never route
//! it through the local display assignment or change the designer's book.
use super::{Mode, Panel, mirror};
use crate::{
    Desk, V, json,
    stage::{
        Cache, Snapshot,
        layout::{Book, Layout},
    },
};
use anyhow::{Context as _, Result, ensure};
use std::{
    collections::BTreeMap,
    sync::{Arc, Weak},
    time::Instant,
};

#[derive(Debug, PartialEq)]
pub(crate) struct PeerLayoutRequest(String);
impl PeerLayoutRequest {
    pub(crate) fn parse(data: &V) -> Result<Self> {
        let id = data["id"]
            .as_str()
            .context("Choose a saved stage layout ID")?;
        ensure!(
            data["action"] == "id_select_stage_layout"
                && data.as_object().is_some_and(|o| o.len() == 2)
                && id.len() == 32
                && id.bytes().all(|b| b.is_ascii_hexdigit()),
            "Expected one saved stage layout ID"
        );
        Ok(Self(id.to_owned()))
    }
}

#[derive(Clone, Debug)]
pub enum PeerControl {
    Menu,
    Review(String),
    Cancel,
    Approve(String),
    Revoke(String),
    Original,
    Reset,
}

struct Grant {
    layout: Weak<Layout>,
    approved: Instant,
}
#[derive(Default)]
pub(in crate::stage) struct Access {
    session: u64,
    pub open: bool,
    pub review: Option<String>,
    grants: BTreeMap<String, Grant>,
    pub selected: Option<String>,
}

fn eligible<'a>(book: &'a Book, key: &str) -> Option<&'a Arc<Layout>> {
    book.pinned(key)
        .filter(|layout| layout.items.iter().any(mirror::supported))
}

impl Access {
    fn bind(&mut self, session: Option<u64>) {
        if session != Some(self.session) {
            *self = Self {
                session: session.unwrap_or_default(),
                ..Default::default()
            };
        }
    }
    pub(in crate::stage) fn permits(&self, book: &Book, key: &str) -> bool {
        let Some(grant) = self.grants.get(key) else {
            return false;
        };
        eligible(book, key).is_some_and(|layout| grant.layout.ptr_eq(&Arc::downgrade(layout)))
    }
    fn active<'a>(&self, book: &'a Book) -> Option<&'a Arc<Layout>> {
        let key = self.selected.as_deref()?;
        self.permits(book, key).then(|| book.pinned(key)).flatten()
    }
    fn apply(&mut self, book: &Book, op: PeerControl) -> Result<()> {
        use PeerControl::*;
        match op {
            Menu => {
                self.open = !self.open;
                self.review = None;
            }
            Original => self.selected = None,
            Reset => {
                self.grants.clear();
                self.review = None;
                self.selected = None;
            }
            Revoke(key) => {
                self.grants.remove(&key);
                if self.selected.as_ref() == Some(&key) {
                    self.selected = None;
                }
            }
            Cancel => self.review = None,
            Review(key) => {
                ensure!(
                    self.open && eligible(book, &key).is_some(),
                    "Select a saved text layout"
                );
                self.review = Some(key);
            }
            Approve(key) => {
                ensure!(
                    self.open && self.review.as_deref() == Some(key.as_str()),
                    "Review this layout first"
                );
                let layout = eligible(book, &key).context("Missing stage layout")?;
                self.grants.insert(
                    key,
                    Grant {
                        layout: Arc::downgrade(layout),
                        approved: Instant::now(),
                    },
                );
                self.review = None;
            }
        }
        Ok(())
    }
    fn select(
        &mut self,
        book: &Book,
        session: u64,
        key: String,
        queued: Option<Instant>,
    ) -> Result<()> {
        ensure!(
            self.session == session && self.permits(book, &key),
            "Review this peer layout first"
        );
        let approval = self.grants[&key].approved;
        ensure!(
            queued.is_some_and(|t| t >= approval && t <= Instant::now()),
            "Request predates approval"
        );
        self.selected = Some(key);
        Ok(())
    }
}

impl Panel {
    fn hosting(&self) -> bool {
        matches!(self,Self::Live{session,project:Some(_),..}
            if session.connected.is_some()&&session.mirror.host&&session.mirror.mode==Mode::Active)
    }
    pub(super) fn guard_layouts(&mut self, api: Option<u64>) {
        let enabled = self.hosting();
        if let Self::Live { layouts, .. } = self {
            layouts.bind(api.filter(|_| enabled));
        }
    }
}

impl Desk {
    pub(in crate::stage) fn peer_access(&self) -> Option<&Access> {
        if !self.api_running() || self.locked || !self.designer.link.hosting() {
            return None;
        }
        match &self.designer.link {
            Panel::Live { layouts, .. } if layouts.session == self.api_generation() => {
                Some(layouts)
            }
            _ => None,
        }
    }
    pub(super) fn sharing_snapshot(&self) -> Option<Snapshot> {
        let book = &self.designer.book;
        if let Some(layout) = self.peer_access().and_then(|a| a.active(book)) {
            return Some(self.stage_for(layout.clone(), Cache::default()));
        }
        self.stage_snapshot()
    }
    pub(in crate::stage) fn layout_preview(&self, key: &str) -> Result<Snapshot> {
        let layout = eligible(&self.designer.book, key).context("Missing text layout")?;
        let frame = self
            .stage_for(layout.clone(), Cache::default())
            .stage_frame(&self.screen);
        let (layout, sources) = frame.layout()?;
        Ok(Snapshot::linked(
            layout,
            sources,
            Cache::default(),
            Arc::from(""),
        ))
    }
    pub(in crate::stage) fn peer_control(&mut self, op: PeerControl) -> Result<()> {
        self.guard_stage_chat();
        ensure!(
            self.page == "Stage" && self.peer_access().is_some(),
            "Share the stage with a peer and start the local API first"
        );
        if let PeerControl::Approve(key) = &op {
            self.layout_preview(key)?;
        }
        let d = &mut self.designer;
        let Panel::Live { layouts, .. } = &mut d.link else {
            anyhow::bail!("Link ended")
        };
        layouts.apply(&d.book, op)
    }
    pub(crate) fn peer_layout_flags(&self, mut rows: V) -> V {
        let book = &self.designer.book;
        let original = book.active.and_then(|i| book.keys.get(i));
        let active = self.peer_access();
        for row in rows.as_array_mut().into_iter().flatten() {
            let Some(key) = row["id"].as_str() else {
                continue;
            };
            let allowed = active.is_some_and(|a| self.page != "Edit" && a.permits(book, key));
            let shared = active.is_some_and(|a| {
                let selected = a
                    .selected
                    .as_ref()
                    .filter(|k| a.permits(book, k))
                    .or(original);
                selected.is_some_and(|k| k == key)
            });
            row["canSwitchPeer"] = json!(allowed);
            row["peerActive"] = json!(shared);
        }
        rows
    }
    pub(crate) fn api_select_peer_layout(
        &mut self,
        request: PeerLayoutRequest,
        queued: Option<Instant>,
    ) -> Result<()> {
        self.guard_stage_chat();
        ensure!(
            self.page != "Edit" && self.peer_access().is_some(),
            "No active host stage share"
        );
        let session = self.api_generation();
        let d = &mut self.designer;
        let Panel::Live { layouts, .. } = &mut d.link else {
            anyhow::bail!("Link ended")
        };
        layouts.select(&d.book, session, request.0, queued)?;
        self.status = "Controller switched the linked stage layout".into();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::stage::layout::{Item, Kind};
    use mirror::{Choice, Frame, Mirror};
    use std::{borrow::Cow, time::Duration};

    fn book() -> Book {
        let mut b = Book {
            active: Some(0),
            ..Default::default()
        };
        for (name, kind) in [
            ("Original", Kind::Label),
            ("Next", Kind::Label),
            ("Hidden", Kind::Label),
            ("Camera", Kind::Output),
            ("Chat", Kind::Chat),
        ] {
            let mut item = Item::new(kind);
            item.label = format!("{name} cue");
            item.visible = name != "Hidden";
            b.layouts.push(Arc::new(Layout {
                name: name.into(),
                items: vec![item],
                ..Default::default()
            }));
        }
        b.assign_keys();
        b
    }
    fn approve(b: &Book, key: &str) -> Access {
        let mut a = Access::default();
        a.bind(Some(42));
        for op in [
            PeerControl::Menu,
            PeerControl::Review(key.into()),
            PeerControl::Approve(key.into()),
        ] {
            a.apply(b, op).unwrap();
        }
        a
    }

    #[test]
    fn controller_ids_are_explicit_and_never_local_output_selectors() {
        let id = &book().keys[1];
        let action = "id_select_stage_layout";
        let request = json!({"action":action,"id":id});
        assert_eq!(PeerLayoutRequest::parse(&request).unwrap().0, *id);
        for bad in [
            json!({"action":action,"id":"default"}),
            json!({"action":action,"id":"follow"}),
            json!({"action":action,"id":"../layout"}),
            json!({"action":action,"id":"x".repeat(32)}),
            json!({"action":action,"id":2}),
            json!({"action":action,"stageLayoutId":id}),
            json!({"action":action,"id":id,"outputId":"stage"}),
            json!({"action":"change_stage_output_layout","id":id}),
        ] {
            assert!(PeerLayoutRequest::parse(&bad).is_err(), "{bad}");
        }
    }
    #[test]
    fn review_only_accepts_saved_layouts_with_visible_text() {
        let b = book();
        let mut a = Access::default();
        a.bind(Some(42));
        assert!(a.apply(&b, PeerControl::Review(b.keys[1].clone())).is_err());
        a.apply(&b, PeerControl::Menu).unwrap();
        for key in &b.keys[2..] {
            assert!(a.apply(&b, PeerControl::Review(key.clone())).is_err());
        }
        a.apply(&b, PeerControl::Review(b.keys[1].clone())).unwrap();
        assert!(
            a.apply(&b, PeerControl::Approve(b.keys[0].clone()))
                .is_err()
        );
        a.apply(&b, PeerControl::Cancel).unwrap();
        assert!(
            a.apply(&b, PeerControl::Approve(b.keys[1].clone()))
                .is_err()
        );
        assert!(!a.permits(&b, &b.keys[1]));
    }
    #[test]
    fn fresh_session_and_review_are_required_even_if_layout_id_is_reused() {
        let mut b = book();
        let key = b.keys[1].clone();
        let stale = Instant::now() - Duration::from_secs(2);
        let mut a = approve(&b, &key);
        for (session, time) in [(41, Some(Instant::now())), (42, Some(stale)), (42, None)] {
            assert!(a.select(&b, session, key.clone(), time).is_err());
        }
        assert!(
            a.select(&b, 42, b.keys[0].clone(), Some(Instant::now()))
                .is_err()
        );
        a.select(&b, 42, key.clone(), Some(Instant::now())).unwrap();
        assert!(a.active(&b).is_some());
        b.layouts[1] = Arc::new((*b.layouts[1]).clone());
        assert!(!a.permits(&b, &key));
        assert!(a.active(&b).is_none());
        let mut a = approve(&b, &key);
        a.bind(Some(43));
        assert!(!a.permits(&b, &key));
        let mut a = approve(&b, &key);
        a.bind(None);
        assert!(!a.permits(&b, &key));
    }
    #[test]
    fn only_guest_frame_changes_and_revocation_returns_to_the_original_offer() {
        let b = book();
        let key = b.keys[1].clone();
        let mut a = approve(&b, &key);
        let mut host = Mirror::new(true);
        let mut guest = Mirror::new(false);
        host.choose(Choice::Review).unwrap();
        guest
            .receive(host.choose(Choice::Offer).unwrap().unwrap())
            .unwrap();
        host.receive(guest.choose(Choice::Follow).unwrap().unwrap())
            .unwrap();
        let now = Instant::now();
        let mut send = |a: &Access, n: u64| {
            let active = &b.layouts[b.active.unwrap()];
            let layout = a.active(&b).unwrap_or(active);
            let frame = Frame::capture(layout, |_, item| Cow::Borrowed(&item.label));
            guest
                .receive(
                    host.prepare(now + Duration::from_secs(n), frame)
                        .unwrap()
                        .unwrap(),
                )
                .unwrap();
            guest.received.as_ref().unwrap().items[0].label.clone()
        };
        assert_eq!(send(&a, 0), "Original cue");
        a.select(&b, 42, key.clone(), Some(Instant::now())).unwrap();
        assert_eq!(send(&a, 1), "Next cue");
        assert_eq!(b.active, Some(0));
        assert_eq!(b.layouts[0].items[0].label, "Original cue");
        a.apply(&b, PeerControl::Revoke(key.clone())).unwrap();
        assert_eq!(send(&a, 2), "Original cue");
        assert!(a.select(&b, 42, key, Some(Instant::now())).is_err());
    }
}
