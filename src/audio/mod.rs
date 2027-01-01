//! Native playlist editor. Playback snapshots the selected playlist so
//! reordering, editing or deleting a cue cannot retarget a live deck.
use super::*;
use freeshow_media::Control;
#[path = "../api/playlist.rs"]
mod api_playlist;
#[path = "../api/playback/mod.rs"]
mod playback;
pub(crate) use playback::{Access as PlaybackAccess, Start as PlaybackStart};
mod browse;
mod deck;
mod effects;
mod interchange;
mod model;
mod panel;
#[cfg(test)]
mod tests;
use deck::Deck;
pub(crate) use deck::Mixer;
use model::{Cue as TrackCue, Lists, Playlist, millis, seconds};

const SETTINGS_LIMIT: usize = 8 * 1024 * 1024;
fn read() -> Result<Lists> {
    let path = home().join("audioPlaylists.json");
    if !path.exists() {
        return Ok(Lists::new());
    }
    ensure!(
        path.metadata()?.len() <= SETTINGS_LIMIT as u64,
        "Playlists file exceeds 8 MiB"
    );
    let mut lists: Lists = serde_json::from_slice(&std::fs::read(path)?)?;
    ensure!(lists.len() <= 256, "Too many playlists");
    for list in lists.values_mut() {
        list.prepare()?;
    }
    Ok(lists)
}
#[derive(Clone, Copy, Debug)]
enum Button {
    Import,
    Browse(browse::Action),
    Fx(effects::Action),
    Switch(isize),
    New,
    Save,
    Delete,
    Shuffle,
    Auto,
    Loop,
    Append(usize),
    AppendAll,
    Select(usize),
    Update,
    Duplicate(usize),
    Shift(usize, isize),
    Remove(usize),
    Target(usize),
    Play(Option<usize>),
    Deck(usize, Transport),
}
#[derive(Clone, Copy, Debug)]
enum Transport {
    Pause,
    Next,
    Previous,
    Seek(i64),
    Volume(i16),
    Mute,
    Fade,
    Stop,
}

pub(super) struct Library {
    epoch: Instant,
    paint: Instant,
    lists: Lists,
    key: String,
    target: usize,
    selected: Option<usize>,
    effects: Option<effects::Panel>,
    browser: Option<browse::Browser>,
    confirm: bool,
    load_error: Option<String>,
    name: Field,
    volume: Field,
    cross: Field,
    query: Field,
    title: Field,
    start: Field,
    end: Field,
    fade_in: Field,
    fade_out: Field,
    level: Field,
    _listener: Subscription,
}
impl Library {
    pub(super) fn new(w: &mut Window, cx: &mut Context<Desk>) -> Self {
        let (mut lists, load_error) = match read() {
            Ok(l) => (l, None),
            Err(e) => (Lists::new(), Some(e.to_string())),
        };
        if lists.is_empty() {
            lists.insert(
                id(),
                Playlist {
                    name: "Playlist 1".into(),
                    ..Default::default()
                },
            );
        }
        let key = lists.keys().next().unwrap().clone();
        let list = &lists[&key];
        let query = field("", "Search files and cues", 1, w, cx);
        let listener = cx.subscribe(&query, |_, _, _: &gpui_component::input::InputEvent, cx| {
            cx.notify()
        });
        Self {
            epoch: Instant::now(),
            paint: Instant::now(),
            name: field(&list.name, "Playlist name", 1, w, cx),
            volume: field(&list.level().to_string(), "Volume", 1, w, cx),
            cross: field(&seconds(list.cross_ms()), "Crossfade", 1, w, cx),
            lists,
            key,
            selected: None,
            effects: None,
            browser: None,
            target: 0,
            confirm: false,
            load_error,
            query,
            title: field("", "Cue name", 1, w, cx),
            start: field("0", "In", 1, w, cx),
            end: field("", "File end", 1, w, cx),
            fade_in: field("0", "Fade in", 1, w, cx),
            fade_out: field("0", "Fade out", 1, w, cx),
            level: field("100", "Level", 1, w, cx),
            _listener: listener,
        }
    }
    fn now(&self) -> u64 {
        self.epoch.elapsed().as_millis() as u64
    }
    fn current(&self) -> &Playlist {
        &self.lists[&self.key]
    }
    fn save(&mut self, mut lists: Lists, selection: String) -> Result<()> {
        ensure!(
            self.load_error.is_none(),
            "Existing playlist file could not be read"
        );
        ensure!(lists.len() <= 256, "Too many playlists");
        lists
            .get_mut(&selection)
            .ok_or_else(|| anyhow::anyhow!("Playlist missing"))?
            .prepare()?;
        let bytes = serde_json::to_vec_pretty(&lists)?;
        ensure!(bytes.len() <= SETTINGS_LIMIT, "Playlist limit reached");
        save(&home().join("audioPlaylists.json"), &bytes)?;
        self.key = selection;
        self.lists = lists;
        Ok(())
    }
    fn edit(&mut self, f: impl FnOnce(&mut Playlist) -> Result<()>) -> Result<()> {
        let mut lists = self.lists.clone();
        f(lists.get_mut(&self.key).unwrap())?;
        self.save(lists, self.key.clone())
    }
    fn refresh(&mut self, w: &mut Window, cx: &mut Context<Desk>) {
        let list = self.current();
        for (field, v) in [
            (&self.name, list.name.clone()),
            (&self.volume, list.level().to_string()),
            (&self.cross, seconds(list.cross_ms())),
        ] {
            field.update(cx, |f, cx| f.set_value(v, w, cx));
        }
        self.selected = None;
        self.effects = None;
    }
    fn select(&mut self, i: usize, w: &mut Window, cx: &mut Context<Desk>) -> Result<()> {
        let cue = self
            .current()
            .gpui_cues
            .get(i)
            .ok_or_else(|| anyhow::anyhow!("Cue missing"))?;
        for (field, v) in [
            (&self.title, cue.name.clone()),
            (&self.start, seconds(cue.start_ms)),
            (&self.end, cue.end_ms.map(seconds).unwrap_or_default()),
            (&self.fade_in, seconds(cue.fade_in_ms)),
            (&self.fade_out, seconds(cue.fade_out_ms)),
            (&self.level, cue.level.to_string()),
        ] {
            field.update(cx, |f, cx| f.set_value(v, w, cx));
        }
        self.selected = Some(i);
        self.effects = None;
        Ok(())
    }
    fn settings(&self, cx: &App) -> Result<TrackCue> {
        let end = value(&self.end, cx);
        let cue = TrackCue {
            name: value(&self.title, cx).trim().into(),
            effects: self
                .selected
                .and_then(|i| self.current().gpui_cues.get(i))
                .and_then(|cue| cue.effects.clone()),
            start_ms: millis(&value(&self.start, cx))?,
            end_ms: if end.trim().is_empty() {
                None
            } else {
                Some(millis(&end)?)
            },
            fade_in_ms: millis(&value(&self.fade_in, cx))?,
            fade_out_ms: millis(&value(&self.fade_out, cx))?,
            level: value(&self.level, cx).trim().parse()?,
        };
        cue.validate()?;
        Ok(cue)
    }
}

impl Desk {
    pub(super) fn tick_audio(&mut self, cx: &mut Context<Self>) {
        if self.page == "Playlists"
            && self
                .audio
                .effects
                .as_ref()
                .is_some_and(effects::Panel::busy)
            && self.audio.paint.elapsed() >= Duration::from_millis(250)
        {
            self.audio.paint = Instant::now();
            cx.notify();
        }
        if !self.player.1.running() {
            return;
        }
        if let Some(note) = self.player.1.tick(self.audio.now(), self.locked) {
            self.status = note;
            cx.notify();
        }
        if (self.page == "Playlists" || self.drawer == "Audio")
            && (self.audio.paint.elapsed() >= Duration::from_millis(120)
                || !self.player.1.running())
        {
            self.audio.paint = Instant::now();
            cx.notify();
        }
    }
    fn playlist_action(
        &mut self,
        button: Button,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        let a = &mut self.audio;
        if !matches!(button, Button::Delete) {
            a.confirm = false;
        }
        match button {
            Button::Browse(action) => return self.browse_playlists(action, w, cx),
            Button::Fx(op) => return self.cue_effect_action(op, w, cx),
            Button::Import => {
                self.handle(Open("Audio"), w, cx);
                return Ok(());
            }
            Button::Switch(n) => {
                let i = a.lists.keys().position(|k| k == &a.key).unwrap() as isize;
                let index = (i + n).rem_euclid(a.lists.len() as isize) as usize;
                a.key = a.lists.keys().nth(index).unwrap().clone();
                a.refresh(w, cx);
            }
            Button::New => {
                let mut lists = a.lists.clone();
                let key = id();
                lists.insert(
                    key.clone(),
                    Playlist {
                        name: format!("Playlist {}", lists.len() + 1),
                        ..Default::default()
                    },
                );
                a.save(lists, key)?;
                a.refresh(w, cx);
            }
            Button::Delete => {
                if !a.confirm {
                    a.confirm = true;
                    return Ok(());
                }
                a.confirm = false;
                let mut lists = a.lists.clone();
                lists.remove(&a.key);
                if lists.is_empty() {
                    lists.insert(id(), Playlist::default());
                }
                let key = lists.keys().next().unwrap().clone();
                a.save(lists, key)?;
                a.refresh(w, cx);
            }
            Button::Save | Button::Loop | Button::Auto | Button::Shuffle => {
                let name = value(&a.name, cx).trim().to_owned();
                let level = value(&a.volume, cx).trim().parse::<u8>()?;
                let cross = millis(&value(&a.cross, cx))?;
                a.edit(|list| {
                    list.name = name;
                    list.volume = level as f64 / 100.;
                    list.crossfade = cross as f64 / 1000.;
                    match button {
                        Button::Loop => list.looping = !list.looping,
                        Button::Auto => list.auto_next = !list.auto_next,
                        Button::Shuffle => {
                            list.mode = if list.mode == "shuffle" {
                                "default"
                            } else {
                                "shuffle"
                            }
                            .into()
                        }
                        _ => {}
                    }
                    Ok(())
                })?;
                if !self.locked {
                    let list = a.current();
                    for d in self
                        .player
                        .1
                        .decks
                        .iter_mut()
                        .flatten()
                        .filter(|v| v.id == a.key)
                    {
                        d.list.auto_next = list.auto_next;
                        d.list.looping = list.looping;
                        d.list.crossfade = list.crossfade;
                        d.list.name = list.name.clone();
                        if matches!(button, Button::Save) {
                            d.control(Control::Volume(level))?;
                        }
                    }
                }
            }
            Button::Append(i) => {
                let path = self
                    .selection
                    .project
                    .audio
                    .get(i)
                    .ok_or_else(|| anyhow::anyhow!("Audio unavailable"))?
                    .clone();
                a.edit(|l| {
                    l.insert(path);
                    Ok(())
                })?;
            }
            Button::AppendAll => {
                let needle = value(&a.query, cx).trim().to_lowercase();
                a.edit(|l| {
                    for path in &self.selection.project.audio {
                        if model::matches(path, "", &needle) {
                            ensure!(l.songs.len() < model::LIMIT, "Playlist full");
                            l.insert(path.clone());
                        }
                    }
                    Ok(())
                })?;
            }
            Button::Select(i) => a.select(i, w, cx)?,
            Button::Update => {
                let i = a.selected.ok_or_else(|| anyhow::anyhow!("Select a cue"))?;
                let cue = a.settings(cx)?;
                a.edit(|l| {
                    *l.gpui_cues
                        .get_mut(i)
                        .ok_or_else(|| anyhow::anyhow!("Cue missing"))? = cue;
                    Ok(())
                })?;
                a.selected = None;
                a.effects = None;
            }
            Button::Duplicate(i) | Button::Shift(i, _) | Button::Remove(i) => {
                a.edit(|l| {
                    ensure!(i < l.songs.len(), "Cue unavailable");
                    match button {
                        Button::Shift(_, n) => l.shift(i, n)?,
                        Button::Duplicate(_) => {
                            l.songs.insert(i + 1, l.songs[i].clone());
                            l.gpui_cues.insert(i + 1, l.gpui_cues[i].clone());
                        }
                        _ => {
                            l.songs.remove(i);
                            l.gpui_cues.remove(i);
                        }
                    }
                    Ok(())
                })?;
                a.selected = None;
                a.effects = None;
            }
            Button::Target(n) => a.target = n,
            Button::Play(index) => {
                ensure!(!self.locked, "Output is locked");
                let list = a.current().clone();
                ensure!(!list.songs.is_empty(), "Add audio to this playlist first");
                let seed = uuid::Uuid::new_v4().as_u128() as u64;
                let first = index.unwrap_or_else(|| {
                    if list.mode == "shuffle" {
                        seed as usize % list.songs.len()
                    } else {
                        0
                    }
                });
                let slot = &mut self.player.1.decks[a.target];
                let deck = Deck::play(
                    a.key.clone(),
                    list,
                    first,
                    a.now(),
                    seed,
                    self.routing.deck(a.target)?,
                    slot.as_mut(),
                )?;
                *slot = Some(deck);
            }
            Button::Deck(n, cmd) => {
                ensure!(!self.locked, "Output is locked");
                let slot = &mut self.player.1.decks[n];
                let deck = slot
                    .as_mut()
                    .ok_or_else(|| anyhow::anyhow!("No playlist playing"))?;
                match cmd {
                    Transport::Pause => deck.control(Control::Pause(!deck.paused))?,
                    Transport::Next | Transport::Previous => {
                        deck.step(matches!(cmd, Transport::Previous))?
                    }
                    Transport::Seek(ms) => {
                        deck.control(Control::Seek(deck.position().0.saturating_add_signed(ms)))?
                    }
                    Transport::Volume(delta) => deck.control(Control::Volume(
                        (deck.volume() as i16 + delta).clamp(0, 100) as u8,
                    ))?,
                    Transport::Mute => deck.control(Control::Mute(!deck.muted))?,
                    Transport::Fade => deck.fade(deck.list.cross_ms().max(1000)),
                    Transport::Stop => *slot = None,
                }
            }
        }
        Ok(())
    }
}
