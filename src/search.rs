//! Search only the active service. Keep the live cue independent of the search
//! selection, and never store another copy of a large project for indexing.
use super::*;
use gpui_component::input::InputEvent;
mod cache;
use cache::Cache;

pub struct Finder {
    pub query: Field,
    cache: Cache,
    _events: Subscription,
    work: Option<Task<()>>,
    pub results: Vec<(usize, usize)>,
    pub pending: bool,
    pub active: bool,
    accept: bool,
    revision: u64,
}
impl Finder {
    pub fn new(w: &mut Window, cx: &mut Context<Desk>) -> Self {
        let query = field("", "Search…", 1, w, cx);
        let events = cx.subscribe_in(&query, w, |d, _, evt: &InputEvent, w, cx| match evt {
            InputEvent::Change => {
                d.close_show_tags();
                if d.drawer != "Shows" && d.pool.active() {
                    d.pool.reset();
                }
                d.drawer = "Shows";
                d.find(w, cx);
            }
            InputEvent::PressEnter { .. } if d.drawer == "Shows" => {
                if d.finder.pending {
                    d.finder.accept = true;
                } else if let Some(&(i, n)) = d.finder.results.first() {
                    d.handle(Locate(i, n), w, cx);
                }
            }
            _ => (),
        });
        Self {
            query,
            cache: Cache::default(),
            _events: events,
            work: None,
            results: vec![],
            pending: false,
            active: false,
            accept: false,
            revision: 0,
        }
    }
}
impl Desk {
    pub fn find(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let text = value(&self.finder.query, cx);
        let scope = self.organization.filter.scope(self.project());
        let tags = self.show_tag_scope();
        let f = &mut self.finder;
        f.work = None;
        f.accept = false;
        f.results.clear();
        f.revision = f.revision.wrapping_add(1);
        f.active = scope.is_some() || tags.filtered() || !text.trim().is_empty();
        f.pending = f.active;
        cx.notify();
        let mut cache = std::mem::take(&mut f.cache);
        if !f.pending {
            return;
        }
        let rev = f.revision;
        let shows = self.selection.project.shows.clone();
        f.work = Some(cx.spawn_in(w, async move |this, cx| {
            Timer::after(Duration::from_millis(90)).await;
            let (hits, cache) = cx
                .background_executor()
                .spawn(async move {
                    let hits = matches_tagged(&shows, &text, scope.as_ref(), &tags, &mut cache);
                    (hits, cache)
                })
                .await;
            let _ = this.update_in(cx, |d, w, cx| {
                if d.finder.revision != rev {
                    return;
                }
                d.finder.cache = cache;
                d.finder.pending = false;
                d.finder.results = hits;
                if d.finder.accept
                    && d.drawer == "Shows"
                    && let Some(&(i, n)) = d.finder.results.first()
                {
                    d.handle(Locate(i, n), w, cx);
                }
                cx.notify();
            });
        }));
    }
}
// Titles rank first. A lyric or note hit points at the first occurrence of a
// linked slide. Different layouts of the same source remain distinct shows.
#[cfg(test)]
fn matches_in(shows: &[Arc<Show>], q: &str) -> Vec<(usize, usize)> {
    matches_scoped(shows, q, None, &mut Cache::default())
}
#[cfg(test)]
fn matches_scoped(
    shows: &[Arc<Show>],
    q: &str,
    scope: Option<&crate::organization::Scope>,
    cache: &mut Cache,
) -> Vec<(usize, usize)> {
    matches_tagged(shows, q, scope, &Default::default(), cache)
}
fn matches_tagged(
    shows: &[Arc<Show>],
    q: &str,
    scope: Option<&crate::organization::Scope>,
    tags: &crate::catalog::tags::Scope,
    cache: &mut Cache,
) -> Vec<(usize, usize)> {
    cache.refresh(shows);
    let query = q.to_lowercase();
    let words = query.split_whitespace().take(32).collect::<Vec<_>>();
    let mut exact = vec![];
    let mut details = vec![];
    for (i, show) in shows.iter().enumerate() {
        if scope.is_some_and(|filter| !filter.matches(show)) || !tags.matches(show) {
            continue;
        }
        if words.is_empty() {
            exact.push((i, 0));
            continue;
        }
        let name = show.name().to_lowercase();
        if words.iter().all(|w| name.contains(w)) {
            exact.push((i, 0));
            continue;
        }
        let mut header = name;
        tags.extend(show, &mut header);
        for key in [
            "author",
            "copyright",
            "CCLI",
            "ccli",
            "title",
            "artist",
            "publisher",
        ] {
            header.push(' ');
            header.push_str(&string(&show.data["meta"][key]).to_lowercase());
        }
        let rest = words
            .iter()
            .filter(|w| !header.contains(**w))
            .copied()
            .collect::<Vec<_>>();
        if rest.is_empty() {
            details.push((i, 0));
            continue;
        }
        cache.scan(show, |n, line| {
            if rest.iter().all(|w| line.contains(w)) {
                details.push((i, n));
            }
        });
    }
    exact.extend(details);
    exact
}
#[cfg(test)]
mod tests {
    use super::{Arc, Show, json, matches_in};
    #[test]
    fn repeated_slides_titles_notes_and_author() {
        let mut a = Show::new("One", &[("Start", "Hello"), ("Verse", "École du matin")]);
        a.data["meta"]["author"] = json!("Zoë");
        let id = a.cues[1].id.clone();
        a.data["slides"][id]["notes"] = json!("Stage right");
        let link = a.order()[1].clone();
        a.order().push(link);
        a.compile().unwrap();
        let b = Show::new("École", &[("Intro", "Welcome")]);
        let shows = [Arc::new(a), Arc::new(b)];
        assert_eq!(matches_in(&shows, "ÉCOLE"), [(1, 0), (0, 1)]);
        assert_eq!(matches_in(&shows, "ZoË   matin"), [(0, 1)]);
        assert_eq!(matches_in(&shows, "one STAGE"), [(0, 1)]);
        assert!(matches_in(&shows, "missing").is_empty());
    }
}

#[cfg(test)]
mod measurements;
