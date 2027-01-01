#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]
mod action_history;
mod actions;
mod animation;
mod api;
mod audio;
mod bindings;
mod broadcast;
mod camera_item;
mod captions;
mod catalog;
mod chart;
mod chords;
mod clip;
mod context_menu;
mod controller;
mod controls;
mod crop;
mod cue_player;
mod decoration;
mod displays;
mod drawing;
mod dynamic;
mod effects;
mod feeds;
mod filters;
mod focus_mode;
mod formats;
mod formatting;
mod groups;
mod handout;
mod history;
mod icecast;
mod indicators;
mod inline;
mod interaction;
mod library;
mod live;
mod locale;
mod macros;
mod media_browser;
mod metronome;
mod microphone;
mod multiselect;
mod obs;
#[cfg(test)]
mod operator;
mod organization;
mod overlays;
mod panes;
mod performance;
mod planning;
mod position;
mod profiles;
mod project;
mod quickedit;
mod raster;
mod recording;
mod remote;
mod replace;
mod reveal;
mod rich;
mod rotation;
mod routing;
mod rtmp;
mod s3;
mod scenes;
mod screen;
mod scripture;
mod search;
mod sections;
mod services;
mod session;
mod shapes;
mod shortcuts;
mod show;
mod slide_image;
mod slide_tools;
mod song_export;
mod spotify;
mod stage;
mod styles;
mod symbols;
mod table;
mod templates;
mod text;
mod theme;
mod timeline;
mod timing;
mod transition;
mod transpose;
mod ui;
mod usage;
mod variables;
mod video;
mod video_item;
mod views;
mod visualizer;
mod weather;
mod welcome;
mod whip;
mod widget;
#[cfg(target_os = "linux")]
mod x11;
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
        if let Some(data) = symbols::load(path) {
            return Ok(Some(data));
        }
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
    profiles::home()
}
fn frame_milestone(message: &str) {
    if std::env::var_os("FREESHOW_FRAME_PROBE").is_some_and(|v| v == "1") {
        static START: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
        eprintln!(
            "Startup +{} ms: {message}",
            START.get_or_init(Instant::now).elapsed().as_millis()
        );
    }
}
fn main() {
    performance::frames::startup();
    frame_milestone("main");
    let args = std::env::args_os()
        .skip(1)
        .map(PathBuf::from)
        .collect::<Vec<_>>();
    if args
        .first()
        .is_some_and(|p| p.as_os_str() == "--opus-license")
    {
        println!("{}", include_str!("icecast/COPYING"));
        return;
    }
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
    if args.first().is_some_and(|p| p.as_os_str() == "--remote") {
        Application::new().with_assets(Assets).run(|cx| {
            gpui_component::init(cx);
            Theme::change(ThemeMode::Dark, None, cx);
            controller::open(cx).expect("open remote controller");
            cx.on_window_closed(|cx| {
                if cx.windows().is_empty() {
                    cx.spawn(async |cx| {
                        let _ = cx.update(|cx| cx.quit());
                    })
                    .detach();
                }
            })
            .detach();
            cx.activate(true);
        });
        return;
    }
    launch(args, |_, _, _| {});
}

fn launch(args: Vec<PathBuf>, ready: impl FnOnce(Entity<Desk>, &mut Window, &mut App) + 'static) {
    performance::frames::startup();
    let application = Application::new().with_assets(Assets);
    #[cfg(windows)]
    let _runtime =
        freeshow_media::broadcast::MediaRuntime::new().expect("Initialize Windows media services");
    application.run(move |cx| {
        gpui_component::init(cx);
        Theme::change(ThemeMode::Dark, None, cx);
        welcome::bindings(cx);
        let bounds = Bounds::centered(None, size(px(1260.), px(760.)), cx);
        cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Maximized(bounds)),
                window_min_size: Some(size(px(900.), px(580.))),
                ..Default::default()
            },
            move |w, cx| {
                frame_milestone("window");
                #[cfg(target_os = "linux")]
                x11::ensure_first_frame(w, cx);
                w.set_window_title("FreeShow GPUI");
                let first_run = args.is_empty() && profiles::empty_home();
                let view = cx.new(|cx| Desk::new(first_run, w, cx));
                frame_milestone("desk initialized");
                if !args.is_empty() {
                    view.update(cx, |d, cx| {
                        // A file supplied at launch must never preload an unrelated
                        // previous service on the program bus while parsing.
                        d.screen = Screen::default();
                        d.import(args, "Shows", w, cx);
                    });
                }
                ready(view.clone(), w, cx);
                let desk = view.downgrade();
                let main_id = w.window_handle().window_id();
                cx.on_window_closed(move |cx| {
                    if !cx.windows().iter().any(|win| win.window_id() == main_id) {
                        // A platform close callback may still hold the X11 client borrow.
                        // Quit on the next event-loop turn, after it is released.
                        cx.spawn(async |cx| {
                            let _ = cx.update(|cx| cx.quit());
                        })
                        .detach();
                    }
                })
                .detach();
                w.on_window_should_close(cx, move |window, cx| {
                    let saved = desk
                        .update(cx, |d, cx| {
                            if d.page == "Edit" && d.editor.changed(d.show(), cx) {
                                if let Err(e) = d.execute(Apply, window, cx) {
                                    d.status = e.to_string();
                                    cx.notify();
                                    return false;
                                }
                            }
                            if let Err(e) =
                                d.check_quick_edit(cx).and_then(|_| d.check_scene_draft(cx))
                            {
                                d.status = e.to_string();
                                cx.notify();
                                return false;
                            }
                            if let Err(e) = d.usage.flush() {
                                d.status = e.to_string();
                                cx.notify();
                                return false;
                            }
                            if let Err(e) = d.writer.flush() {
                                d.status = format!("{e} • Export a project copy before exiting.");
                                cx.notify();
                                return false;
                            }
                            d.rtmp.stop();
                            d.icecast.stop();
                            d.captions.close_speech();
                            if let Err(e) = d.recording.close().and_then(|_| d.microphone.close()) {
                                d.status = e.to_string();
                                cx.notify();
                                return false;
                            }
                            d.spotify.disconnect();
                            d.broadcast.stop();
                            if let Err(e) =
                                d.writer
                                    .remember(d.project(), d.selection.show, d.selection.cue)
                            {
                                eprintln!("Could not remember operator position: {e}");
                            }
                            true
                        })
                        .unwrap_or(true);
                    saved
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
    Profile(profiles::Action),
    Usage(usage::Action),
    Performance(performance::Action),
    Stage(stage::Action),
    Plan(planning::Action),
    Feed(feeds::Action),
    Interaction(interaction::Action),
    Variable(variables::Action),
    Page(&'static str),
    Language(usize),
    Appearance(theme::Action),
    Tool(&'static str),
    Drawer(&'static str),
    Menu(&'static str),
    Select(usize),
    Section(bool),
    Fold(usize),
    Bulk(multiselect::Action),
    Take(usize),
    Move(i32),
    Clear(&'static str),
    Lock,
    Loop,
    ToggleOutput(bool),
    Fullscreen,
    TogglePanels,
    ToggleLabels,
    FullColors,
    FocusMode,
    MuteMain,
    ImportClipboard,
    SplitSlide,
    Zoom(i32),
    ViewMode(views::Mode),
    Layout(String),
    AddLayout,
    Group(String),
    Repeat(usize),
    Add,
    CopySlide,
    CutSlide,
    PasteSlide,
    Duplicate,
    Delete,
    ToggleDisabled,
    ToggleEnd,
    Shift(i32),
    Reorder(usize, usize),
    ProjectRows(sections::Action),
    New,
    NewProject,
    Archive,
    Remove,
    Sort(i32),
    Undo(bool),
    Open(&'static str),
    Save(bool),
    ExportProject,
    ExportLyrics,
    ExportSong(song_export::Format),
    ExportSongBeamer,
    ExportPowerPoint,
    ExportPacked,
    Handout(bool),
    Apply,
    Chords(chords::Action),
    ChordShow(i8),
    BoxAt(usize),
    AddBox,
    AddShape,
    Shape(shapes::Action),
    ShapeOrder(bool),
    Table(table::Action),
    Indicator(Option<usize>, indicators::Change),
    LoadIndicator(usize),
    Icons(i32),
    Symbol(symbols::Change),
    Visualizer(visualizer::Change),
    Caption(captions::Change),
    LoadChart(usize),
    Chart(Option<usize>, &'static str),
    Filter(filters::Change),
    CameraBox(camera_item::Action),
    Crop(crop::Action),
    Widget(&'static str),
    Metro(metronome::Action),
    MetroCue(Option<bool>),
    Weather(usize, weather::Edit),
    WeatherRequest(usize, weather::Request),
    RemoveWidget(usize),
    RemoveBox,
    RemoveCanvas(std::collections::BTreeSet<usize>),
    Position(&'static str),
    TransitionEdit(bool, &'static str),
    Animate(animation::Action),
    Color(u32),
    InlinePaint(bool, String),
    TypographyMenu(bool),
    LocalFont(SharedString),
    Format(&'static str),
    Template(&'static str),
    Attach(bindings::Binding),
    Image(Option<usize>),
    Audio(usize),
    Effect(effects::Action),
    CueVideo(cue_player::Action),
    SlideVideo(video_item::Action),
    Motion(Option<usize>),
    Playback(bool, freeshow_media::Control),
    Overlay(usize),
    Scene(scenes::Action),
    Quick(quickedit::Action),
    GroupSettings(groups::Action),
    Organize(organization::Action),
    Pool(catalog::drawer::Action),
    Catalog(catalog::Action),
    OverlayTool(overlays::Action),
    AddOverlay,
    StartTimer,
    ToggleRemote,
    CopyRemote,
    ToggleRemoteList,
    Browse(media_browser::Choice),
    OpenController,
    Planning,
    ReplaceText(replace::Change),
    Search,
    ResetSearch,
    Locate(usize, usize),
    Scripture(scripture::Action),
    StyleTemplate(templates::Action),
    Sketch(drawing::Action),
    Erase,
    Outputs(displays::Action),
    AudienceStyle(styles::Action),
    Dismiss,
    Quit,
}
use Cmd::*;
type Field = Entity<InputState>;
fn field(
    value: &str,
    hint: &'static str,
    rows: usize,
    w: &mut Window,
    cx: &mut Context<Desk>,
) -> Field {
    let field = cx.new(|cx| {
        let mut input = InputState::new(w, cx).placeholder(locale::tr(hint));
        if rows > 1 {
            input = input.multi_line(true).rows(rows);
        }
        input.default_value(value.to_owned())
    });
    locale::watch(&field, hint);
    field
}
fn value(f: &Field, cx: &App) -> String {
    f.read(cx).value().to_string()
}
struct Editor {
    table: Option<table::Draft>,
    item_delays: [Field; 2],
    animation: animation::Draft,
    original_delays: [String; 2],
    chord_mode: bool,
    angle: Field,
    _angle_enter: Subscription,
    canvas_focus: gpui::FocusHandle,
    drag: Option<position::Drag>,
    position: position::Group,
    title: Field,
    group: Field,
    body: Field,
    inline: Option<V>,
    type_tools: Option<inline::tools::Tools>,
    family: Field,
    points: Field,
    notes: Field,
    author: Field,
    seconds: Field,
    transitions: [transition::Transition; 2],
    transition_changed: [bool; 2],
    cue: Cue,
    style: Layer,
    _listener: Subscription,
    styled: bool,
    shape_tools: bool,
}
impl Editor {
    fn new(s: &Show, c: &Cue, w: &mut Window, cx: &mut Context<Desk>) -> Self {
        Self::at(s, c, 0, w, cx)
    }
    fn at(s: &Show, c: &Cue, which: usize, w: &mut Window, cx: &mut Context<Desk>) -> Self {
        let style = c
            .layers
            .iter()
            .filter(|l| l.editable && l.image.is_none())
            .nth(which)
            .or_else(|| c.layers.iter().find(|l| table::is_layer(l)))
            .cloned()
            .unwrap_or_else(|| {
                Layer::blank(
                    s.data["slides"][&c.id]["items"]
                        .as_array()
                        .map_or(0, Vec::len),
                )
            });
        Self::at_layer(s, c, style, w, cx)
    }
    fn at_layer(s: &Show, c: &Cue, style: Layer, w: &mut Window, cx: &mut Context<Desk>) -> Self {
        let original_delays = style
            .timing
            .as_deref()
            .copied()
            .unwrap_or_default()
            .delays
            .map(|t| (t as f64 / 1000.).to_string());
        let item_delays = original_delays
            .each_ref()
            .map(|s| field(s, "Seconds", 1, w, cx));
        let table = table::Draft::new(&s.data["slides"][&c.id]["items"][style.item]);
        let body = if let Some(t) = &table {
            field(t.text(), "Cell", 2, w, cx)
        } else {
            field(&style.text, "Slide text", 5, w, cx)
        };
        let listener = cx.subscribe(&body, |_, _, _: &gpui_component::input::InputEvent, cx| {
            cx.notify()
        });
        let angle = field("", "Degrees", 1, w, cx);
        let angle_enter = Self::listen_angle(&angle, w, cx);
        Self {
            chord_mode: false,
            angle,
            _angle_enter: angle_enter,
            canvas_focus: cx.focus_handle(),
            drag: None,
            position: Default::default(),
            table,
            item_delays,
            animation: animation::Draft::new(&s.data["slides"][&c.id]["items"][style.item]),
            original_delays,
            title: field(s.name(), "Show title", 1, w, cx),
            group: field(&c.group, "Group", 1, w, cx),
            body,
            inline: None,
            type_tools: None,
            family: field("", "Font family", 1, w, cx),
            points: field("", "Size in px", 1, w, cx),
            _listener: listener,
            notes: field(&c.notes, "Speaker notes", 2, w, cx),
            author: field(string(&s.data["meta"]["author"]), "Author", 1, w, cx),
            transitions: s.transitions(c),
            transition_changed: [false; 2],
            seconds: field(&c.delay.to_string(), "Seconds", 1, w, cx),
            cue: c.clone(),
            shape_tools: s.data["slides"][&c.id]["items"][style.item]["gpuiShape"].is_string(),
            style,
            styled: false,
        }
    }
    fn item_changed(&self, cx: &App) -> bool {
        self.styled
            || self
                .item_delays
                .iter()
                .enumerate()
                .any(|(i, f)| value(f, cx) != self.original_delays[i])
            || self.animation.changed()
            || self.table.as_ref().map_or_else(
                || self.body_changed(cx),
                |draft| draft.changed(&value(&self.body, cx)),
            )
    }
    fn changed(&self, show: &Show, cx: &App) -> bool {
        self.item_changed(cx)
            || self.animation.group_changed()
            || self.position.changed()
            || self.transition_changed.contains(&true)
            || value(&self.title, cx) != show.name()
            || value(&self.notes, cx) != self.cue.notes
            || value(&self.group, cx) != self.cue.group
            || value(&self.seconds, cx) != self.cue.delay.to_string()
            || value(&self.author, cx) != string(&show.data["meta"]["author"])
    }
    fn commit(&self, s: &mut Show, cx: &App) -> Result<()> {
        let c = &self.cue;
        let mut layer = self.style.clone();
        let (text, annotations) = self.lyric_body(cx);
        layer.text = text;
        let title = value(&self.title, cx);
        ensure!(!title.trim().is_empty(), "Enter a title");
        let seconds = value(&self.seconds, cx)
            .parse::<u64>()
            .map_err(|_| anyhow::anyhow!("Use whole seconds"))?;
        ensure!(seconds <= 86400, "Maximum 86400 seconds");
        position::validate(s, c)?;
        if !self.item_changed(cx)
            && self.inline.is_none()
            && !self.position.moving_new_box(layer.item, c)
        {
            // A media-only slide can have no editable text. Keep unrelated items untouched.
            let parent = string(&s.order()[c.index]["id"]).to_owned();
            let group = value(&self.group, cx);
            let g = &mut s.data["slides"][&parent];
            if group != c.group {
                if let Some(slide) = g.as_object_mut() {
                    slide.remove("globalGroup");
                }
                g["group"] = json!(group);
                g["color"] = json!(format!("#{:06x}", crate::show::group_color(&group)));
            }
            s.data["slides"][&c.id]["notes"] = json!(value(&self.notes, cx));
        } else {
            ensure!(
                position::writable(&s.data["slides"][&c.id]["items"][layer.item]),
                "This item is locked"
            );
            if let Some(inline) = &self.inline {
                let items = &mut s.data["slides"][&c.id]["items"];
                if items.is_null() {
                    *items = json!([]);
                }
                let entries = items
                    .as_array_mut()
                    .ok_or_else(|| anyhow::anyhow!("Missing text box"))?;
                ensure!(layer.item <= entries.len(), "Text box no longer exists");
                if layer.item == entries.len() {
                    entries.push(inline.clone());
                } else {
                    entries[layer.item] = inline.clone();
                }
            }
            s.edit(
                c,
                &layer,
                &value(&self.group, cx),
                &value(&self.notes, cx),
                self.styled,
            )?;
            if let Some(sheet) = annotations {
                chords::apply(&mut s.data["slides"][&c.id]["items"][layer.item], &sheet)?;
            }
            if self.animation.changed() {
                self.animation
                    .write(&mut s.data["slides"][&c.id]["items"][layer.item])?;
            }
            for (i, key) in ["showTimer", "hideTimer"].iter().enumerate() {
                let input = value(&self.item_delays[i], cx);
                if input != self.original_delays[i] {
                    let seconds = input.trim().parse::<f64>().unwrap_or(-1.);
                    ensure!(
                        (0.0..=86400.).contains(&seconds),
                        "Enter a delay from 0 to 86400 seconds"
                    );
                    let actions = &mut s.data["slides"][&c.id]["items"][layer.item]["actions"];
                    ensure!(
                        actions.is_null() || actions.is_object(),
                        "Malformed text box actions"
                    );
                    actions[*key] = json!(seconds);
                }
            }
            if let Some(draft) = &self.table {
                draft.commit(
                    &mut s.data["slides"][&c.id]["items"][layer.item],
                    &layer.text,
                    &layer,
                    self.styled,
                )?;
            }
        }
        self.animation
            .write_groups(&mut s.data["slides"][&c.id]["items"])?;
        self.position
            .commit(&mut s.data["slides"][&c.id]["items"])?;
        s.data["name"] = json!(title);
        s.data["meta"]["author"] = json!(value(&self.author, cx));
        let entry = &mut s.order()[c.index];
        let opt = if c.child {
            &mut entry["children"][&c.id]
        } else {
            entry
        };
        for (i, key) in ["transition", "mediaTransition"].iter().enumerate() {
            if self.transition_changed[i] {
                let data = &mut opt[*key];
                if !data.is_object() {
                    *data = json!({});
                }
                let section = if data["between"].is_object() {
                    "between"
                } else if data["in"].is_object() {
                    "in"
                } else {
                    ""
                };
                let target = if section.is_empty() {
                    data
                } else {
                    &mut data[section]
                };
                let t = self.transitions[i];
                target["type"] = json!(t.kind);
                target["duration"] = json!(t.duration);
                target["easing"] = json!(t.easing);
                target["fadeInOffset"] = json!(t.offset);
                if t.kind == "slide" {
                    if !target["custom"].is_object() {
                        target["custom"] = json!({});
                    }
                    target["custom"]["direction"] = json!(t.direction);
                }
            }
        }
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
    profiles: Option<profiles::Panel>,
    welcome: welcome::Welcome,
    still: slide_image::Panel,
    usage: usage::Panel,
    performance: performance::Panel,
    broadcast: broadcast::Panel,
    recording: recording::Panel,
    microphone: microphone::Panel,
    icecast: icecast::Panel,
    rtmp: rtmp::Panel,
    captions: captions::Panel,
    macros: macros::Deck,
    api: api::Panel,
    s3: Option<s3::Panel>,
    services: Option<services::Panel>,
    probe_frame: bool,
    routing: routing::Panel,
    shortcuts: shortcuts::Preferences,
    obs: obs::Panel,
    audio: audio::Library,
    live: live::Live,
    timeline: timeline::Sequencer,
    designer: stage::Designer,
    planner: planning::Planner,
    feeds: feeds::Panel,
    interaction: interaction::Panel,
    variables: variables::Panel,
    controls: controls::Panel,
    spotify: spotify::Panel,
    font_choices: Option<Vec<SharedString>>,
    fonts: Arc<WindowTextSystem>,
    selection: Selection,
    import_target: library::ImportTarget,
    order: sections::List,
    undo: history::History,
    redo: history::History,
    page: &'static str,
    drawer: &'static str,
    tool: &'static str,
    menu: &'static str,
    status: String,
    focus: FocusHandle,
    focus_mode: focus_mode::Panel,
    grid: UniformListScrollHandle,
    rows: views::Rows,
    marks: multiselect::Marks,
    popup: Option<context_menu::Popup>,
    copied: Option<clip::Slide>,
    pane_drag: Option<panes::Drag>,
    // None when expanded. Retain the original open drawer independently
    // of the persisted widths during a temporary keyboard collapse.
    panels_hidden: Option<&'static str>,
    prefs: views::Preferences,
    themes: theme::Manager,
    screen: Screen,
    outputs: Vec<Option<WindowHandle<Output>>>,
    displays: displays::Manager,
    style_editor: Option<styles::Editor>,
    locked: bool,
    cycle: bool,
    drawing: drawing::Board,
    editor: Editor,
    layer_shelf: position::Shelf,
    replacer: replace::Panel,
    media_browser: media_browser::Browser,
    finder: search::Finder,
    scenes: Option<scenes::State>,
    quick: Option<quickedit::Draft>,
    groups: groups::State,
    organization: organization::State,
    pool: catalog::drawer::Drawer,
    catalog: catalog::Catalog,
    overlay: Field,
    overlay_editor: Option<overlays::Editor>,
    overlay_page: usize,
    indicator_inputs: indicators::Inputs,
    metronome: metronome::Panel,
    weather: weather::Panel,
    symbols: symbols::Panel,
    chart_grid: Field,
    chart_hole: Field,
    code: Field,
    minutes: Field,
    project_title: Field,
    date: Field,
    agenda: Field,
    scripture: scripture::Library,
    templates: templates::Library,
    player: Player,
    writer: session::Writer,
    presented: video::Presented,
    slide_videos: video_item::Deck,
    effects: effects::Panel,
    preview: cue_player::Preview,
    decoder: Option<video::Decoder>,
    linked_motion: Option<Arc<actions::Motion>>,
    advance_on_end: bool,
    wait_for_video: bool,
    remote: Option<remote::Remote>,
}
impl Desk {
    fn new(first_run: bool, w: &mut Window, cx: &mut Context<Self>) -> Self {
        locale::init();
        let (project, writer, status) = session::Writer::open(&home());
        let welcome = welcome::Welcome::init(first_run && writer.fresh);
        let status = profiles::initial_status(status);
        let saved = writer.position(&project);
        let (show, cue) = saved.unwrap_or_else(|| if writer.fresh { (1, 0) } else { (0, 0) });
        let init = &project.shows[show];
        let editor = Editor::new(init, &init.cues[cue], w, cx);
        let focus = cx.focus_handle();
        w.focus(&focus);
        let mut screen = Screen::default();
        // Only the factory example preloads the program. A restored cue is private.
        if writer.fresh {
            screen.take(init, 0);
            screen.advance = None;
        }
        let prefs = views::Preferences::read();
        let rows = views::Rows::new(init, prefs.mode, project.cols);
        let displays = displays::Manager::new(prefs.display, w, cx);
        let mut d = Self {
            profiles: None,
            welcome,
            still: Default::default(),
            usage: Default::default(),
            performance: Default::default(),
            feeds: Default::default(),
            interaction: Default::default(),
            variables: variables::Panel::new(w, cx),
            broadcast: broadcast::Panel::new(w, cx),
            recording: Default::default(),
            microphone: Default::default(),
            icecast: icecast::Panel::new(w, cx),
            rtmp: rtmp::Panel::new(w, cx),
            captions: captions::Panel::new(w, cx),
            macros: macros::Deck::new(w, cx),
            themes: theme::Manager::load(w),
            api: api::Panel::new(w, cx),
            s3: None,
            services: None,
            probe_frame: std::env::var_os("FREESHOW_FRAME_PROBE").is_some_and(|v| v == "1"),
            routing: routing::Panel::new(),
            shortcuts: shortcuts::Preferences::new(w, cx),
            obs: obs::Panel::new(w, cx),
            audio: audio::Library::new(w, cx),
            live: live::Live::default(),
            timeline: timeline::Sequencer::new(w, cx),
            designer: stage::Designer::new(w, cx),
            planner: planning::Planner::new(w, cx),
            controls: controls::Panel::new(w, cx),
            spotify: spotify::Panel::default(),
            prefs,
            copied: None,
            pane_drag: None,
            panels_hidden: None,
            rows,
            font_choices: None,
            fonts: w.text_system().clone(),
            editor,
            layer_shelf: Default::default(),
            focus,
            status,
            screen,
            outputs: vec![None; displays.count()],
            displays,
            style_editor: None,
            locked: false,
            cycle: false,
            drawing: drawing::Board::new(w, cx),
            undo: Default::default(),
            redo: Default::default(),
            page: "Show",
            drawer: "",
            tool: "Groups",
            menu: "",
            focus_mode: focus_mode::Panel::default(),
            grid: UniformListScrollHandle::new(),
            marks: Default::default(),
            popup: None,
            replacer: replace::Panel::new(w, cx),
            media_browser: media_browser::Browser::new(w, cx),
            finder: search::Finder::new(w, cx),
            indicator_inputs: indicators::Inputs::new(w, cx),
            metronome: metronome::Panel::new(w, cx),
            weather: weather::Panel::new(w, cx),
            symbols: Default::default(),
            chart_grid: field("East: 50\nWest: 30\nNorth: 20", "Label: 30", 4, w, cx),
            chart_hole: field("0", "Ring hole %", 1, w, cx),
            code: field("", "QR text or link", 1, w, cx),
            scenes: None,
            quick: None,
            groups: groups::State::load(),
            organization: Default::default(),
            pool: Default::default(),
            catalog: Default::default(),
            overlay: field("", "Message", 1, w, cx),
            overlay_editor: None,
            overlay_page: 0,
            minutes: field("5", "Minutes", 1, w, cx),
            project_title: field(&project.name, "Project", 1, w, cx),
            date: field(&project.date, "YYYY-MM-DD", 1, w, cx),
            agenda: field(&project.agenda, "Event notes", 2, w, cx),
            order: sections::List::new(&project, w, cx),
            import_target: Default::default(),
            selection: Selection { project, show, cue },
            scripture: Default::default(),
            templates: Default::default(),
            player: Player::default(),
            writer,
            presented: Default::default(),
            slide_videos: Default::default(),
            effects: Default::default(),
            preview: Default::default(),
            decoder: None,
            linked_motion: None,
            advance_on_end: false,
            wait_for_video: false,
            remote: None,
        };
        if saved.is_some() {
            d.order.reveal(&d.selection.project, show);
            d.order.name = field(
                d.project().section(show).unwrap_or(""),
                "Section title",
                1,
                w,
                cx,
            );
            d.reveal();
        }
        d.refresh_values(true);
        cx.spawn(async move |this, cx| {
            let mut last_tick = Instant::now();
            let mut interval = 120;
            loop {
                Timer::after(Duration::from_millis(interval)).await;
                if this
                    .update(cx, |d, cx| {
                        let mut repaint = d.screen.pulse();
                        repaint |= d.screen.expire_overlays(Instant::now());
                        d.tick_audio(cx);
                        repaint |= d.tick_spotify();
                        d.tick_obs(cx);
                        d.tick_broadcast(cx);
                        repaint |= d.guard_midi(cx);
                        d.tick_recording(cx);
                        d.tick_microphone(cx);
                        repaint |= d.tick_icecast();
                        repaint |= d.tick_rtmp(cx);
                        let visual_motion = d.tick_visualizers(cx);
                        let visual_motion = visual_motion | d.metronome_motion(cx);
                        d.tick_preview(cx);
                        let mut frame_ready = d.poll_live(cx);
                        frame_ready |= d.tick_slide_videos();
                        interval = if d.preview.active()
                            || d.interaction.sharing()
                            || d.designer.chat_connected()
                            || d.slide_videos.running()
                            || d.screen.slide_moving()
                            || d.variables.drawing()
                            || d.decoder.is_some()
                            || d.live.running()
                            || d.player.1.running()
                        {
                            20
                        } else if visual_motion {
                            33
                        } else {
                            120
                        };
                        if let Some(decoder) = &mut d.decoder {
                            let filter = d
                                .linked_motion
                                .as_ref()
                                .and_then(|_| d.screen.current.as_ref()?.adjustment.as_ref());
                            match decoder.program_frame(filter) {
                                Ok(Some(frame)) => {
                                    d.screen.motion = Some(frame);
                                    frame_ready = true;
                                }
                                Ok(None) => {}
                                Err(e) => {
                                    d.stop_motion(cx);
                                    d.status = e.to_string();
                                    repaint = true;
                                }
                            }
                        }
                        let mut ended = d.wait_for_video
                            && d.decoder.as_ref().is_some_and(|v| v.0.status().ended);
                        if let Some(player) = &d.player.0 {
                            if let Err(err) = player.poll() {
                                d.status = err.to_string();
                                d.player.0 = None;
                                repaint = true;
                            } else if player.status().ended {
                                ended |= !d.wait_for_video;
                                d.player.0 = None;
                                repaint = true;
                            }
                        }
                        if ended && d.advance_on_end && !d.locked && d.page != "Edit" {
                            d.advance_on_end = false;
                            d.step(1, cx);
                            d.macros.history.automatic();
                            repaint = true;
                        }
                        while let Some(action) =
                            d.remote.as_ref().and_then(|r| r.rx.try_recv().ok())
                        {
                            if d.locked || d.page == "Edit" {
                                continue;
                            }
                            if let remote::Action::Take(version, index) = action
                                && !d.remote.as_ref().is_some_and(|r| {
                                    r.permits(version, index, &d.project().shows[d.selection.show])
                                })
                            {
                                continue;
                            }
                            d.macros.interrupt();
                            d.cancel_timeline(cx);
                            match action {
                                remote::Action::Take(_, index) => d.take(index, cx),
                                remote::Action::First => d.remote_jump("first_slide", cx),
                                remote::Action::Last => d.remote_jump("last_slide", cx),
                                remote::Action::PreviousGroup => {
                                    d.remote_jump("previous_group", cx)
                                }
                                remote::Action::NextGroup => d.remote_jump("next_group", cx),
                                remote::Action::Background => d.screen.hide_bg = !d.screen.hide_bg,
                                remote::Action::Text => d.screen.hide_text = !d.screen.hide_text,
                                remote::Action::Previous => d.step(-1, cx),
                                remote::Action::Next => d.step(1, cx),
                                remote::Action::Clear => {
                                    d.macros.disarm();
                                    d.clear_program(cx);
                                }
                            }
                            d.macros.history.remote(action);
                            repaint = true;
                        }
                        if !d.locked && d.screen.advance.is_some_and(|at| Instant::now() >= at) {
                            d.screen.advance = None;
                            d.step(1, cx);
                            d.macros.history.automatic();
                            repaint = true;
                        }
                        repaint |= d.tick_draws();
                        repaint |= d.metronome_poll();
                        repaint |= d.tick_captions(cx);
                        repaint |= d.interaction_tick();
                        repaint |= d.stage_chat_tick();
                        if last_tick.elapsed() >= Duration::from_millis(960) {
                            last_tick = Instant::now();
                            d.performance_tick(cx);
                            repaint |= d.action_history_tick();
                            d.weather_tick(cx);
                            d.feed_tick(cx);
                            repaint |= d.poll_displays(cx);
                            repaint |= d.tick_plan(cx);
                            repaint |= d.refresh_values(false);
                            if let Some(err) = d.writer.error()
                                && d.status != err
                            {
                                d.status = err;
                                repaint = true;
                            }
                            repaint |= (d.drawer == "Audio" && d.player.0.is_some())
                                || (matches!(d.drawer, "Media" | "Player") && d.decoder.is_some())
                                || d.screen.scenes.ticking()
                                || d.screen.overlay_layers.ticking()
                                || d.screen.timer.is_some()
                                || d.screen.current.as_ref().is_some_and(|c| {
                                    c.layers
                                        .iter()
                                        .any(|l| l.widget.as_ref().is_some_and(|w| w.ticking()))
                                })
                                || d.page == "Stage"
                                || d.any_stage_open();
                        }
                        if repaint {
                            d.sync(cx);
                        } else if frame_ready {
                            d.display_video(cx);
                            cx.notify();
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
        self.undo.push(self.selection.clone());
        self.redo.clear();
    }
    fn changed(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.media_browser.invalidate(false);
        self.macros.disarm();
        self.cancel_timeline(cx);
        self.selection.show = self.selection.show.min(self.project().shows.len() - 1);
        self.selection.cue = self.selection.cue.min(self.show().cues.len() - 1);
        self.screen.advance = None;
        self.advance_on_end = false;
        if let Some((key, n)) = &mut self.screen.position
            && let Some(current) = &self.screen.current
        {
            if let Some(show) = self.selection.project.shows.iter().find(|s| s.key == *key)
                && let Some(pos) = show
                    .cues
                    .iter()
                    .enumerate()
                    .filter(|(_, c)| c.id == current.id)
                    .min_by_key(|(i, _)| i.abs_diff(*n))
                    .map(|(i, _)| i)
            {
                *n = pos;
            } else {
                self.screen.position = None;
            }
        }
        self.reset_editor(w, cx);
        self.order.refresh(&self.selection.project);
        self.order
            .reveal(&self.selection.project, self.selection.show);
        if self.finder.active {
            if self.organization.filter.label(self.project()).is_empty() {
                self.organization.filter = organization::Filter::All;
            }
            self.find(w, cx);
        }
        self.order.name = field(
            self.project().section(self.selection.show).unwrap_or(""),
            "Section title",
            1,
            w,
            cx,
        );
        self.project_title = field(&self.project().name, "Project", 1, w, cx);
        self.date = field(&self.project().date, "YYYY-MM-DD", 1, w, cx);
        self.agenda = field(&self.project().agenda, "Event notes", 2, w, cx);
        self.writer.enqueue(self.project());
        self.reveal();
    }
    fn reveal(&mut self) {
        self.focus_mode.follow();
        let s = &self.selection;
        self.rows
            .refresh(&s.project.shows[s.show], self.prefs.mode, s.project.cols);
        self.grid
            .scroll_to_item(self.rows.locate(s.cue).0, ScrollStrategy::Center);
    }
    fn stop_motion(&mut self, _cx: &mut Context<Self>) {
        self.live.stop();
        self.decoder = None;
        self.linked_motion = None;
        self.screen.motion = None;
        self.screen.camera_item = None;
    }
    fn sync(&mut self, cx: &mut Context<Self>) {
        self.sync_focus_mode();
        if self.page != "Show" || !self.drawer.is_empty() {
            self.panels_hidden = None;
        }
        self.guard_archive_access();
        self.performance_guard(cx);
        if self.page != "Edit" && self.layer_shelf.open {
            self.layer_shelf = Default::default();
        }
        self.calendar_feed_guard();
        self.feeds.guard(self.page == "Feeds", self.locked);
        self.interaction
            .guard(self.page == "Interaction", self.locked);
        self.weather_guard();
        self.guard_midi(cx);
        self.tick_icecast();
        self.guard_rtmp(cx);
        self.tick_spotify();
        self.stream_guard();
        self.guard_source();
        self.guard_boxes();
        self.guard_slide_videos();
        self.screen.hold_slide(self.locked);
        self.guard_stage_chat();
        self.sync_marks();
        if self.order.has_marks()
            && (self.marks.active() || self.page != "Show" || self.project_home_visible())
        {
            self.order.clear_marks();
        }
        self.tick_captions(cx);
        self.sync_context();
        if self.page != "Replace" {
            self.replacer.clear();
        }
        self.broadcast_guard();
        self.record_guard();
        self.microphone
            .guard(self.page == "Microphone" && !self.locked);
        if self.drawer != "Player" {
            self.preview.close();
        }
        self.close_hidden_timecode(cx);
        if self.drawer != "Variables" {
            self.variables.close();
        }
        self.sync_variable_source();
        self.refresh_dynamic_overlays();
        self.macro_guard();
        if self.page != "Themes" {
            self.themes.end_preview();
        }
        if self.page != "Shortcuts" {
            self.shortcuts.cancel();
        }
        if self.page != "Draw" || self.locked {
            self.end_gesture();
        }
        self.guard_obs_permissions();
        if self.page != "Services" || self.locked {
            self.services = None;
        }
        if self.page != "S3" || self.locked {
            self.s3 = None;
        }
        if let Some(remote) = &self.remote {
            remote.reconcile(&self.project().shows[self.selection.show]);
            remote.publish(&self.screen, self.locked || self.page == "Edit");
        }
        self.sync_displays(cx);
        cx.notify();
    }
    fn clear_program(&mut self, cx: &mut Context<Self>) {
        self.usage.boundary();
        self.stop_slide_videos();
        self.stop_motion(cx);
        self.captions.stop();
        self.feeds.stop();
        self.interaction.stop();
        self.designer.clear_chat();
        self.screen = Screen::default();
        self.advance_on_end = false;
        self.player.stop();
        self.metronome.stop();
    }
    fn take(&mut self, n: usize, cx: &mut Context<Self>) {
        self.shortcuts.nav.cancel();
        if self.locked {
            self.status = "Output is locked".into();
            return;
        }
        if let Some(c) = self.show().cues.get(n)
            && !c.disabled
        {
            if self.take_overlay_entry(n) {
                return;
            }
            self.stop_boxes();
            let c = &self.show().cues[n];
            let a = actions::Actions::read(self.show(), c);
            let linked = c.motion.clone();
            let new_background = self.show().options(c)["background"].is_string();
            self.wait_for_video = linked.is_some() || a.audio.is_none();
            self.advance_on_end = a.next_after_media;
            let restart =
                linked.is_some() && self.decoder.as_ref().is_some_and(|d| d.0.status().ended);
            if a.clear_audio {
                self.player.stop();
                self.metronome.stop();
            }
            if a.clear_overlays {
                self.screen.clear_overlays(false);
            }
            if a.stop_timers {
                self.planner.stop(&mut self.screen);
                self.screen.timer = None;
            }
            self.macros.history.attached(&a);
            if let Some(p) = a.audio
                && let Err(e) = self
                    .routing
                    .audio()
                    .and_then(|route| self.player.play(&p, route))
            {
                self.status = e.to_string();
            }
            if restart
                || a.clear_background
                || self.linked_motion != linked
                || (linked.is_none() && new_background)
            {
                self.stop_motion(cx);
                if let Some(media) = linked {
                    let start = || -> Result<_> {
                        let decoder = video::Decoder::start(&media.path, self.routing.video()?)?;
                        decoder
                            .0
                            .control(freeshow_media::Control::Mute(media.muted))?;
                        decoder.0.control(freeshow_media::Control::Repeat(
                            media.repeat && !a.next_after_media,
                        ))?;
                        Ok(decoder)
                    };
                    match start() {
                        Ok(decoder) => {
                            self.decoder = Some(decoder);
                            self.linked_motion = Some(media);
                        }
                        Err(e) => self.status = e.to_string(),
                    }
                }
            } else if a.next_after_media
                && let Some(decoder) = &self.decoder
            {
                let _ = decoder.0.control(freeshow_media::Control::Repeat(false));
            }
            self.selection.cue = n;
            self.screen.take_live(
                &self.selection.project.shows[self.selection.show],
                n,
                &self.timeline,
            );
            self.stage_usage(n);
            self.overlay_cue(n);
            self.metronome_take(n);
            self.planner.slide(
                &self.selection.project,
                self.selection.show,
                n,
                &mut self.screen,
            );
            self.refresh_values(true);
            if !self.macros.dispatching {
                self.emit_controls(n);
            }
            self.macro_cue(n, cx);
            self.timeline_capture(n, cx);
            self.reveal();
        }
    }
    fn step(&mut self, delta: i32, cx: &mut Context<Self>) {
        self.try_step(delta, cx);
    }
    // Only an explicit operator move may cross a project boundary. Remote
    // controls, timers and recorded events stay within the approved show.
    fn try_step(&mut self, delta: i32, cx: &mut Context<Self>) -> bool {
        self.shortcuts.nav.cancel();
        let active = self
            .screen
            .position
            .as_ref()
            .is_some_and(|(key, n)| key == &self.show().key && *n == self.selection.cue);
        if active && delta.abs() == 1 && self.screen.step_reveal(delta) {
            self.timeline_capture_reveal(false, cx);
            return false;
        }
        let len = self.show().cues.len() as i32;
        let mut index = self.selection.cue as i32;
        if active && delta == 1 && self.show().options(self.cue())["end"] == true {
            index = -1;
        }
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
                self.take(index as usize, cx);
                if delta == -1 && self.screen.step_reveal(i32::MAX) {
                    self.timeline_capture_reveal(true, cx);
                }
                return false;
            }
        }
        active && !self.cycle && delta.abs() == 1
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
        // A separate control or automation can interrupt the tour. Never
        // queue or swallow a live command while explaining the desk.
        self.shortcuts.nav.cancel();
        self.welcome.end_guide();
        if self.welcome.active() && !matches!(cmd, Quit) {
            return Ok(());
        }
        if self.discard_canvas(&cmd, w, cx) {
            return Ok(());
        }
        if !self.macros.dispatching {
            if matches!(cmd, Clear("All") | Lock | Quit | Page("Edit" | "Timeline")) {
                self.macros.disarm();
            } else if matches!(cmd, Take(_) | Move(_) | Select(_) | Clear(_)) {
                self.macros.interrupt();
            }
        }
        if self.page == "Edit"
            && matches!(
                cmd,
                BoxAt(_)
                    | Table(
                        table::Action::Select(_) | table::Action::Add | table::Action::Remove(_)
                    )
                    | Indicator(_, _)
                    | Symbol(_)
                    | Visualizer(_)
                    | Caption(_)
                    | Chart(_, _)
                    | Filter(_)
                    | CameraBox(_)
                    | Crop(_)
                    | Widget(_)
                    | MetroCue(_)
                    | Weather(_, _)
                    | RemoveWidget(_)
                    | AddBox
                    | RemoveCanvas(_)
                    | RemoveBox
                    | AddShape
                    | ShapeOrder(_)
                    | Quick(quickedit::Action::Open(_))
                    | Page(_)
                    | Plan(
                        planning::Action::NewTimer
                            | planning::Action::EditTimer(_)
                            | planning::Action::EventTimer(_)
                    )
                    | Move(_)
                    | Take(_)
                    | Select(_)
                    | Section(_)
                    | Shift(_)
                    | Reorder(_, _)
                    | ProjectRows(_)
                    | Remove
                    | Sort(_)
                    | Group(_)
                    | Layout(_)
                    | AddLayout
                    | Repeat(_)
                    | New
                    | NewProject
                    | Open(_)
                    | Save(_)
                    | ExportProject
                    | ExportLyrics
                    | ExportSong(_)
                    | ExportSongBeamer
                    | ExportPowerPoint
                    | ExportPacked
                    | Handout(_)
                    | Quit
                    | Attach(_)
                    | Image(_)
                    | Add
                    | Duplicate
                    | CopySlide
                    | CutSlide
                    | PasteSlide
                    | ImportClipboard
                    | FocusMode
                    | ToggleDisabled
                    | ToggleEnd
                    | Template(_)
                    | Planning
                    | OverlayTool(
                        overlays::Action::Capture
                            | overlays::Action::Duplicate(_)
                            | overlays::Action::Link(_)
                            | overlays::Action::Save
                            | overlays::Action::Delete
                    )
                    | AddOverlay
            )
            && self.editor.changed(self.show(), cx)
        {
            self.execute(Apply, w, cx)?;
        }
        if matches!(cmd, Clear("All") | Select(_) | Page(_) | Lock | Quit)
            && !self.timeline.dispatching
        {
            self.cancel_timeline(cx);
        }
        let oldmenu = self.menu;
        self.menu = "";
        let cmd = self.marked_command(cmd)?;
        if self.locked
            && matches!(
                cmd,
                Motion(_)
                    | New
                    | Planning
                    | Section(_)
                    | Playback(_, _)
                    | ImportClipboard
                    | SplitSlide
                    | MuteMain
                    | MetroCue(_)
                    | Audio(_)
                    | Clear(_)
                    | Move(_)
                    | Take(_)
                    | Overlay(_)
                    | StartTimer
                    | Erase
            )
        {
            anyhow::bail!("Unlock output first")
        }
        match cmd {
            Appearance(a) => self.theme_action(a, w, cx)?,
            Metro(op) => self.metronome_command(op, w, cx)?,
            WeatherRequest(i, op) => self.weather_request(i, op, w, cx)?,
            Language(index) => {
                let lang = locale::choices()
                    .get(index)
                    .ok_or_else(|| anyhow::anyhow!("Language unavailable"))?;
                locale::select(&lang.0, w, cx)?;
                self.groups.invalidate();
            }
            Profile(action) => self.profile_action(action, w, cx)?,
            Usage(action) => self.usage_action(action, w, cx)?,
            FocusMode => self.toggle_focus(w, cx)?,
            Performance(action) => self.performance.command(action),
            Page(p) => {
                if p == "Slide image" {
                    self.review_slide(w, cx)?;
                }
                if p != "Show" {
                    self.leave_project_home();
                }
                if p == "Services" && self.services.is_none() && !self.locked {
                    self.services = Some(services::Panel::new(w, cx));
                }
                if p == "S3" && self.s3.is_none() && !self.locked {
                    self.s3 = Some(s3::Panel::new(w, cx));
                }
                if p == "Usage" {
                    self.open_usage(w, cx);
                }
                if p == "Profiles" {
                    self.open_profiles(w, cx);
                }
                if p == "Routing" {
                    self.scan_outputs(cx);
                }
                if p == "Scenes" {
                    self.open_scenes(w, cx);
                }
                if p == "Groups" {
                    self.open_groups(w, cx);
                }
                if p == "Organize" {
                    self.open_organization(w, cx);
                }
                if p == "Themes" {
                    self.themes.open(w, cx);
                }
                if p == "Library" {
                    self.catalog_open(w, cx);
                }
                if p == "Edit" {
                    self.screen.advance = None;
                    self.advance_on_end = false;
                    self.reset_editor(w, cx);
                }
                self.page = p;
                self.drawer = "";
                self.reveal();
            }
            Stage(action) => self.stage_action(action, w, cx)?,
            Plan(action) => {
                self.plan(action, w, cx)?;
                self.refresh_values(false);
            }
            Feed(action) => self.feed_action(action, w, cx)?,
            Interaction(action) => self.interaction_command(action, w, cx)?,
            Variable(action) => self.variable_action(action, w, cx)?,
            Tool(t) => self.tool = t,
            Menu(m) => self.menu = if oldmenu == m { "" } else { m },
            Browse(choice) => self.media_browser.change(choice, w),
            Drawer(t) => {
                self.close_show_tags();
                if matches!(t, "Media" | "Audio") {
                    self.media_browser.invalidate(true);
                }
                self.drawer = if self.drawer == t { "" } else { t };

                if self.drawer == "Scripture" {
                    self.open_scripture(w, cx);
                } else if self.drawer == "Templates" {
                    self.open_templates(w, cx);
                }
            }
            Archive => {
                let dir = home().join("projects");
                std::fs::create_dir_all(&dir)?;
                cx.open_with_system(&dir);
            }
            NewProject => {
                self.archive_session()?;
                self.stop_slide_videos();
                self.checkpoint();
                self.selection = Selection {
                    project: Project::empty(),
                    show: 0,
                    cue: 0,
                };
                self.page = "Edit";
                self.drawer = "";
                self.changed(w, cx);
            }
            ProjectRows(action) => self.row_action(action, w, cx)?,
            Sort(step) => self.order_command(sections::Change::Step(step < 0), w, cx)?,
            Remove => self.order_command(sections::Change::Remove, w, cx)?,
            Section(remove) => {
                ensure!(
                    !sections::locked(self.project(), self.show()),
                    "This project entry is locked"
                );
                let mut project = self.project().clone();
                let name = value(&self.order.name, cx);
                project.set_section(self.selection.show, (!remove).then_some(name.as_str()))?;
                self.checkpoint();
                self.selection.project = project;
                self.changed(w, cx);
            }
            Fold(i) => self.order.toggle(&self.selection.project, i),
            Bulk(action) => self.bulk_action(action, w, cx)?,
            Select(i) => {
                self.leave_project_home();
                self.marks = Default::default();
                ensure!(i < self.project().shows.len(), "Show no longer available");
                self.order.clear_marks();
                self.order.reveal(&self.selection.project, i);
                self.order.name = field(
                    self.project().section(i).unwrap_or(""),
                    "Section title",
                    1,
                    w,
                    cx,
                );
                self.screen.advance = None;
                self.advance_on_end = false;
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
                    self.take(n, cx)
                }
            }
            Move(delta) => {
                if self.page == "Edit" {
                    let last = self.show().cues.len() - 1;
                    self.selection.cue = match delta {
                        -99 => 0,
                        99 => last,
                        _ => self
                            .selection
                            .cue
                            .saturating_add_signed(delta as isize)
                            .min(last),
                    };
                } else {
                    if self.try_step(delta, cx)
                        && self.page == "Show"
                        && !self.locked
                        && !self.macros.dispatching
                        && !self.timeline.dispatching
                        && (self.prefs.next_item || self.focus_active())
                        && let Some((show, cue)) = self.adjacent_show(delta > 0)
                    {
                        self.execute(Select(show), w, cx)?;
                        self.take(cue, cx);
                    }
                }
                if self.page == "Edit" {
                    self.reset_editor(w, cx);
                }
            }
            Clear(layer) => match layer {
                "Text" => self.screen.toggle_text(),
                "Media" if self.live.on_air() => {
                    self.stop_slide_videos();
                    self.stop_motion(cx);
                }
                "Media" => {
                    self.stop_boxes();
                    self.screen.hide_bg = !self.screen.hide_bg;
                }
                "Overlays" => self.screen.clear_overlays(false),
                "Timer" => {
                    self.screen.named_timer = None;
                    self.screen.timer = None;
                    self.screen.advance = None;
                    self.advance_on_end = false;
                }
                "Audio" => {
                    self.player.stop();
                    self.metronome.stop();
                }
                _ => {
                    self.clear_program(cx);
                }
            },
            Lock => {
                self.api.owns_lock = false;
                self.locked = !self.locked;
            }
            Loop => self.cycle = !self.cycle,
            ToggleOutput(stage) => {
                self.display_action(displays::Action::Toggle(stage as usize), w, cx)?
            }
            Fullscreen => w.toggle_fullscreen(),
            ImportClipboard => self.import_from_clipboard(w, cx)?,
            SplitSlide => self.split_slide(w, cx)?,
            MuteMain => {
                let muted = self
                    .player
                    .0
                    .as_ref()
                    .ok_or_else(|| anyhow::anyhow!("No main audio playing"))?
                    .status()
                    .muted;
                self.execute(
                    Playback(false, freeshow_media::Control::Mute(!muted)),
                    w,
                    cx,
                )?;
                self.status = if muted {
                    "Main audio unmuted"
                } else {
                    "Main audio muted"
                }
                .into();
            }
            TogglePanels => {
                ensure!(self.page == "Show", "Open Show to hide the panels");
                self.pane_drag = None;
                if let Some(previous) = self.panels_hidden.take() {
                    if !previous.is_empty() {
                        self.execute(Drawer(previous), w, cx)?;
                    }
                } else {
                    self.panels_hidden = Some(self.drawer);
                    if !self.drawer.is_empty() {
                        self.execute(Drawer(self.drawer), w, cx)?;
                    }
                }
                self.reveal();
            }
            Outputs(a) => self.display_action(a, w, cx)?,
            AudienceStyle(a) => self.style_action(a, w, cx)?,
            ToggleLabels | FullColors => {
                let mut next = self.prefs.clone();
                if matches!(cmd, ToggleLabels) {
                    next.labels_disabled = !next.labels_disabled;
                } else {
                    next.full_colors = !next.full_colors;
                }
                next.save()?;
                self.prefs = next;
            }
            ViewMode(mode) => {
                self.prefs.mode = mode;
                self.reveal();
                self.prefs.save()?;
            }
            Sketch(a) => self.drawing_action(a, w, cx)?,
            Erase => self.clear_drawing(),
            Undo(redo) if self.page == "Timers" => self.timer_history(redo, w, cx)?,
            Undo(redo) if self.page == "Draw" => self.undo_drawing(redo)?,
            Quit => {
                self.check_quick_edit(cx)?;
                self.check_scene_draft(cx)?;
                self.usage.flush()?;
                self.writer.flush()?;
                self.rtmp.stop();
                self.icecast.stop();
                self.captions.close_speech();
                self.recording.close()?;
                self.microphone.close()?;
                self.broadcast.stop();
                w.remove_window();
            }
            Dismiss => {}
            Undo(redo) => {
                if self.canvas_history(redo, cx)? {
                    return Ok(());
                }
                let Some(next) = (if redo { &mut self.redo } else { &mut self.undo }).pop() else {
                    return Ok(());
                };
                self.import_target.invalidate();
                let previous = std::mem::replace(&mut self.selection, next);
                (if redo { &mut self.undo } else { &mut self.redo }).push(previous);
                self.changed(w, cx);
            }
            Open(kind) => self.open(kind, w, cx),
            Save(project) => self.export(project, false, cx)?,
            ExportProject => self.export(true, true, cx)?,
            ExportPacked => self.export_packed(cx)?,
            Handout(all) => self.export_handout(all, cx)?,
            ExportLyrics => self.export_lyrics(cx)?,
            ExportSong(kind) => {
                self.choose_song_export(self.project().shows[self.selection.show].clone(), kind, cx)
            }
            ExportSongBeamer => self.export_songbeamer(cx)?,
            ExportPowerPoint => self.export_powerpoint(cx)?,
            Overlay(i) => self.toggle_overlay(i)?,
            Scene(action) => self.scene_action(action, w, cx)?,
            Quick(action) => self.quick_action(action, w, cx)?,
            GroupSettings(action) => self.group_action(action, w, cx)?,
            Organize(action) => self.organize(action, w, cx)?,
            Pool(a) => self.pool_action(a, w, cx)?,
            Catalog(action) => self.catalog_action(action, w, cx)?,
            OverlayTool(action) => self.overlay_action(action, w, cx)?,
            Playback(video, cmd) => {
                let player = if video {
                    self.decoder.as_ref().map(|v| &v.0)
                } else {
                    self.player.0.as_ref()
                };
                if let Some(p) = player {
                    if p.status().ended && matches!(cmd, freeshow_media::Control::Pause(false)) {
                        p.control(freeshow_media::Control::Seek(0))?;
                    }
                    p.control(cmd)?;
                }
            }
            Effect(a) => self.effect_action(a, w, cx)?,
            CueVideo(a) => self.preview_action(a, cx)?,
            SlideVideo(a) => self.video_item_action(a)?,
            Motion(i) => {
                if self.wait_for_video {
                    self.advance_on_end = false;
                }
                self.stop_motion(cx);
                if let Some(i) = i {
                    self.decoder = Some(video::Decoder::start(
                        &self.project().media[i],
                        self.routing.video()?,
                    )?);
                    self.screen.hide_bg = false;
                }
            }
            Audio(i) => {
                if !self.wait_for_video {
                    self.advance_on_end = false;
                }
                self.player
                    .play(&self.selection.project.audio[i], self.routing.audio()?)?;
            }
            ToggleRemote => {
                if self.remote.take().is_none() {
                    self.remote = Some(remote::Remote::start()?);
                }
            }
            OpenController => controller::open(cx)?,
            CopySlide => {
                let slide = clip::Slide::from_cue(self.show(), self.cue());
                cx.write_to_clipboard(slide.item());
                self.copied = Some(slide);
                self.status = "Slide copied".into();
            }
            ToggleRemoteList => {
                if let Some(r) = &self.remote {
                    r.toggle_list(&self.project().shows[self.selection.show])?;
                    self.status = if r.sharing() {
                        "Sharing enabled slide labels and text excerpts until you edit or switch shows".into()
                    } else {
                        "Slide list sharing stopped".into()
                    };
                }
            }
            CopyRemote => {
                if let Some(r) = &self.remote {
                    cx.write_to_clipboard(ClipboardItem::new_string(r.url.clone()));
                    self.status = "Remote URL copied".into();
                }
            }
            StartTimer => {
                let min = value(&self.minutes, cx).parse::<u64>()?;
                ensure!((1..=1440).contains(&min), "Enter 1 to 1440 minutes");
                self.screen.named_timer = None;
                self.screen.timer = Some(Instant::now() + Duration::from_secs(min * 60));
            }
            ReplaceText(action) => self.replace_action(action, w, cx)?,
            ResetSearch => {
                self.clear_show_tags();
                self.organization.filter = organization::Filter::All;
                self.finder.query.update(cx, |f, cx| f.set_value("", w, cx));
                self.find(w, cx);
            }
            Search => {
                self.drawer = "Shows";
                self.pool
                    .query()
                    .unwrap_or(&self.finder.query)
                    .update(cx, |f, cx| f.focus(w, cx));
            }
            Locate(i, n) => {
                self.execute(Select(i), w, cx)?;
                ensure!(n < self.show().cues.len(), "Slide no longer available");
                self.selection.cue = n;
                self.drawer = "";
                self.reset_editor(w, cx);
                self.reveal();
            }
            Scripture(action) => self.scripture_command(action, w, cx)?,
            StyleTemplate(action) => self.template_action(action, w, cx)?,
            Chords(a) => self.chord_action(a, w, cx)?,
            LoadIndicator(i) => {
                let item = &self.show().data["slides"][&self.cue().id]["items"][i];
                ensure!(item["type"] == "events", "Select an event list");
                self.indicator_inputs.load(&item["events"], w, cx);
                self.status =
                    "Dates loaded. Choose Apply dates on the event list to save changes.".into();
            }
            Icons(delta) => self.toggle_symbols(delta, w, cx),
            LoadChart(i) => {
                let data = &self.show().data["slides"][&self.cue().id]["items"][i]["chart"];
                let grid = chart::edit_text(string(&data["data"]))?;
                let hole = data["holeSize"].as_f64().unwrap_or(0.).to_string();
                self.chart_grid.update(cx, |f, cx| f.set_value(grid, w, cx));
                self.chart_hole.update(cx, |f, cx| f.set_value(hole, w, cx));
                self.status =
                    "Loaded chart data. Choose a type below the chart number to update it.".into();
            }
            Table(action) => {
                if !matches!(action, table::Action::Select(_)) {
                    position::validate(self.show(), self.cue())?;
                    if let table::Action::Remove(id) = &action {
                        ensure!(
                            position::writable(
                                &self.show().data["slides"][&self.cue().id]["items"][*id]
                            ),
                            "This table is read-only"
                        );
                    }
                }
                self.table_command(action, w, cx)?;
            }
            Shape(a) => self.shape_command(a)?,
            BoxAt(n) => self.editor = Editor::at(self.show(), self.cue(), n, w, cx),
            Animate(action) => self.animate_item(action)?,
            TransitionEdit(media, field) => {
                use transition::{DIRECTIONS, EASINGS, KINDS, cycle};
                let i = media as usize;
                self.editor.transition_changed[i] = true;
                let t = &mut self.editor.transitions[i];
                match field {
                    "type" => {
                        t.kind = cycle(&KINDS, t.kind);
                        if t.kind == "crossfade" {
                            t.offset = 0;
                        }
                        if t.kind != "none" && t.duration == 0 {
                            t.duration = 500;
                        }
                    }
                    "faster" => t.duration = t.duration.saturating_sub(100),
                    "slower" => t.duration = (t.duration + 100).min(60000),
                    "direction" => t.direction = cycle(&DIRECTIONS, t.direction),
                    "offset" => {
                        t.offset = if t.offset >= 100 {
                            0
                        } else {
                            (t.offset + 10).min(100)
                        }
                    }
                    _ => t.easing = cycle(&EASINGS, t.easing),
                }
            }
            Position(op @ ("turn-set" | "turn-ccw" | "turn-cw" | "turn-zero")) => {
                self.turn_command(op, w, cx)?;
            }
            Position("reset") => self.editor.position_reset(),
            Position("text") => self.editor.position.clear_selection(),
            Position(op) if self.editor.position.active() => {
                self.editor.check_targets(self.show())?;
                self.editor.align_items(op)?;
            }
            Position(region) => {
                self.editor.check_targets(self.show())?;
                self.editor.position_preset(match region {
                    "Top" => [50., 50., 1820., 270.],
                    "Bottom" => [50., 760., 1820., 270.],
                    _ => [50., 88., 1820., 904.],
                });
            }
            TypographyMenu(fonts) => self.typography_menu(fonts, w, cx),
            LocalFont(font) => self.font_from_list(font, w, cx)?,
            InlinePaint(..) => ensure!(self.apply_inline(&cmd, w, cx)?, "Select a text box"),
            Color(_) | Format(_) if self.apply_inline(&cmd, w, cx)? => {}
            Color(c) => {
                self.editor.style.fg = c;
                self.editor.styled = true;
            }
            Format(f) => {
                self.editor.styled = true;
                let c = &mut self.editor.style;
                match f {
                    "click" => c.click_reveal = !c.click_reveal,
                    "line" => c.line_reveal = !c.line_reveal,
                    "bold" => c.bold = !c.bold,
                    "italic" => c.italic = !c.italic,
                    "+" => c.size = (c.size + 8.).min(270.),
                    "-" => c.size = (c.size - 8.).max(16.),
                    _ => c.align = f.into(),
                }
            }
            Zoom(n) => {
                self.selection.project.cols = (self.project().cols as i32 + n).clamp(1, 8) as usize;
                self.writer.enqueue(self.project());
                self.reveal();
            }
            New | Planning | AddOverlay => {
                sections::writable(self.project())?;
                let mut project = self.project().clone();
                match cmd {
                    New => {
                        project.shows.push(Arc::new(Show::new("New show", &[])));
                        self.page = "Edit";
                        self.drawer = "";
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
                        project.overlays.push(overlays::Card::message(&t)?);
                        self.overlay_page = overlays::page_for(project.overlays.len() - 1);
                        self.overlay = field("", "Message", 1, w, cx);
                    }
                    _ => unreachable!(),
                }
                self.checkpoint();
                if matches!(cmd, New) {
                    self.selection.show = project.shows.len() - 1;
                    self.selection.cue = 0;
                }
                self.selection.project = project;
                self.changed(w, cx);
            }
            _ => {
                let mut s = self.show().clone();
                let c = &s.cues[self.selection.cue].clone();
                ensure!(
                    !sections::locked(self.project(), self.show()),
                    "This project entry is locked"
                );
                let mut selected = self.selection.cue;
                let mut moved_to = None;
                let group = match &cmd {
                    Apply => Some(self.editor.position.ids.clone()),
                    Crop(crop::Action::Remove(_)) => None,
                    Crop(crop::Action::Add(_)) => Some(
                        [s.data["slides"][&c.id]["items"]
                            .as_array()
                            .map_or(0, Vec::len)]
                        .into_iter()
                        .collect(),
                    ),
                    Crop(_) => Some(self.editor.position.ids.clone()),
                    _ => None,
                };
                let item_edit = matches!(
                    cmd,
                    Apply
                        | ChordShow(_)
                        | Indicator(..)
                        | Symbol(_)
                        | Visualizer(_)
                        | Caption(_)
                        | Chart(..)
                        | Filter(_)
                        | CameraBox(_)
                        | Crop(_)
                        | Widget(_)
                        | MetroCue(_)
                        | Weather(..)
                        | RemoveWidget(_)
                        | AddBox
                        | AddShape
                        | ShapeOrder(_)
                        | RemoveCanvas(_)
                        | RemoveBox
                );
                if item_edit {
                    position::validate(&s, c)?;
                }
                let shifting = matches!(cmd, ChordShow(_));
                let mut selected_box = 0;
                let table_cursor = if matches!(cmd, Apply) {
                    self.editor
                        .table
                        .as_ref()
                        .map(|draft| (self.editor.style.item, draft.cursor()))
                } else {
                    None
                };
                let parent = string(&s.order()[c.index]["id"]).to_owned();
                if !matches!(cmd, Layout(_) | AddLayout | Add | Group(_)) {
                    ensure!(
                        s.data["slides"][&c.id]["locked"] != true,
                        "This slide is locked"
                    );
                    ensure!(
                        s.data["slides"][parent]["locked"] != true,
                        "This group is locked"
                    );
                }
                match cmd {
                    Indicator(i, op) => {
                        let items = s.data["slides"][&c.id]["items"]
                            .as_array_mut()
                            .ok_or_else(|| anyhow::anyhow!("Missing items"))?;
                        indicators::write(items, i, op, self.indicator_inputs.values(cx))?;
                    }
                    Caption(action) => {
                        let items = s.data["slides"][&c.id]["items"]
                            .as_array_mut()
                            .ok_or_else(|| anyhow::anyhow!("Missing items"))?;
                        captions::apply(items, action)?;
                    }
                    Visualizer(action) => {
                        let items = s.data["slides"][&c.id]["items"]
                            .as_array_mut()
                            .ok_or_else(|| anyhow::anyhow!("Missing items"))?;
                        visualizer::apply(items, action)?;
                    }
                    Symbol(action) => {
                        let items = s.data["slides"][&c.id]["items"]
                            .as_array_mut()
                            .ok_or_else(|| anyhow::anyhow!("Missing items"))?;
                        symbols::apply(items, action, &self.symbol_text(cx))?;
                    }
                    Chart(i, kind) => {
                        let items = s.data["slides"][&c.id]["items"]
                            .as_array_mut()
                            .ok_or_else(|| anyhow::anyhow!("Missing items"))?;
                        chart::write(
                            items,
                            i,
                            kind,
                            &value(&self.chart_grid, cx),
                            &value(&self.chart_hole, cx),
                        )?;
                    }
                    Weather(i, op) => self.weather.edit(&mut s, c, i, op, cx)?,
                    MetroCue(mode) => {
                        self.metronome.attach(&mut s, c, mode)?;
                        self.status = if mode.is_some() {
                            "Visual metronome linked to selected slide"
                        } else {
                            "Metronome link removed"
                        }
                        .into();
                    }
                    Filter(change) => filters::adjust(&mut s, c, change)?,
                    Crop(op) => crop::edit(&mut s, c, op)?,
                    CameraBox(action) => {
                        let items = s.data["slides"][&c.id]["items"]
                            .as_array_mut()
                            .ok_or_else(|| anyhow::anyhow!("Missing items"))?;
                        camera_item::write(items, action)?;
                    }
                    Widget(kind) => {
                        let items = s.data["slides"][&c.id]["items"]
                            .as_array_mut()
                            .ok_or_else(|| anyhow::anyhow!("Missing items"))?;
                        let item = if kind == "weather" {
                            weather::item()
                        } else if kind == "metronome" {
                            metronome::item()
                        } else if kind == "qr_code" {
                            let text = value(&self.code, cx);
                            ensure!(
                                !text.trim().is_empty() && text.len() <= 2953,
                                "Enter QR text up to 2953 bytes"
                            );
                            json!({"id":id(),"type":"qr_code","style":"left:1320px;top:500px;width:500px;height:500px;","qr_code":{"text":text,"color":"#000000","background":"#ffffff"}})
                        } else {
                            let style = if kind == "analog" {
                                "left:1480px;top:50px;width:390px;height:390px;color:#ffffff;"
                            } else {
                                "left:1290px;top:40px;width:580px;height:160px;color:#ffffff;font-size:94px;"
                            };
                            json!({"id":id(),"type":"clock","clock":{"type":kind,"dateFormat":"none","seconds":true,"showTime":true},"style":style})
                        };
                        ensure!(
                            widget::Widget::read(&item).is_some(),
                            "Item cannot be rendered"
                        );
                        items.push(item);
                    }
                    RemoveWidget(k) => {
                        let items = s.data["slides"][&c.id]["items"]
                            .as_array_mut()
                            .ok_or_else(|| anyhow::anyhow!("Missing items"))?;
                        ensure!(
                            items.get(k).is_some_and(|v| matches!(
                                string(&v["type"]),
                                "clock"
                                    | "qr_code"
                                    | "chart"
                                    | "timer"
                                    | "events"
                                    | "slide_tracker"
                                    | "metronome"
                                    | "weather"
                            ) && v["locked"] != true),
                            "Select an unlocked live item, QR code, clock or chart"
                        );
                        items.remove(k);
                    }
                    AddShape => selected_box = shapes::append(&mut s, c)?,
                    ShapeOrder(front) => {
                        selected_box = shapes::order(&mut s, c, self.editor.style.item, front)?
                    }
                    AddBox => {
                        selected_box = c
                            .layers
                            .iter()
                            .filter(|l| l.editable && l.image.is_none())
                            .count();
                        let mut layer = Layer::blank(
                            s.data["slides"][&c.id]["items"]
                                .as_array()
                                .map_or(0, Vec::len),
                        );
                        layer.text = "New text".to_owned();
                        layer.bounds = [50., 760., 1820., 270.];
                        s.edit(c, &layer, &c.group, &c.notes, true)?;
                    }
                    RemoveBox => {
                        position::remove(
                            &mut s,
                            c,
                            &[self.editor.style.item].into_iter().collect(),
                        )?;
                    }
                    RemoveCanvas(ids) => {
                        position::remove(&mut s, c, &ids)?;
                        self.status = format!("Removed {} item(s)", ids.len());
                    }
                    ChordShow(step) => {
                        self.check_transpose_edit(cx)?;
                        selected_box = c
                            .layers
                            .iter()
                            .filter(|l| l.editable && l.image.is_none())
                            .position(|l| l.item == self.editor.style.item)
                            .unwrap_or(0);
                        if self.editor.changed(&s, cx) {
                            self.editor.commit(&mut s, cx)?;
                        }
                        let n = chords::transpose_show(&mut s, step)?;
                        self.status = transpose::summary(n, step);
                    }
                    Apply => {
                        selected_box = c
                            .layers
                            .iter()
                            .filter(|l| l.editable && l.image.is_none())
                            .position(|l| l.item == self.editor.style.item)
                            .unwrap_or(0);
                        self.editor.commit(&mut s, cx)?;
                        self.status = "Changes applied".into();
                    }
                    Add => {
                        selected = s.cues.len();
                        if self.groups.rules.groups.iter().any(|g| g.id == "verse") {
                            self.append_group(&mut s, "verse", w, cx)?;
                        } else {
                            s.append("Verse", "");
                        }
                        self.page = "Edit";
                    }
                    Group(g) => {
                        selected = s.cues.len();
                        self.append_group(&mut s, &g, w, cx)?;
                        self.page = "Edit";
                    }
                    Repeat(n) => {
                        selected = s.cues.len();
                        let entry = s.order()[n].clone();
                        s.order().push(entry);
                    }
                    PasteSlide => {
                        let item = cx
                            .read_from_clipboard()
                            .ok_or_else(|| anyhow::anyhow!("Clipboard is empty"))?;
                        selected = clip::Slide::paste(&mut s, c, self.copied.as_ref(), item)?;
                        self.status = "Slide pasted".into();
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
                    ToggleDisabled | ToggleEnd => {
                        let key = if matches!(cmd, ToggleDisabled) {
                            "disabled"
                        } else {
                            "end"
                        };
                        let entry = &mut s.order()[c.index];
                        let opts = if c.child {
                            &mut entry["children"][&c.id]
                        } else {
                            entry
                        };
                        opts[key] = json!(opts[key] != true);
                    }
                    CutSlide | Delete => {
                        if matches!(cmd, CutSlide) {
                            clip::Slide::can_cut(&s, c)?;
                            ensure!(s.order().len() > 1, "Keep one group in the layout");
                            let slide = clip::Slide::from_cue(&s, c);
                            cx.write_to_clipboard(slide.item());
                            self.copied = Some(slide);
                        }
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
                    Reorder(from, to) => {
                        ensure!(
                            from < s.cues.len() && to < s.cues.len(),
                            "Slide no longer exists"
                        );
                        let a = s.cues[from].index;
                        let b = s.cues[to].index;
                        let key = string(&s.order()[a]["id"]).to_owned();
                        ensure!(
                            s.data["slides"][key]["locked"] != true,
                            "This group is locked"
                        );
                        let item = s.order().remove(a);
                        s.order().insert(b, item);
                        selected = s
                            .cues
                            .iter()
                            .filter(|x| {
                                if a < b {
                                    x.index <= b && x.index != a
                                } else {
                                    x.index < b
                                }
                            })
                            .count();
                    }
                    Shift(delta) => {
                        let order = s.order();
                        let j = c
                            .index
                            .saturating_add_signed(delta as isize)
                            .min(order.len() - 1);
                        order.swap(c.index, j);
                        moved_to = Some(j);
                    }
                    Attach(binding) => bindings::assign(&mut s, c, self.project(), binding)?,
                    Image(i) => s.set_image(c, i.map(|k| self.project().media[k].as_path())),
                    Template(bg) => templates::background(&mut s, bg)?,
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
                if item_edit {
                    position::protected_intact(self.show(), &s, c)?;
                }
                s.data["timestamps"]["modified"] = json!(chrono::Utc::now().timestamp_millis());
                s.compile()?;
                if let Some(j) = moved_to {
                    selected = s
                        .cues
                        .iter()
                        .position(|x| x.index == j && x.id == c.id)
                        .unwrap_or(0);
                }
                self.checkpoint();
                self.selection.project.shows[self.selection.show] = Arc::new(s);
                self.selection.cue = selected;
                self.changed(w, cx);
                if let Some((item, (r, c))) = table_cursor {
                    self.select_table(item, r, c, w, cx)?;
                } else if selected_box > 0 {
                    self.editor = Editor::at(self.show(), self.cue(), selected_box, w, cx);
                }
                if let Some(ids) = group {
                    self.editor.position.ids = ids;
                }
                if shifting {
                    self.begin_chords(w, cx);
                }
            }
        }
        Ok(())
    }
}
