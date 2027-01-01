use super::*;
use crate::{locale::tr, ui::button};

impl Desk {
    pub(crate) fn scripture_tray(&self, cx: &Context<Self>) -> (Div, Div) {
        let browser = &self.scripture.browser;
        let command = |icon: &str, label: &str, action: Action| {
            button(cx, icon, label.to_owned(), Cmd::Scripture(action))
        };
        let mut head = row().gap_1().flex_none().child(button(
            cx,
            "import",
            format!("{} Bible XML", tr("Import")),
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
                .child(command("search", &tr("Find"), Action::Find));
        }
        head = head
            .child(command("", &tr("Select all"), Action::All))
            .child(command("clear", &tr("Clear"), Action::Clear))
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
        } else if !browser.suggestions.is_empty() {
            head = head.child(format!("{} suggested", browser.suggestions.len()));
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
        let tab = self.scripture.tab;
        let shelf = &self.scripture.shelf;
        let nav = col()
            .w(px(102.))
            .flex_none()
            .child(choice(
                &tr("Verses"),
                tab == Tab::Browse,
                Action::Tab(Tab::Browse),
            ))
            .child(choice(
                &tr("Favorites"),
                tab == Tab::Favorites,
                Action::Tab(Tab::Favorites),
            ))
            .child(choice(
                &tr("History"),
                tab == Tab::History,
                Action::Tab(Tab::History),
            ))
            .when(browser.secondary.is_some(), |d| {
                d.child(choice(
                    "Link books",
                    tab == Tab::Link,
                    Action::Tab(Tab::Link),
                ))
            });
        let shell = row().w_full().h(px(122.)).flex_none().gap_2().child(nav);
        if tab != Tab::Browse {
            head = row().gap_2().flex_none().child(command(
                "previous",
                "Back to verses",
                Action::Tab(Tab::Browse),
            ));
            if tab == Tab::Link
                && let Some(b) = &browser.secondary
            {
                let primary = &edition.books[browser.book].name;
                let link = shelf.mapping(&edition.name, &b.name, primary);
                let chapter = &edition.books[browser.book].chapters[browser.chapter].label;
                let shift = shelf.offset(&edition.name, &b.name, primary, chapter);
                head = head
                    .child(format!("{primary} {chapter} • Verse offset {shift:+}"))
                    .child(command("", "−1", Action::Offset(-1)))
                    .child(command("", "+1", Action::Offset(1)))
                    .child(command("", "Reset", Action::Offset(0)))
                    .child(command("clear", "Match by name", Action::Link(None)))
                    .child(format!(
                        "{} • {} → Choose the corresponding book in {}",
                        edition.name, primary, b.name
                    ));
                let books = col()
                    .id("parallel-books")
                    .flex_1()
                    .h_full()
                    .overflow_y_scroll()
                    .children(b.books.iter().enumerate().map(|(i, book)| {
                        choice(
                            &book.name,
                            link == Some(book.name.as_str()),
                            Action::Link(Some(i)),
                        )
                    }));
                return (head, shell.child(books));
            }
            let list = if tab == Tab::History {
                if !shelf.history.is_empty() {
                    head = head.child(command("clear", "Clear history", Action::ClearHistory));
                }
                &shelf.history
            } else {
                &shelf.favorites
            };
            head = head.child("Choose a passage to review its verses and editions.");
            let mut saved = col()
                .id(("saved-readings", tab as usize))
                .flex_1()
                .h_full()
                .overflow_y_scroll();
            if list.is_empty() {
                saved = saved.child(if tab == Tab::History {
                    "Passages appear here when you add them to a project."
                } else {
                    "Select verses and choose ★ Save to keep a favorite."
                });
            }
            for (i, entry) in list.iter().enumerate() {
                let pair = entry.other.as_ref().map_or_else(
                    || entry.edition.clone(),
                    |b| format!("{} + {}", entry.edition, b),
                );
                saved = saved.child(
                    row()
                        .w_full()
                        .gap_1()
                        .flex_none()
                        .child(div().flex_1().min_w_0().child(choice(
                            &format!("{}   •   {pair}", entry.title()),
                            false,
                            Action::Recall(i),
                        )))
                        .child(command("close", &tr("Remove"), Action::Remove(i))),
                );
            }
            return (head, shell.child(saved));
        }
        let favorite = shelf.is_favorite(browser);
        head = head.child(command(
            "",
            &format!("★ {}", tr(if favorite { "Remove" } else { "Save" })),
            Action::Favorite,
        ));
        let versions = column("scripture-editions", 180.).children(
            browser.catalog.paths.iter().enumerate().map(|(i, path)| {
                let title = edition::title(path);
                let active = title == edition.name;
                let compared = browser.secondary.as_ref().is_some_and(|b| b.name == title);
                row()
                    .w_full()
                    .flex_none()
                    .child(div().min_w_0().flex_1().child(choice(
                        title,
                        active,
                        Action::Version(i),
                    )))
                    .when(!active, |d| {
                        d.child(
                            command(
                                "",
                                if compared { "Unpair" } else { "+ Pair" },
                                Action::Compare(i),
                            )
                            .when(compared, |c| c.text_color(crate::theme::chrome(0xff82c3))),
                        )
                    })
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
        if !browser.suggestions.is_empty() {
            verses = verses.child(
                div()
                    .px_2()
                    .text_xs()
                    .child("Suggested references · Choose one to review privately"),
            );
            for (index, suggestion) in browser.suggestions.iter().enumerate() {
                let first = &edition.verses[suggestion.rows[0]].1;
                let review = Action::Review {
                    generation: self.scripture.generation,
                    revision: browser.revision,
                    index,
                };
                verses = verses.child(
                    row()
                        .gap_2()
                        .w_full()
                        .min_w_0()
                        .flex_none()
                        .child(command("search", &suggestion.title, review))
                        .child(
                            div()
                                .min_w_0()
                                .flex_1()
                                .truncate()
                                .child(first.chars().take(160).collect::<String>()),
                        ),
                );
            }
        } else if browser.from_caption {
            verses = verses.child("No reference identified. Try a book, chapter and verse.");
        } else if browser.pending_query {
            verses =
                verses.child("Press Enter or choose Find. Try “John chapter three verse sixteen”.");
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
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .when(browser.secondary.is_some(), |d| {
                                d.child(
                                    div()
                                        .text_xs()
                                        .text_color(crate::theme::chrome(0xbcbccc))
                                        .child(edition.name.clone()),
                                )
                            })
                            .child(div().child(text.clone())),
                    )
                    .when_some(browser.secondary.as_ref(), |d, b| {
                        let other = shelf.secondary(&edition.name, b, reference);
                        let label = other
                            .map_or_else(|| b.name.clone(), |(r, _)| format!("{} • {r}", b.name));
                        let mut label = label;
                        if let Some((left, _)) = reference.rsplit_once(':')
                            && let Some((book, ch)) = left.rsplit_once(' ')
                        {
                            let shift = shelf.offset(&edition.name, &b.name, book, ch);
                            if shift != 0 {
                                label.push_str(&format!(" ({shift:+})"));
                            }
                        }
                        d.child(
                            col()
                                .flex_1()
                                .min_w_0()
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(crate::theme::chrome(0xbcbccc))
                                        .child(label),
                                )
                                .child(match other {
                                    Some((_, body)) => div().child(body.clone()),
                                    None => div()
                                        .text_color(crate::theme::chrome(0xff82c3))
                                        .child("No unique match. Check Link books."),
                                }),
                        )
                    })
                    .on_click(cx.listener(move |desk, _, w, cx| {
                        desk.handle(Cmd::Scripture(Action::Toggle(i)), w, cx)
                    })),
            );
        }
        (
            head,
            shell
                .child(versions)
                .child(books)
                .child(chapters)
                .child(verses),
        )
    }
}
