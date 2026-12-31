use super::*;
use crate::{Cmd, Desk, Show, json};
use gpui::{Context, RenderImage, Window};

fn pixel(css: &str, mut p: [u8; 4]) -> [u8; 4] {
    if let Some(plan) = Plan::combine(None, css) {
        plan.apply(&mut p);
    }
    p
}

#[test]
fn default_preserves_source_and_bounded_input_never_executes_css() {
    for input in [
        "",
        "none",
        "brightness(100%) contrast(1) saturate(1) hue-rotate(360deg) blur(0px) opacity(1)",
        "url(file:///not-a-resource)",
        "hue-rotate(inf)",
        "brightness(-1)",
        "brightness(NaN)",
        "color(display-p3 1 1 1)",
        "contrast(1) unknown(2)",
        "brightness(calc(1 + 2))",
    ] {
        assert!(Plan::combine(None, input).is_none(), "{input}");
    }
    assert!(Plan::combine(None, &"brightness(0.5)".repeat(MAX_OPS + 1)).is_none());
    assert_eq!(
        pixel("brightness(50%) blur(2px)", [10, 80, 180, 255]),
        [5, 40, 90, 255]
    );
    assert_eq!(
        pixel("brightness(200%) contrast(50%)", [50, 125, 190, 255]),
        [114, 189, 191, 255]
    );
    assert_eq!(
        pixel("opacity(.5) invert(1)", [40, 90, 170, 192]),
        [215, 165, 85, 96]
    );
}

#[test]
fn css_color_matrices_are_applied_to_bgra_in_the_written_order() {
    let red = [0, 0, 255, 255];
    assert_eq!(pixel("grayscale(100%)", red), [54, 54, 54, 255]);
    assert_eq!(pixel("saturate(0)", [0, 255, 0, 65]), [182, 182, 182, 65]);
    assert_eq!(pixel("sepia(1)", red), [69, 89, 100, 255]);
    let hue = pixel("hue-rotate(90deg)", red);
    assert_eq!(hue, [0, 91, 0, 255]);
    assert_eq!(hue, pixel("hue-rotate(.25turn)", red));
    assert_eq!(hue, pixel("hue-rotate(-270deg)", red));
    assert_ne!(
        pixel("invert(1) brightness(.5)", red),
        pixel("brightness(.5) invert(1)", red)
    );
}

fn fixture() -> Show {
    let mut s = Show::new(
        "Inherited",
        &[("One", "first"), ("Two", "repeat"), ("Three", "skip")],
    );
    s.data["media"] = json!({"a":{"path":"one.png","filters":"brightness(.5)"},"b":{"path":"clip.mp4","filter":"contrast(0)"}});
    let refs = s.order();
    refs[0]["background"] = json!("a");
    refs[0]["filter"] = json!("invert(1)");
    refs[2]["background"] = json!("b");
    refs[2]["disabled"] = json!(true);
    let second = refs[1].clone();
    refs.push(second.clone());
    refs.push(second);
    refs[4]["actions"] = json!({"clearBackground":true});
    s.compile().unwrap();
    s
}

#[test]
fn media_filters_follow_inheritance_and_layout_filters_stay_local() {
    let s = fixture();
    let mut results = Vec::new();
    for c in &s.cues {
        let mut p = [40, 100, 160, 200];
        if let Some(plan) = &c.adjustment {
            plan.apply(&mut p);
        }
        results.push(p);
    }
    assert_eq!(
        results,
        [
            [235, 205, 175, 200],
            [20, 50, 80, 200],
            [128, 128, 128, 200],
            [20, 50, 80, 200],
            [40, 100, 160, 200]
        ]
    );
    assert!(Arc::ptr_eq(
        s.cues[1].adjustment.as_ref().unwrap(),
        s.cues[3].adjustment.as_ref().unwrap()
    ));
}

#[test]
fn edits_detach_child_layout_only_and_keep_custom_css_until_reset() {
    let mut s = fixture();
    let parent = s.cues[0].id.clone();
    let child = s.cues[1].id.clone();
    s.data["slides"][&parent]["children"] = json!([child]);
    s.order()[0]["children"] = json!({(&child):{"retain":7,"filter":"unknown(5px) contrast(80%)"}});
    s.compile().unwrap();
    let before = s.data.clone();
    let c = s.cues[1].clone();
    assert!(c.child);
    let step = Change::Step(Channel::Contrast, -1);
    assert!(adjust(&mut s, &c, step).is_err());
    assert_eq!(s.data, before);
    adjust(&mut s, &c, Change::Reset).unwrap();
    adjust(&mut s, &c, step).unwrap();
    let copy = Show::parse(std::str::from_utf8(&s.export().unwrap()).unwrap()).unwrap();
    assert_eq!(
        copy.options(&copy.cues[1]),
        &json!({"retain":7,"filter":"contrast(0.9)"})
    );
    assert_eq!(copy.options(&copy.cues[0])["filter"], "invert(1)");
    assert_eq!(copy.data["media"], before["media"]);
    assert!(copy.options(&copy.cues[2])["filter"].is_null());
}

#[test]
fn paused_motion_reuses_original_pixels_and_default_avoids_a_copy() {
    let image = ::image::RgbaImage::from_raw(1, 1, vec![20, 100, 160, 255]).unwrap();
    let raw = Arc::new(RenderImage::new([::image::Frame::new(image)]));
    let mut cache = Video::default();
    assert!(Arc::ptr_eq(
        &raw,
        &cache.next(Some(raw.clone()), None).unwrap()
    ));
    let dim = Plan::combine(None, "brightness(.5)");
    assert_eq!(
        cache.next(None, dim.as_ref()).unwrap().as_bytes(0).unwrap(),
        [10, 50, 80, 255]
    );
    assert!(cache.next(None, dim.as_ref()).is_none());
    assert!(Arc::ptr_eq(&raw, &cache.next(None, None).unwrap()));
    assert_eq!(raw.as_bytes(0).unwrap(), [20, 100, 160, 255]);
}

impl Desk {
    pub(crate) fn exercise_filters(&mut self, step: usize, w: &mut Window, cx: &mut Context<Self>) {
        match step {
            0 => {
                if self.locked {
                    self.handle(Cmd::Lock, w, cx);
                }
                self.handle(Cmd::New, w, cx);
                self.handle(Cmd::Page("Show"), w, cx);
                self.handle(Cmd::Take(0), w, cx);
                self.handle(Cmd::Page("Edit"), w, cx);
                self.handle(Cmd::Filter(Change::Step(Channel::Brightness, -1)), w, cx);
                assert_eq!(
                    self.show().options(self.cue())["filter"],
                    "brightness(0.9)",
                    "{}",
                    self.status
                );
                self.handle(Cmd::Filter(Change::Step(Channel::Blur, 1)), w, cx);
                assert_eq!(
                    self.show().options(self.cue())["filter"],
                    "brightness(0.9) blur(2px)"
                );
                assert!(self.screen.current.as_ref().unwrap().adjustment.is_none());
            }
            _ => {
                self.handle(Cmd::Filter(Change::Reset), w, cx);
                assert!(self.cue().adjustment.is_none());
                self.handle(Cmd::Undo(false), w, cx);
                assert!(self.cue().adjustment.is_some());
                self.handle(Cmd::Page("Show"), w, cx);
                self.handle(Cmd::Take(0), w, cx);
                assert!(self.screen.current.as_ref().unwrap().adjustment.is_some());
            }
        }
    }
}

#[test]
fn media_and_occurrence_blurs_combine_by_variance_and_reset_independently() {
    let mut s = fixture();
    s.data["media"]["a"]["filters"] = json!("blur(3px)");
    s.order()[0]["filter"] = json!("blur(4px)");
    s.compile().unwrap();
    assert_eq!(s.cues[0].adjustment.as_ref().unwrap().sigma, 5.);
    assert_eq!(s.cues[1].adjustment.as_ref().unwrap().sigma, 3.);
    let cue = s.cues[0].clone();
    adjust(&mut s, &cue, Change::Step(Channel::Blur, -1)).unwrap();
    assert_eq!(s.options(&cue)["filter"], "blur(2px)");
    adjust(&mut s, &cue, Change::Reset).unwrap();
    s.compile().unwrap();
    assert_eq!(s.cues[0].adjustment.as_ref().unwrap().sigma, 3.);
    for invalid in ["blur(50%)", "blur(NaN)", "blur(-1px)", "blur(1em)"] {
        assert!(operations(invalid).is_none());
    }
    assert_eq!(Plan::combine(None, "blur(120px)").unwrap().sigma, 100.);
}

#[test]
fn changing_filter_while_a_blur_is_pending_cannot_restore_a_stale_frame() {
    use std::time::{Duration, Instant};
    let raw = ::image::RgbaImage::from_raw(7, 3, [10, 30, 50, 255].repeat(21)).unwrap();
    let frame = Arc::new(RenderImage::new([::image::Frame::new(raw)]));
    let mut cache = Video::default();
    let first = Plan::combine(None, "blur(3px)");
    let second = Plan::combine(None, "blur(2px) invert(1)");
    let wait = cache.next(Some(frame.clone()), first.as_ref()).unwrap();
    assert_eq!(wait.as_bytes(0).unwrap(), [0, 0, 0, 255]);
    let wait = cache.next(None, second.as_ref()).unwrap();
    assert_eq!(wait.as_bytes(0).unwrap(), [0, 0, 0, 255]);
    let start = Instant::now();
    loop {
        if let Some(result) = cache.next(None, second.as_ref()) {
            assert_eq!(result.as_bytes(0).unwrap(), [245, 225, 205, 255].repeat(21));
            break;
        }
        assert!(
            start.elapsed() < Duration::from_secs(5),
            "No processed frame"
        );
        std::thread::sleep(Duration::from_millis(1));
    }
    assert!(Arc::ptr_eq(&cache.next(None, None).unwrap(), &frame));
}
