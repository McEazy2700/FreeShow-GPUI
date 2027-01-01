use super::{Action, Frames};
use crate::{Cmd, Desk, Layer, col, row, ui::button};
use gpui::{Context, Div, div, img, prelude::*, px, relative, rgb};

pub(crate) fn draw(holder: Div, layer: &Layer, frames: Option<&Frames>) -> Div {
    let Some(frames) = frames else {
        // Static slide-grid and edit previews never open a file.
        return holder
            .bg(rgb(0x17293b))
            .items_center()
            .justify_center()
            .text_color(rgb(0xaed0ed))
            .text_size(px(12.))
            .child("Video");
    };
    let Some(picture) = layer.video.as_ref().and_then(|source| frames.get(source)) else {
        return holder;
    };
    let image = img(picture.clone()).object_fit(layer.fit.mode());
    if let Some(crop) = &layer.crop {
        let Some([x, y, w, h]) = crop.inner() else {
            return holder;
        };
        holder.child(
            image
                .absolute()
                .left(relative(x))
                .top(relative(y))
                .w(relative(w))
                .h(relative(h)),
        )
    } else {
        holder.child(image.size_full())
    }
}

impl Desk {
    pub(crate) fn slide_video_tray(&self, cx: &Context<Self>) -> (Div, Div) {
        let control =
            |label: &'static str, action| button(cx, "", label, Cmd::SlideVideo(action)).px_2();
        let deck = &self.slide_videos;
        if let Some(review) = &deck.review {
            let mut body = col().w_full().gap_2().child(concat!(
                "Only enable files you trust. These exact videos can play muted on later slides ",
                "until Stop items or Clear all."
            ));
            for source in &review.paths {
                let s = source.path.to_string_lossy();
                // Soft breaks keep long paths fully readable in narrow drawers.
                let path = s
                    .chars()
                    .enumerate()
                    .fold(String::new(), |mut out, (i, c)| {
                        if i > 0 && i % 32 == 0 {
                            out.push('\u{200b}');
                        }
                        out.push(c);
                        out
                    });
                body = body.child(div().w_full().flex_none().child(format!(
                    "{} • {}{}",
                    if source.repeat { "Loop" } else { "Once" },
                    source.clip.map(|c| c.label()).unwrap_or_default(),
                    path
                )));
            }
            return (
                row()
                    .gap_2()
                    .child("Review slide videos")
                    .child(control("Cancel", Action::Cancel)),
                body.child(row().child(
                    control("Enable and play", Action::Allow).bg(crate::theme::chrome(0x9c2542)),
                )),
            );
        }
        let (player, details) = self.player_tray(cx);
        let source = self
            .screen
            .current
            .as_ref()
            .is_some_and(|cue| cue.layers.iter().any(|l| l.video.is_some()));
        let mut row = row().gap_1();
        if !deck.playing.is_empty() {
            row = row
                .child("Slide videos • muted")
                .child(control(
                    if deck.paused {
                        "Resume items"
                    } else {
                        "Pause items"
                    },
                    Action::Pause(!deck.paused),
                ))
                .child(control("Restart items", Action::Restart));
        } else if source && !self.screen.hide_bg {
            row = row.child(
                control("Review slide videos", Action::Review).bg(crate::theme::chrome(0x7a2357)),
            );
        }
        if !deck.permits.is_empty() {
            row = row.child(control("Stop items", Action::Stop));
        }
        (row.child(player), details)
    }
}
