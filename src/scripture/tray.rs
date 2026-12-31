use super::*;
use crate::ui::button;

impl Desk {
    pub(crate) fn scripture_tray(&self, cx: &Context<Self>) -> (Div, Div) {
        let browser = &self.scripture.browser;
        let command = |icon: &str, label: &str, action: Action| {
            button(cx, icon, label.to_owned(), Cmd::Scripture(action))
        };
        let mut head = row().gap_1().flex_none().child(button(
            cx,
            "import",
            "Import Bible XML",
            Open("Scripture"),
        ));
        if self.scripture.loading {
            return (head, row().child("Loading scripture…"));
        }
        let Some(edition) = &browser.catalog.active else {
            return (
                head,
                col()
                    .gap_2()
                    .px_2()
                    .child("Import an OpenSong, Zefania, OSIS or Beblia Bible to get started.")
                    .child("Your editions stay on this device and are available offline."),
            );
        };
        if let Some(query) = &self.scripture.query {
            head = head
                .child(div().w(px(214.)).child(Input::new(query)))
                .child(command("search", "Find", Action::Find));
        }
        head = head
            .child(command("", "Select all", Action::All))
            .child(command("clear", "Clear", Action::Clear))
            .child(command(
                "add",
                &format!("Add ({})", browser.selected.len()),
                Action::Add { present: false },
            ))
            .child(
                command("play", "Add & present", Action::Add { present: true })
                    .when(!browser.selected.is_empty() && !self.locked, |d| {
                        d.bg(rgb(0x56203e))
                    }),
            );
        let count = browser.rows().len();
        if count > PAGE {
            head = head
                .child(command("previous", "", Action::Page(-1)))
                .child(format!("{} / {}", browser.page + 1, count.div_ceil(PAGE)))
                .child(command("next", "", Action::Page(1)));
        } else if browser.hits.is_some() && !browser.pending_query {
            head = head.child(format!("{count} matches"));
        }
        let choice = |name: &str, active: bool, action: Action| {
            command("", name, action)
                .w_full()
                .justify_start()
                .when(active, |d| {
                    d.bg(rgb(0x493047))
                        .text_color(crate::theme::chrome(0xff82c3))
                })
        };
        let column = |key: &'static str, width: f32| {
            col()
                .id(key)
                .h_full()
                .w(px(width))
                .flex_none()
                .overflow_y_scroll()
                .bg(crate::theme::chrome(0x191923))
        };
        let versions = column("scripture-editions", 148.).children(
            browser.catalog.paths.iter().enumerate().map(|(i, path)| {
                let title = edition::title(path);
                choice(title, title == edition.name, Action::Version(i))
            }),
        );
        let books = column("scripture-books", 134.).children(
            edition
                .books
                .iter()
                .enumerate()
                .map(|(i, b)| choice(&b.name, i == browser.book, Action::Book(i))),
        );
        let chapters = column("scripture-chapters", 60.).children(
            edition.books[browser.book]
                .chapters
                .iter()
                .enumerate()
                .map(|(i, c)| choice(&c.label, i == browser.chapter, Action::Chapter(i))),
        );
        let mut verses = col()
            .id(("scripture-verses", browser.revision))
            .overflow_y_scroll()
            .h_full()
            .flex_1()
            .min_w_0();
        if browser.pending_query {
            verses = verses.child("Press Enter or choose Find to search.");
        } else if count == 0 {
            verses = verses.child("No verses found. Try a book name, verse range or phrase.");
        }
        for i in browser.rows().skip(browser.page * PAGE).take(PAGE) {
            let (reference, text) = &edition.verses[i];
            let selected = browser.selected.contains(&i);
            verses = verses.child(
                row()
                    .id(("verse", i))
                    .items_start()
                    .w_full()
                    .gap_2()
                    .flex_none()
                    .px_2()
                    .py_1()
                    .cursor_pointer()
                    .when(selected, |d| d.bg(rgb(0x493047)))
                    .hover(|d| d.bg(rgba(0xffffff18)))
                    .child(
                        div()
                            .w(px(140.))
                            .flex_none()
                            .text_color(crate::theme::chrome(if selected {
                                0xff82c3
                            } else {
                                0xbcbccc
                            }))
                            .child(reference.clone()),
                    )
                    .child(div().flex_1().min_w_0().child(text.clone()))
                    .on_click(cx.listener(move |desk, _, w, cx| {
                        desk.handle(Cmd::Scripture(Action::Toggle(i)), w, cx)
                    })),
            );
        }
        (
            head,
            row()
                .w_full()
                .h(px(114.))
                .flex_none()
                .gap_2()
                .child(versions)
                .child(books)
                .child(chapters)
                .child(verses),
        )
    }
}
