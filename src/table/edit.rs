use super::{
    Cell, MAX_CELLS, MAX_COLS, MAX_ROWS, MAX_TEXT, Table, V, blank, cell, dimensions, is_layer,
    string,
};
use crate::{Cmd, Context, Desk, Editor, Input, Layer, Window, col, field, row, ui::button, value};
use anyhow::{Context as _, Result, ensure};
use gpui::{Div, KeyDownEvent, div, prelude::*, px, rgb};
use serde_json::json;
use std::sync::Arc;

#[derive(Debug, Clone)]
pub(crate) enum Action {
    Add,
    Select(usize),
    Remove(usize),
    Cell(usize, usize),
    Tab(bool),
    Row(bool),
    Column(bool),
    Paste,
    Bold,
    Italic,
    Underline,
    Size(i32),
    Align(&'static str),
    Vertical(&'static str),
    Foreground(u32),
    Background(Option<u32>),
    BorderColor(u32),
    Border(i32),
}

fn set(style: &mut V, key: &str, val: &str) {
    // Preserve unrelated CSS attributes, including ones this app does not yet render.
    let mut result = String::new();
    for item in string(style).split(';').filter(|s| !s.trim().is_empty()) {
        if item.split_once(':').is_some_and(|(k, _)| k.trim() == key) {
            continue;
        }
        result.push_str(item);
        result.push(';');
    }
    result.push_str(key);
    result.push(':');
    result.push_str(val);
    result.push(';');
    *style = json!(result);
}
fn name(row: usize, col: usize) -> String {
    let prefix = if col >= 26 { "A" } else { "" };
    format!("{prefix}{}{}", (b'A' + (col % 26) as u8) as char, row + 1)
}
fn adjust(values: &mut V, at: usize, insert: bool, n: usize) {
    if let Some(v) = values.as_array_mut().filter(|v| v.len() == n) {
        if insert {
            v.insert(at + 1, v[at].clone());
        } else {
            v.remove(at);
        }
    }
}
fn insert_row(data: &mut V, at: usize) -> Result<()> {
    let (rows, cols) = dimensions(data)?;
    ensure!(
        rows < MAX_ROWS && (rows + 1) * cols <= MAX_CELLS,
        "Table row limit reached"
    );
    let items = data["rows"][at]["cells"].as_array().unwrap();
    let cells = items
        .iter()
        .map(|c| cell("", string(&c["style"])))
        .collect::<Vec<_>>();
    adjust(&mut data["rowHeights"], at, true, rows);
    data["rows"]
        .as_array_mut()
        .unwrap()
        .insert(at + 1, json!({"cells":cells}));
    Ok(())
}
fn insert_col(data: &mut V, at: usize) -> Result<()> {
    let (rows, cols) = dimensions(data)?;
    ensure!(
        cols < MAX_COLS && rows * (cols + 1) <= MAX_CELLS,
        "Table column limit reached"
    );
    adjust(&mut data["colWidths"], at, true, cols);
    for r in data["rows"].as_array_mut().unwrap() {
        let cells = r["cells"].as_array_mut().unwrap();
        cells.insert(at + 1, cell("", string(&cells[at]["style"])));
    }
    Ok(())
}

pub(crate) struct Draft {
    source: V,
    view: Table,
    row: usize,
    col: usize,
    dirty: bool,
    scroll: gpui::ScrollHandle,
}
impl Draft {
    pub(crate) fn new(item: &V) -> Option<Self> {
        if item["type"] != "table" {
            return None;
        }
        let mut source = item.clone();
        if source["table"].is_null() {
            source["table"] = blank()["table"].take();
        }
        let view = Table::read(&source).ok()?;
        let cols = view.x.len() - 1;
        for row in source["table"]["rows"].as_array_mut()? {
            row["cells"].as_array_mut()?.resize(cols, cell("", ""));
        }
        Some(Self {
            source,
            view,
            row: 0,
            col: 0,
            dirty: false,
            scroll: gpui::ScrollHandle::new(),
        })
    }
    // Tab navigation can move outside both axes of the visible spreadsheet.
    fn reveal(&self) {
        let mut offset = self.scroll.offset();
        let viewport = f32::from(self.scroll.bounds().size.width);
        let x = COLUMN_WIDTH * self.col as f32;
        let left = -f32::from(offset.x);
        if x < left {
            offset.x = px(-x);
        } else if x + COLUMN_WIDTH > left + viewport {
            offset.x = px(-(x + COLUMN_WIDTH - viewport.max(COLUMN_WIDTH)));
        }
        self.scroll.set_offset(offset);
        self.scroll.scroll_to_item(self.row);
    }
    fn pos(&self) -> usize {
        self.row * (self.view.x.len() - 1) + self.col
    }
    fn active(&self) -> &Cell {
        &self.view.cells[self.pos()]
    }
    pub(crate) fn text(&self) -> &str {
        self.active().text.as_ref()
    }
    pub(crate) fn changed(&self, body: &str) -> bool {
        self.dirty || body != self.text()
    }
    pub(crate) fn preview(&self, layer: &mut Layer, body: &str) {
        let mut view = self.view.clone();
        view.cells[self.pos()].text = body.to_owned().into();
        layer.widget = Some(Arc::new(crate::widget::Widget::Table(view)));
    }
    pub(crate) fn cursor(&self) -> (usize, usize) {
        (self.row, self.col)
    }
    fn store(&self, body: &str) -> Result<V> {
        ensure!(
            body.len() <= MAX_TEXT,
            "A table cell can contain up to 16 KiB"
        );
        let mut data = self.source["table"].clone();
        if self.text() != body {
            data["rows"][self.row]["cells"][self.col]["text"] = json!(body);
        }
        Ok(data)
    }
    pub(crate) fn commit(
        &self,
        item: &mut V,
        body: &str,
        layer: &Layer,
        styled: bool,
    ) -> Result<()> {
        ensure!(
            item["type"] == "table" && item["locked"] != true,
            "The table is locked or missing"
        );
        if self.changed(body) {
            let data = self.store(body)?;
            dimensions(&data)?;
            item["table"] = data;
        }
        if styled {
            for (key, n) in ["left", "top", "width", "height"]
                .into_iter()
                .zip(layer.bounds)
            {
                set(&mut item["style"], key, &format!("{n}px"));
            }
        }
        Ok(())
    }
    pub(super) fn edit(&mut self, action: &Action, body: &str, paste: Option<&str>) -> Result<()> {
        let mut data = self.store(body)?;
        let (rows, cols) = dimensions(&data)?;
        let (mut r, mut c) = (self.row, self.col);
        let active = self.active();
        let style = &mut data["rows"][r]["cells"][c]["style"];
        let navigation = matches!(action, Action::Cell(..) | Action::Tab(_));
        let mut expanded = false;
        match *action {
            Action::Cell(row, col) => {
                ensure!(row < rows && col < cols, "Cell is no longer available");
                r = row;
                c = col;
            }
            Action::Tab(backward) => {
                if !backward && r + 1 == rows && c + 1 == cols {
                    insert_row(&mut data, r)?;
                    expanded = true;
                }
                let offset = if backward {
                    self.pos().saturating_sub(1)
                } else {
                    self.pos() + 1
                };
                (r, c) = (offset / cols, offset % cols);
            }
            Action::Row(true) => {
                insert_row(&mut data, r)?;
                r += 1;
            }
            Action::Row(false) => {
                ensure!(rows > 1, "Keep at least one row");
                adjust(&mut data["rowHeights"], r, false, rows);
                data["rows"].as_array_mut().unwrap().remove(r);
                r = r.min(rows - 2);
            }
            Action::Column(true) => {
                insert_col(&mut data, c)?;
                c += 1;
            }
            Action::Column(false) => {
                ensure!(cols > 1, "Keep at least one column");
                adjust(&mut data["colWidths"], c, false, cols);
                for row in data["rows"].as_array_mut().unwrap() {
                    row["cells"].as_array_mut().unwrap().remove(c);
                }
                c = c.min(cols - 2);
            }
            Action::Paste => {
                let text = paste.context("Copy a tab-separated range first")?;
                let grid = super::import::rows(text, '\t')?;
                let width = grid.iter().map(Vec::len).max().unwrap_or(0);
                ensure!(
                    r + grid.len() <= MAX_ROWS && c + width <= MAX_COLS,
                    "Copied range is too large"
                );
                for i in rows..r + grid.len() {
                    insert_row(&mut data, i - 1)?;
                }
                for i in cols..c + width {
                    insert_col(&mut data, i - 1)?;
                }
                for (y, line) in grid.into_iter().enumerate() {
                    for (x, value) in line.into_iter().enumerate() {
                        data["rows"][r + y]["cells"][c + x]["text"] = json!(value);
                    }
                }
            }
            Action::Bold => set(
                style,
                "font-weight",
                if active.weight >= 600. {
                    "normal"
                } else {
                    "bold"
                },
            ),
            Action::Italic => set(
                style,
                "font-style",
                if active.italic { "normal" } else { "italic" },
            ),
            Action::Underline => set(
                style,
                "text-decoration",
                match (active.underline, active.strike) {
                    (true, true) => "line-through",
                    (true, false) => "none",
                    (false, true) => "underline line-through",
                    _ => "underline",
                },
            ),
            Action::Size(n) => set(
                style,
                "font-size",
                &format!("{}px", (active.points + n as f32).clamp(6., 300.)),
            ),
            Action::Align(key) => set(style, "text-align", key),
            Action::Vertical(key) => set(style, "vertical-align", key),
            Action::Foreground(color) => set(style, "color", &format!("#{color:06x}")),
            Action::Background(color) => set(
                style,
                "background-color",
                &color.map_or_else(|| "transparent".into(), |c| format!("#{c:06x}")),
            ),
            Action::BorderColor(color) => data["borderColor"] = json!(format!("#{color:06x}")),
            Action::Border(delta) => {
                data["borderWidth"] = json!((self.view.width + delta as f32).clamp(0., 32.))
            }
            _ => anyhow::bail!("Choose a table cell"),
        }
        if !navigation || expanded || body != self.text() {
            dimensions(&data)?;
            self.source["table"] = data;
            self.view = Table::read(&self.source)?;
            self.dirty = true;
        }
        self.row = r;
        self.col = c;
        Ok(())
    }
}

impl Desk {
    pub(crate) fn select_table(
        &mut self,
        item: usize,
        r: usize,
        c: usize,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        let cue = self.cue();
        let layer = cue
            .layers
            .iter()
            .find(|l| l.item == item && is_layer(l))
            .context("Table is no longer available")?
            .clone();
        let mut editor = Editor::at_layer(self.show(), cue, layer, w, cx);
        let draft = editor.table.as_mut().context("Missing table data")?;
        if (r, c) != (0, 0) {
            draft.row = r.min(draft.view.y.len() - 2);
            draft.col = c.min(draft.view.x.len() - 2);
            draft.reveal();
            editor
                .body
                .update(cx, |f, cx| f.set_value(draft.text().to_owned(), w, cx));
        }
        self.editor = editor;
        Ok(())
    }
    pub(crate) fn table_command(
        &mut self,
        action: Action,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        ensure!(self.page == "Edit", "Open the editor to change tables");
        if let Action::Select(i) = action {
            return self.select_table(i, 0, 0, w, cx);
        }
        let show = self.show();
        let cue = self.cue();
        let parent = string(&show.data["layouts"][show.layout()]["slides"][cue.index]["id"]);
        ensure!(
            show.data["locked"] != true
                && show.data["slides"][parent]["locked"] != true
                && show.data["slides"][&cue.id]["locked"] != true,
            "This slide is locked"
        );
        if matches!(action, Action::Add | Action::Remove(_)) {
            let mut s = show.clone();
            let items = s.data["slides"][&cue.id]["items"]
                .as_array_mut()
                .context("Missing slide items")?;
            let mut selected = None;
            if let Action::Remove(i) = action {
                ensure!(
                    items
                        .get(i)
                        .is_some_and(|item| item["type"] == "table" && item["locked"] != true),
                    "The table is locked or missing"
                );
                items.remove(i);
            } else {
                selected = Some(items.len());
                items.push(blank());
            }
            s.data["timestamps"]["modified"] = json!(chrono::Utc::now().timestamp_millis());
            s.compile()?;
            self.checkpoint();
            self.selection.project.shows[self.selection.show] = Arc::new(s);
            self.changed(w, cx);
            if let Some(i) = selected {
                self.select_table(i, 0, 0, w, cx)?;
            }
            return Ok(());
        }
        let draft = self.editor.table.as_mut().context("Select a table")?;
        let body = value(&self.editor.body, cx);
        let pasted = if matches!(action, Action::Paste) {
            cx.read_from_clipboard().and_then(|p| p.text())
        } else {
            None
        };
        let cursor = draft.cursor();
        draft.edit(&action, &body, pasted.as_deref())?;
        draft.reveal();
        if cursor != draft.cursor() || draft.text() != body {
            let input = field(draft.text(), "Cell", 2, w, cx);
            self.editor._listener = cx
                .subscribe(&input, |_, _, _: &gpui_component::input::InputEvent, cx| {
                    cx.notify()
                });
            self.editor.body = input;
        }
        self.editor.body.update(cx, |f, cx| f.focus(w, cx));
        Ok(())
    }
}

const COLUMN_WIDTH: f32 = 153.;
const ACTIVE: u32 = 0xf0008c;
const PALETTE: [u32; 7] = [
    0xffffff, 0xffcf51, 0xff426d, 0x9e7bff, 0x63bbff, 0x4de6b3, 0x090918,
];

impl Desk {
    pub(crate) fn table_body(&self, cx: &Context<Self>) -> Div {
        let Some(t) = &self.editor.table else {
            return div().child(Input::new(&self.editor.body).h(px(114.)));
        };
        let cols = t.view.x.len() - 1;
        let rows = t.view.y.len() - 1;
        let button_for = |icon: &str, label: &'static str, action| {
            button(cx, icon, label, Cmd::Table(action)).px_1()
        };
        let header = row()
            .gap_1()
            .flex_wrap()
            .child(format!("{}  •  {rows} × {cols}", name(t.row, t.col)))
            .child(button_for("add", "Row", Action::Row(true)))
            .child(button_for("remove", "Row", Action::Row(false)))
            .child(button_for("add", "Column", Action::Column(true)))
            .child(button_for("remove", "Column", Action::Column(false)))
            .child(button_for("", "Paste cells", Action::Paste))
            .child(button_for(
                "delete",
                "Table",
                Action::Remove(self.editor.style.item),
            ));
        let mut grid = col()
            .id(("table-grid", self.editor.style.item))
            .overflow_scroll()
            .track_scroll(&t.scroll)
            .max_h(px(250.))
            .w_full()
            .flex_none();
        for r in 0..rows {
            let mut line = row().flex_none().w(px(COLUMN_WIDTH * cols as f32));
            for c in 0..cols {
                let value = &t.view.cells[r * cols + c];
                let cell = div()
                    .w(px(COLUMN_WIDTH))
                    .h(px(54.))
                    .flex_none()
                    .border_1()
                    .border_color(rgb(0x383e4c));
                line = if (r, c) == t.cursor() {
                    line.child(
                        cell.border_color(rgb(ACTIVE))
                            .capture_key_down(cx.listener(|d, key: &KeyDownEvent, w, cx| {
                                if key.keystroke.key == "tab" {
                                    w.prevent_default();
                                    cx.stop_propagation();
                                    d.handle(
                                        Cmd::Table(Action::Tab(key.keystroke.modifiers.shift)),
                                        w,
                                        cx,
                                    );
                                }
                            }))
                            .child(Input::new(&self.editor.body).h(px(51.))),
                    )
                } else {
                    line.child(
                        cell.id(("table-cell", r * cols + c))
                            .cursor_pointer()
                            .px_2()
                            .py_1()
                            .overflow_hidden()
                            .bg(value.bg.unwrap_or(rgb(0x20232d)))
                            .text_color(value.fg)
                            .hover(|s| s.border_color(rgb(ACTIVE)))
                            .child(value.text.clone())
                            .on_click(cx.listener(move |desk, _, win, cx| {
                                desk.handle(Cmd::Table(Action::Cell(r, c)), win, cx)
                            })),
                    )
                };
            }
            grid = grid.child(line);
        }
        col().gap_2().flex_none().child(header).child(grid)
    }

    pub(crate) fn table_tools(&self, cx: &Context<Self>) -> Div {
        let Some(t) = &self.editor.table else {
            return div();
        };
        let active = t.active();
        let btn = |icon: &str, label: &'static str, action| {
            button(cx, icon, label, Cmd::Table(action)).px_1()
        };
        let colors = |kind: fn(u32) -> Action| {
            row().gap_1().flex_wrap().children(PALETTE.map(|c| {
                button(cx, "", "", Cmd::Table(kind(c)))
                    .bg(rgb(c))
                    .size(px(21.))
            }))
        };
        col()
            .gap_2()
            .flex_none()
            .child(format!("Cell {}", name(t.row, t.col)))
            .child(
                row()
                    .gap_1()
                    .flex_wrap()
                    .child(
                        btn("bold", "", Action::Bold)
                            .when(active.weight >= 600., |d| d.bg(rgb(ACTIVE))),
                    )
                    .child(
                        btn("italic", "", Action::Italic)
                            .when(active.italic, |d| d.bg(rgb(ACTIVE))),
                    )
                    .child(
                        btn("", "U", Action::Underline)
                            .underline()
                            .when(active.underline, |d| d.bg(rgb(ACTIVE))),
                    )
                    .child(btn("remove", "", Action::Size(-2)))
                    .child(format!("{:.0}", active.points))
                    .child(btn("add", "", Action::Size(2))),
            )
            .child(
                row().children(
                    [
                        ("alignLeft", "left"),
                        ("alignCenter", "center"),
                        ("alignRight", "right"),
                    ]
                    .map(|(icon, value)| btn(icon, "", Action::Align(value))),
                ),
            )
            .child(
                row().gap_1().flex_wrap().children(
                    [("Top", "top"), ("Middle", "middle"), ("Bottom", "bottom")]
                        .map(|(label, value)| btn("", label, Action::Vertical(value))),
                ),
            )
            .child("Text color")
            .child(colors(Action::Foreground))
            .child("Cell background")
            .child(colors(|c| Action::Background(Some(c))))
            .child(btn("clear", "Transparent", Action::Background(None)))
            .child(
                row()
                    .gap_2()
                    .child("Border")
                    .child(btn("remove", "", Action::Border(-1)))
                    .child(format!("{} px", t.view.width))
                    .child(btn("add", "", Action::Border(1))),
            )
            .child(colors(Action::BorderColor))
            .child("Position")
            .child(row().gap_1().flex_wrap().children(
                ["Top", "Center", "Bottom"].map(|p| button(cx, "", p, Cmd::Position(p)).px_1()),
            ))
            .child("Auto-advance (seconds)")
            .child(Input::new(&self.editor.seconds))
    }
}
