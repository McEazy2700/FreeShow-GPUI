#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]
mod library;
mod screen;
mod show;
mod ui;
use anyhow::{Result, ensure};
use gpui::{prelude::*, *};
use gpui_component::{
    Root, Theme, ThemeMode,
    input::{Input, InputState},
};
use library::*;
use screen::*;
use serde_json::{Value as V, json};
use show::*;
use std::{
    path::PathBuf,
    sync::Arc,
    time::{Duration, Instant},
};

#[derive(rust_embed::RustEmbed)]
#[folder = "assets/"]
struct Assets;
impl AssetSource for Assets {
    fn load(&self, path: &str) -> Result<Option<std::borrow::Cow<'static, [u8]>>> {
        if let Some(f) = Self::get(path) {
            Ok(Some(f.data))
        } else {
            gpui_component_assets::Assets.load(path)
        }
    }
    fn list(&self, path: &str) -> Result<Vec<SharedString>> {
        Ok(Self::iter()
            .filter(|p| p.starts_with(path))
            .map(|p| p.into_owned().into())
            .collect())
    }
}
fn row() -> Div {
    div().flex().flex_row().items_center()
}
fn col() -> Div {
    div().flex().flex_col()
}
fn home() -> PathBuf {
    dirs::data_local_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join("FreeShow-GPUI")
}
fn main() {
    let args = std::env::args_os()
        .skip(1)
        .map(PathBuf::from)
        .collect::<Vec<_>>();
    if args.first().is_some_and(|p| p.as_os_str() == "--self-test") {
        let p = Project::example();
        assert_eq!(
            Show::parse(
                &p.shows[1]
                    .export()
                    .map(|b| String::from_utf8(b).unwrap())
                    .unwrap()
            )
            .unwrap()
            .cues
            .len(),
            12
        );
        return;
    }
    Application::new().with_assets(Assets).run(move |cx| {
        gpui_component::init(cx);
        Theme::change(ThemeMode::Dark, None, cx);
        let bounds = Bounds::centered(None, size(px(1260.), px(760.)), cx);
        cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Maximized(bounds)),
                window_min_size: Some(size(px(900.), px(580.))),
                ..Default::default()
            },
            move |w, cx| {
                w.set_window_title("FreeShow GPUI");
                let view = cx.new(|cx| Desk::new(w, cx));
                if !args.is_empty() {
                    view.update(cx, |d, cx| d.import(args, "Shows", w, cx));
                }
                w.on_window_should_close(cx, |_, cx| {
                    cx.quit();
                    true
                });
                cx.new(|cx| Root::new(view, w, cx))
            },
        )
        .expect("open FreeShow");
        cx.activate(true);
    })
}
#[derive(Clone, Debug)]
enum Cmd {
    Page(&'static str),
    Tool(&'static str),
    Drawer(&'static str),
    Menu(&'static str),
    Select(usize),
    Take(usize),
    Move(i32),
    Clear(&'static str),
    Lock,
    Loop,
    ToggleOutput(bool),
    Fullscreen,
    Zoom(i32),
    Layout(String),
    AddLayout,
    Group(String),
    Repeat(usize),
    Add,
    Duplicate,
    Delete,
    Shift(i32),
    New,
    Remove,
    Sort(i32),
    Undo(bool),
    Open(&'static str),
    Save(bool),
    Apply,
    Color(u32),
    Format(&'static str),
    Template(&'static str),
    Image(Option<usize>),
    Audio(usize),
    Overlay(usize),
    AddOverlay,
    StartTimer,
    Planning,
    Search,
    Verse(usize),
    Pen(u32),
    Erase,
    Display(usize),
    Dismiss,
    Quit,
}
use Cmd::*;
type Field = Entity<InputState>;
fn field(value: &str, hint: &str, rows: usize, w: &mut Window, cx: &mut Context<Desk>) -> Field {
    cx.new(|cx| {
        let mut input = InputState::new(w, cx).placeholder(hint.to_owned());
        if rows > 1 {
            input = input.multi_line(true).rows(rows);
        }
        input.default_value(value.to_owned())
    })
}
fn value(f: &Field, cx: &App) -> String {
    f.read(cx).value().to_string()
}
struct Editor {
    title: Field,
    group: Field,
    body: Field,
    notes: Field,
    author: Field,
    seconds: Field,
    style: Cue,
    styled: bool,
}
impl Editor {
    fn new(s: &Show, c: &Cue, w: &mut Window, cx: &mut Context<Desk>) -> Self {
        Self {
            title: field(s.name(), "Show title", 1, w, cx),
            group: field(&c.group, "Group", 1, w, cx),
            body: field(&s.editable_text(c), "Slide text", 5, w, cx),
            notes: field(&c.notes, "Speaker notes", 2, w, cx),
            author: field(string(&s.data["meta"]["author"]), "Author", 1, w, cx),
            seconds: field(&c.delay.to_string(), "Seconds", 1, w, cx),
            style: c.clone(),
            styled: false,
        }
    }
    fn commit(&self, s: &mut Show, cx: &App) -> Result<()> {
        let c = &self.style;
        let title = value(&self.title, cx);
        ensure!(!title.trim().is_empty(), "Enter a title");
        let seconds = value(&self.seconds, cx)
            .parse::<u64>()
            .map_err(|_| anyhow::anyhow!("Use whole seconds"))?;
        ensure!(seconds <= 86400, "Maximum 86400 seconds");
        let style = format!(
            "font-size:{}px;color:#{:06x};font-weight:{};font-style:{};",
            c.size,
            c.fg,
            if c.bold { "bold" } else { "normal" },
            if c.italic { "italic" } else { "normal" }
        );
        s.edit(
            c,
            &value(&self.body, cx),
            &value(&self.group, cx),
            &value(&self.notes, cx),
            self.styled.then_some(&style),
            self.styled.then_some(&c.align),
        )?;
        s.data["name"] = json!(title);
        s.data["meta"]["author"] = json!(value(&self.author, cx));
        let entry = &mut s.order()[c.index];
        let opt = if c.child {
            &mut entry["children"][&c.id]
        } else {
            entry
        };
        if seconds != c.delay {
            opt["nextTimer"] = json!(seconds);
        }
        Ok(())
    }
}
#[derive(Clone)]
struct Selection {
    project: Project,
    show: usize,
    cue: usize,
}
struct Desk {
    selection: Selection,
    undo: Vec<Selection>,
    redo: Vec<Selection>,
    page: &'static str,
    drawer: &'static str,
    tool: &'static str,
    menu: &'static str,
    status: String,
    focus: FocusHandle,
    grid: UniformListScrollHandle,
    screen: Screen,
    outputs: [Option<WindowHandle<Output>>; 2],
    display: usize,
    locked: bool,
    cycle: bool,
    pen: u32,
    editor: Editor,
    query: Field,
    overlay: Field,
    minutes: Field,
    project_title: Field,
    date: Field,
    agenda: Field,
    bible: Vec<(String, String)>,
    results: Vec<usize>,
    filter: String,
    player: Player,
}
impl Desk {
    fn new(w: &mut Window, cx: &mut Context<Self>) -> Self {
        let path = home().join("session.json");
        let mut status = String::new();
        let project = if path.exists() {
            Project::read(&path).unwrap_or_else(|e| {
                status = format!("Could not load session: {e}");
                let _ = std::fs::copy(&path, home().join(format!("recovery-{}.json", id())));
                Project::example()
            })
        } else {
            Project::example()
        };
        let show = 1.min(project.shows.len() - 1);
        let init = &project.shows[show];
        let editor = Editor::new(init, &init.cues[0], w, cx);
        let focus = cx.focus_handle();
        w.focus(&focus);
        let mut screen = Screen::default();
        screen.take(init, 0);
        screen.advance = None;
        let mut d = Self {
            editor,
            focus,
            status,
            screen,
            outputs: [None, None],
            display: 0,
            locked: false,
            cycle: false,
            pen: 0xff305c,
            undo: vec![],
            redo: vec![],
            page: "Show",
            drawer: "",
            tool: "Groups",
            menu: "",
            grid: UniformListScrollHandle::new(),
            query: field("", "Search…", 1, w, cx),
            overlay: field("", "Message", 1, w, cx),
            minutes: field("5", "Minutes", 1, w, cx),
            project_title: field(&project.name, "Project", 1, w, cx),
            date: field(&project.date, "YYYY-MM-DD", 1, w, cx),
            agenda: field(&project.agenda, "Event notes", 2, w, cx),
            selection: Selection {
                project,
                show,
                cue: 0,
            },
            bible: vec![],
            results: vec![],
            filter: String::new(),
            player: Player::default(),
        };
        d.display = cx
            .displays()
            .iter()
            .position(|disp| Some(disp.id()) != w.display(cx).map(|x| x.id()))
            .unwrap_or(0);
        cx.spawn(async move |this, cx| {
            loop {
                Timer::after(Duration::from_millis(250)).await;
                if this
                    .update(cx, |d, cx| {
                        let ticking =
                            d.screen.timer.is_some() || d.page == "Stage" || d.outputs[1].is_some();
                        if !d.locked && d.screen.advance.is_some_and(|at| Instant::now() >= at) {
                            d.screen.advance = None;
                            d.step(1);
                            d.sync(cx);
                        } else if ticking {
                            d.sync(cx);
                        }
                    })
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();
        d
    }
    fn project(&self) -> &Project {
        &self.selection.project
    }
    fn show(&self) -> &Show {
        &self.project().shows[self.selection.show]
    }
    fn cue(&self) -> &Cue {
        &self.show().cues[self.selection.cue]
    }
    fn reset_editor(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.editor = Editor::new(self.show(), self.cue(), w, cx);
    }
    fn checkpoint(&mut self) {
        if self.undo.len() >= 40 {
            self.undo.remove(0);
        }
        self.undo.push(self.selection.clone());
        self.redo.clear();
    }
    fn changed(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.selection.show = self.selection.show.min(self.project().shows.len() - 1);
        self.selection.cue = self.selection.cue.min(self.show().cues.len() - 1);
        self.reset_editor(w, cx);
        self.project_title = field(&self.project().name, "Project", 1, w, cx);
        self.date = field(&self.project().date, "YYYY-MM-DD", 1, w, cx);
        self.agenda = field(&self.project().agenda, "Event notes", 2, w, cx);
        if let Err(e) = serde_json::to_vec(self.project())
            .map_err(anyhow::Error::from)
            .and_then(|buf| save(&home().join("session.json"), &buf))
        {
            self.status = format!("Autosave failed: {e}");
        }
        self.reveal();
    }
    fn reveal(&self) {
        self.grid.scroll_to_item(
            self.selection.cue / self.project().cols,
            ScrollStrategy::Center,
        );
    }
    fn sync(&mut self, cx: &mut Context<Self>) {
        for out in &mut self.outputs {
            if let Some(handle) = out
                && handle
                    .update(cx, |o, _, cx| {
                        o.scene = self.screen.clone();
                        cx.notify();
                    })
                    .is_err()
            {
                *out = None;
            }
        }
        cx.notify();
    }
    fn take(&mut self, n: usize) {
        if self.locked {
            self.status = "Output is locked".into();
            return;
        }
        if let Some(c) = self.show().cues.get(n)
            && !c.disabled
        {
            self.selection.cue = n;
            self.screen
                .take(&self.selection.project.shows[self.selection.show], n);
            self.reveal();
        }
    }
    fn step(&mut self, delta: i32) {
        let len = self.show().cues.len() as i32;
        let mut index = self.selection.cue as i32;
        if delta.abs() > 1 && delta.abs() != 99 {
            index += delta - delta.signum();
        }
        let direction = delta.signum();
        if delta.abs() == 99 {
            index = if delta > 0 { len } else { -1 };
        }
        let dir = if delta.abs() == 99 {
            -direction
        } else {
            direction
        };
        if self
            .screen
            .position
            .as_ref()
            .is_none_or(|(k, _)| k != &self.show().key)
            && delta == 1
        {
            index = -1;
        }
        for _ in 0..len {
            index += dir;
            if self.cycle {
                index = index.rem_euclid(len);
            }
            if index < 0 || index >= len {
                break;
            }
            if !self.show().cues[index as usize].disabled {
                self.take(index as usize);
                break;
            }
        }
    }
    fn window(&mut self, stage: bool, w: &mut Window, cx: &mut Context<Self>) -> Result<()> {
        let slot = &mut self.outputs[stage as usize];
        if let Some(old) = slot.take()
            && old.update(cx, |_, win, _| win.remove_window()).is_ok()
        {
            return Ok(());
        }
        let displays = cx.displays();
        let external = displays
            .get(self.display)
            .filter(|d| Some(d.id()) != w.display(cx).map(|x| x.id()) && !stage);
        let bounds = if let Some(d) = external {
            WindowBounds::Fullscreen(d.bounds())
        } else {
            WindowBounds::Windowed(Bounds::centered(None, size(px(800.), px(450.)), cx))
        };
        let scene = self.screen.clone();
        *slot = Some(cx.open_window(
            WindowOptions {
                window_bounds: Some(bounds),
                display_id: external.map(|d| d.id()),
                focus: false,
                ..Default::default()
            },
            move |win, cx| {
                win.set_window_title(if stage {
                    "FreeShow • Stage"
                } else {
                    "FreeShow • Output"
                });
                cx.new(|cx| {
                    let focus = cx.focus_handle();
                    win.focus(&focus);
                    Output {
                        scene,
                        stage,
                        focus,
                    }
                })
            },
        )?);
        w.activate_window();
        Ok(())
    }
    fn handle(&mut self, cmd: Cmd, w: &mut Window, cx: &mut Context<Self>) {
        self.status.clear();
        w.focus(&self.focus);
        if let Err(e) = self.execute(cmd, w, cx) {
            self.status = e.to_string();
        }
        self.sync(cx);
    }
    fn execute(&mut self, cmd: Cmd, w: &mut Window, cx: &mut Context<Self>) -> Result<()> {
        let oldmenu = self.menu;
        self.menu = "";
        if self.locked
            && matches!(
                cmd,
                Clear(_) | Move(_) | Take(_) | Overlay(_) | StartTimer | Erase
            )
        {
            anyhow::bail!("Unlock output first")
        }
        match cmd {
            Page(p) => {
                if p == "Edit" {
                    self.reset_editor(w, cx);
                }
                self.page = p;
                self.drawer = "";
                self.reveal();
            }
            Tool(t) => self.tool = t,
            Menu(m) => self.menu = if oldmenu == m { "" } else { m },
            Drawer(t) => {
                self.drawer = if self.drawer == t { "" } else { t };
                self.filter.clear();
                self.query = field("", "Search…", 1, w, cx);
            }
            Select(i) => {
                self.selection.show = i;
                self.selection.cue = 0;
                self.page = "Show";
                self.reset_editor(w, cx);
                self.reveal();
            }
            Take(n) => {
                if self.page == "Edit" {
                    self.selection.cue = n;
                    self.reset_editor(w, cx);
                } else {
                    self.take(n)
                }
            }
            Move(delta) => self.step(delta),
            Clear(layer) => match layer {
                "Text" => self.screen.hide_text = !self.screen.hide_text,
                "Media" => self.screen.hide_bg = !self.screen.hide_bg,
                "Overlays" => self.screen.overlay.clear(),
                "Timer" => {
                    self.screen.timer = None;
                    self.screen.advance = None;
                }
                "Audio" => self.player.stop(),
                _ => {
                    self.screen = Screen::default();
                    self.player.stop();
                }
            },
            Lock => self.locked = !self.locked,
            Loop => self.cycle = !self.cycle,
            ToggleOutput(stage) => self.window(stage, w, cx)?,
            Fullscreen => w.toggle_fullscreen(),
            Display(i) => self.display = i,
            Pen(c) => self.pen = c,
            Erase => self.screen.strokes.clear(),
            Quit => cx.quit(),
            Dismiss => {}
            Undo(redo) => {
                let Some(next) = (if redo { &mut self.redo } else { &mut self.undo }).pop() else {
                    return Ok(());
                };
                let previous = std::mem::replace(&mut self.selection, next);
                (if redo { &mut self.undo } else { &mut self.redo }).push(previous);
                self.changed(w, cx);
            }
            Open(kind) => self.open(kind, w, cx),
            Save(project) => self.export(project, cx)?,
            Overlay(i) => self.screen.overlay = self.project().overlays[i].clone(),
            Audio(i) => self.player.play(&self.selection.project.audio[i])?,
            StartTimer => {
                let min = value(&self.minutes, cx).parse::<u64>()?;
                ensure!((1..=1440).contains(&min), "Enter 1 to 1440 minutes");
                self.screen.timer = Some(Instant::now() + Duration::from_secs(min * 60));
            }
            Search => {
                self.filter = value(&self.query, cx).to_lowercase();
                self.results = self
                    .bible
                    .iter()
                    .enumerate()
                    .filter(|(_, v)| {
                        v.0.to_lowercase().contains(&self.filter)
                            || v.1.to_lowercase().contains(&self.filter)
                    })
                    .map(|(i, _)| i)
                    .take(200)
                    .collect();
            }
            Color(c) => {
                self.editor.style.fg = c;
                self.editor.styled = true;
            }
            Format(f) => {
                self.editor.styled = true;
                let c = &mut self.editor.style;
                match f {
                    "bold" => c.bold = !c.bold,
                    "italic" => c.italic = !c.italic,
                    "+" => c.size = (c.size + 8.).min(270.),
                    "-" => c.size = (c.size - 8.).max(16.),
                    _ => c.align = f.into(),
                }
            }
            Zoom(n) => {
                self.selection.project.cols = (self.project().cols as i32 + n).clamp(1, 8) as usize;
                self.reveal();
            }
            New | Remove | Sort(_) | Planning | AddOverlay | Verse(_) => {
                let i = self.selection.show;
                let mut project = self.project().clone();
                match cmd {
                    New => {
                        project.shows.push(Arc::new(Show::new("New show", &[])));
                        self.page = "Edit";
                        self.drawer = "";
                    }
                    Remove => {
                        ensure!(project.shows.len() > 1, "Keep at least one show");
                        project.shows.remove(i);
                        self.page = "Show";
                    }
                    Sort(delta) => {
                        let j = i
                            .saturating_add_signed(delta as isize)
                            .min(project.shows.len() - 1);
                        project.shows.swap(i, j);
                    }
                    Planning => {
                        let date = value(&self.date, cx);
                        chrono::NaiveDate::parse_from_str(&date, "%Y-%m-%d")?;
                        project.name = value(&self.project_title, cx);
                        project.date = date;
                        project.agenda = value(&self.agenda, cx);
                    }
                    AddOverlay => {
                        let t = value(&self.overlay, cx);
                        ensure!(!t.trim().is_empty(), "Enter a message");
                        project.overlays.push(t);
                        self.overlay = field("", "Message", 1, w, cx);
                    }
                    Verse(k) => {
                        let (r, v) = &self.bible[k];
                        project
                            .shows
                            .push(Arc::new(Show::new(r, &[(r, &format!("{v}\n{r}"))])));
                        self.page = "Show";
                    }
                    _ => unreachable!(),
                }
                self.checkpoint();
                match cmd {
                    Sort(delta) => {
                        self.selection.show = i
                            .saturating_add_signed(delta as isize)
                            .min(project.shows.len() - 1)
                    }
                    New | Verse(_) => {
                        self.selection.show = project.shows.len() - 1;
                        self.selection.cue = 0;
                    }
                    Remove => self.selection.cue = 0,
                    _ => {}
                }
                self.selection.project = project;
                self.changed(w, cx);
            }
            _ => {
                let mut s = self.show().clone();
                let c = &s.cues[self.selection.cue].clone();
                ensure!(s.data["locked"] != true, "This show is locked");
                let mut selected = self.selection.cue;
                match cmd {
                    Apply => {
                        self.editor.commit(&mut s, cx)?;
                        self.status = "Changes saved".into();
                    }
                    Add => {
                        selected = s.cues.len();
                        s.append("Verse", "");
                        self.page = "Edit";
                    }
                    Group(g) => {
                        selected = s.cues.len();
                        s.append(&g, "");
                        self.page = "Edit";
                    }
                    Repeat(n) => {
                        selected = s.cues.len();
                        let entry = s.order()[n].clone();
                        s.order().push(entry);
                    }
                    Duplicate => {
                        let new_key = id();
                        let mut copy = s.data["slides"][&c.id].clone();
                        copy["children"] = json!([]);
                        copy["group"] = json!(c.group);
                        s.data["slides"][&new_key] = copy;
                        s.order().insert(c.index + 1, json!({"id":new_key}));
                        selected = s
                            .cues
                            .iter()
                            .take_while(|item| item.index <= c.index)
                            .count();
                    }
                    Delete => {
                        if c.child {
                            let parent = string(&s.order()[c.index]["id"]).to_owned();
                            if let Some(v) = s.data["slides"][parent]["children"].as_array_mut() {
                                v.retain(|v| v != &c.id);
                            }
                        } else {
                            ensure!(s.order().len() > 1, "Keep one group in the layout");
                            s.order().remove(c.index);
                        }
                    }
                    Shift(delta) => {
                        let order = s.order();
                        let j = c
                            .index
                            .saturating_add_signed(delta as isize)
                            .min(order.len() - 1);
                        order.swap(c.index, j);
                        s.compile()?;
                        selected = s
                            .cues
                            .iter()
                            .position(|x| x.index == j && x.id == c.id)
                            .unwrap_or(0);
                    }
                    Image(i) => s.set_image(c, i.map(|k| self.project().media[k].as_path())),
                    Template(bg) => {
                        s.data["gpuiBackground"] = json!(bg);
                        for (_, sl) in s.data["slides"].as_object_mut().unwrap() {
                            sl["settings"]["color"] =
                                if bg == "night" { V::Null } else { json!(bg) };
                        }
                    }
                    Layout(k) => {
                        s.data["settings"]["activeLayout"] = json!(k);
                        selected = 0;
                    }
                    AddLayout => {
                        let key = id();
                        let mut copy = s.data["layouts"][s.layout()].clone();
                        copy["name"] = json!(format!(
                            "Layout {}",
                            s.data["layouts"].as_object().unwrap().len() + 1
                        ));
                        s.data["layouts"][&key] = copy;
                        s.data["settings"]["activeLayout"] = json!(key);
                    }
                    _ => unreachable!(),
                }
                s.data["timestamps"]["modified"] = json!(chrono::Utc::now().timestamp_millis());
                s.compile()?;
                self.checkpoint();
                self.selection.project.shows[self.selection.show] = Arc::new(s);
                self.selection.cue = selected;
                self.changed(w, cx);
            }
        }
        Ok(())
    }
}
