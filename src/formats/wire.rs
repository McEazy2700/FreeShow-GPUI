//! ProPresenter 7 .pro is a protobuf Presentation. Field numbers follow
//! FreeShow public/proto/{presentation,cue,action,slide,graphicsData}.proto.
//! Only walk known paths. Unknown length-delimited data is skipped in place.
use super::*;
#[derive(Default)]
struct Message<'d>(Vec<(u32, &'d [u8])>);
fn varint(d: &[u8], i: &mut usize) -> Result<u64> {
    let mut n = 0;
    for shift in (0..=63).step_by(7) {
        let byte = *d.get(*i).context("Truncated ProPresenter field")?;
        *i += 1;
        ensure!(shift != 63 || byte <= 1, "ProPresenter integer overflow");
        n |= ((byte & 127) as u64) << shift;
        if byte < 128 {
            return Ok(n);
        }
    }
    anyhow::bail!("Invalid ProPresenter varint")
}
impl<'d> Message<'d> {
    fn parse(d: &'d [u8]) -> Result<Self> {
        let mut i = 0;
        let mut out = Self::default();
        while i < d.len() {
            ensure!(out.0.len() < 65536, "Too many ProPresenter fields");
            let tag = u32::try_from(varint(d, &mut i)?)?;
            ensure!(tag > 7, "Invalid ProPresenter field number");
            let start = i;
            let field = match tag & 7 {
                0 => {
                    varint(d, &mut i)?;
                    &d[start..i]
                }
                kind @ (1 | 2 | 5) => {
                    let len = match kind {
                        1 => 8,
                        5 => 4,
                        _ => usize::try_from(varint(d, &mut i)?)?,
                    };
                    ensure!(len <= d.len() - i, "Truncated ProPresenter data");
                    i += len;
                    &d[i - len..i]
                }
                _ => anyhow::bail!("Unsupported ProPresenter wire type"),
            };
            out.0.push((tag, field));
        }
        Ok(out)
    }
    fn field(&self, n: u32, kind: u32) -> &'d [u8] {
        self.0
            .iter()
            .rev()
            .find(|(tag, _)| *tag == n * 8 + kind)
            .map_or(&[], |(_, v)| *v)
    }
    fn repeated(&self, n: u32) -> impl Iterator<Item = Result<Message<'d>>> + '_ {
        self.0
            .iter()
            .filter(move |(k, _)| *k == n * 8 + 2)
            .map(|(_, bytes)| Self::parse(bytes))
    }
    fn child(&self, n: u32) -> Result<Self> {
        Self::parse(self.field(n, 2))
    }
    fn text(&self, n: u32) -> Result<&'d str> {
        Ok(std::str::from_utf8(self.field(n, 2))?)
    }
    fn key(&self, n: u32) -> Result<String> {
        self.child(n)?.identifier()
    }
    fn identifier(&self) -> Result<String> {
        let value = self.text(1)?;
        ensure!(value.len() <= 256, "Invalid ProPresenter identifier");
        Ok(value.to_owned())
    }
    fn integer(&self, n: u32) -> u64 {
        let bytes = self.field(n, 0);
        if bytes.is_empty() {
            return 0;
        }
        varint(bytes, &mut 0).unwrap_or(0)
    }
    fn double(&self, n: u32) -> f64 {
        self.field(n, 1)
            .try_into()
            .map(f64::from_le_bytes)
            .ok()
            .filter(|v| v.is_finite())
            .unwrap_or_default()
    }
    fn rgb(&self) -> String {
        color([1, 2, 3].map(|n| {
            self.field(n, 5)
                .try_into()
                .map(f32::from_le_bytes)
                .unwrap_or_default()
                .clamp(0., 1.) as f64
        }))
    }
}

fn cue(c: &Message<'_>, budget: &mut Budget, source: &Path) -> Result<Slide> {
    budget.slide()?;
    let mut slide = Slide {
        label: c.text(2)?.to_owned(),
        disabled: c.integer(12) == 0,
        ..Default::default()
    };
    if c.integer(3) == 1 && c.integer(5) == 3 {
        slide.delay = c.double(13).round().clamp(0., 86400.) as u32;
    }
    for action in c.repeated(10) {
        let a = action?;
        let media = a.child(20)?.child(5)?.child(2)?;
        if !media.text(1)?.is_empty() {
            slide.background = media.text(1)?.into();
        }
        let presentation = a.child(23)?.child(2)?;
        if presentation.0.is_empty() {
            if media.0.is_empty() {
                budget.warn("non-slide actions");
            }
            continue;
        }
        let base = presentation.child(1)?;
        let size = base.child(6)?;
        let view = canvas(size.double(1), size.double(2));
        if base.integer(4) != 0 {
            slide.fill = Some(base.child(5)?.rgb());
        }
        let notes = presentation.child(2)?.field(1, 2);
        if !notes.is_empty() {
            slide.notes = rtf::read(notes, 1., budget)?.plain;
        }
        if !presentation.field(5, 2).is_empty() {
            budget.warn("transitions");
        }
        for element in base.repeated(1) {
            budget.item()?;
            let wrapper = element?;
            if !wrapper.field(2, 2).is_empty()
                || !wrapper.field(3, 2).is_empty()
                || !wrapper.field(6, 2).is_empty()
            {
                budget.warn("builds and data links");
            }
            let object = wrapper.child(1)?;
            if object.integer(16) != 0 {
                continue;
            }
            let bounds = object.child(3)?;
            let origin = bounds.child(1)?;
            let size = bounds.child(2)?;
            let rect = [
                origin.double(1),
                origin.double(2),
                size.double(1),
                size.double(2),
            ];
            let text = object.child(13)?;
            let shape = object.child(8)?.child(3)?;
            let mut paint = String::new();
            let fill = object.child(9)?;
            if fill.integer(4) != 0 {
                if !fill.field(1, 2).is_empty() {
                    let color = fill.child(1)?;
                    let alpha = color
                        .field(4, 5)
                        .try_into()
                        .map(f32::from_le_bytes)
                        .unwrap_or(1.)
                        .clamp(0., 1.);
                    paint.push_str(&format!(
                        "background-color:{}{:02x};",
                        color.rgb(),
                        (alpha * 255.).round() as u8
                    ));
                } else if !fill.field(3, 2).is_empty() {
                    let media = fill.child(3)?.child(2)?;
                    let raw = title(media.text(1)?, media.text(2)?);
                    if let Some(local) = media_path(raw, source).filter(|p| !crate::video::video(p))
                    {
                        if !local.is_file() {
                            budget.warn("missing local media");
                        }
                        slide.items.push(json!({"type":"media","id":id(),"style":box_style(Some(rect),view),"src":local}));
                    } else {
                        budget.warn("external or unsupported media");
                    }
                } else {
                    budget.warn("gradient or effect fills");
                }
            }
            let stroke = object.child(10)?;
            if stroke.integer(5) != 0 {
                let width = (stroke.double(2) * view[0]).clamp(0., 100.);
                paint.push_str(&format!(
                    "border:{width:.2}px solid {};",
                    stroke.child(3)?.rgb()
                ));
            }
            if !paint.is_empty() {
                match shape.integer(1) {
                    2 => paint.push_str("border-radius:50%;"),
                    11 => paint.push_str(&format!(
                        "border-radius:{:.2}px;",
                        shape.child(2)?.double(1).clamp(0., 1.)
                            * view[0]
                            * rect[2].min(rect[3])
                            * 0.5
                    )),
                    0 | 1 => {}
                    _ => budget.warn("nonrectangular geometry"),
                }
            }
            if text.field(5, 2).is_empty() {
                if !paint.is_empty() {
                    slide.items.push(json!({"type":"shape","id":id(),"style":format!("{}{paint}",box_style(Some(rect),view))}));
                } else if fill.field(3, 2).is_empty() {
                    budget.warn("graphics");
                }
                continue;
            }
            if object.double(4) != 0. {
                budget.warn("rotations");
            }
            let vertical = match text.integer(6) {
                0 => "flex-start",
                2 => "flex-end",
                _ => "center",
            };
            let body = rtf::read(text.field(5, 2), view[0], budget)?;
            let mut item = text_item(body, Some(rect), view, vertical);
            if !paint.is_empty() {
                item["style"] = json!(format!("{}{paint}", string(&item["style"])));
            }
            if object.integer(6) == 1 {
                item["locked"] = json!(true);
            }
            slide.items.push(item);
        }
    }
    Ok(slide)
}
pub(super) fn read(data: &[u8], source: &Path) -> Result<Deck> {
    let root = Message::parse(data)?;
    let ccli = root.child(14)?;
    let number = |n| match ccli.integer(n) {
        0 => String::new(),
        v => v.to_string(),
    };
    let mut deck = Deck {
        key: root.key(2)?,
        title: root.text(3)?.into(),
        notes: root.text(7)?.into(),
        selected: root.key(10)?,
        meta: json!({"author":ccli.text(1)?,"artist":ccli.text(2)?,"title":ccli.text(3)?,"publisher":ccli.text(4)?,"year":number(5),"CCLI":number(6),"key":root.text(22)?}),
        ..Deck::default()
    };
    if !root.field(17, 2).is_empty() {
        deck.budget.warn("timeline");
    }
    let mut cues = HashMap::new();
    let mut order = vec![];
    for message in root.repeated(13) {
        let message = message?;
        let mut key = message.key(1)?;
        if key.is_empty() {
            key = id();
        }
        let slide = cue(&message, &mut deck.budget, source)?;
        ensure!(
            cues.insert(key.clone(), slide).is_none(),
            "Duplicate ProPresenter cue"
        );
        order.push(key);
    }
    for group in root.repeated(12) {
        let group = group?;
        let props = group.child(1)?;
        let mut model = Group {
            key: props.key(1)?,
            title: props.text(2)?.into(),
            ..Default::default()
        };
        if !props.field(3, 2).is_empty() {
            model.accent = Some(props.child(3)?.rgb());
        }
        for key in group.repeated(2) {
            if let Some(slide) = cues.remove(&key?.identifier()?) {
                model.slides.push(slide);
            } else {
                deck.budget.warn("missing or duplicate cue references");
            }
        }
        deck.groups.push(model);
    }
    for key in order {
        if let Some(s) = cues.remove(&key) {
            deck.groups.push(Group {
                key,
                slides: vec![s],
                ..Default::default()
            });
        }
    }
    let mut refs = 0;
    for a in root.repeated(11) {
        let a = a?;
        let mut order = vec![];
        for key in a.repeated(3) {
            refs += 1;
            ensure!(refs <= 100_000, "Too many arrangement references");
            order.push(key?.identifier()?);
        }
        deck.plans.push(Arrangement {
            key: a.key(1)?,
            name: a.text(2)?.into(),
            order,
        });
    }
    Ok(deck)
}
