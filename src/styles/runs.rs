// Loaded as a child of rich to keep GPUI runs and metric internals private.
use super::{Rich, Typography};
use gpui::{FontStyle, FontWeight, rgb};
use std::sync::Arc;
impl Rich {
    pub(crate) fn for_output(
        &self,
        scale: f32,
        fg: Option<u32>,
        bold: Option<bool>,
        italic: Option<bool>,
        center: bool,
        family: Option<&str>,
    ) -> Self {
        let mut runs = self.runs.clone();
        if fg.is_some() || bold.is_some() || italic.is_some() || family.is_some() {
            for run in Arc::make_mut(&mut runs) {
                if let Some(name) = family {
                    run.font.family = name.to_owned().into();
                }
                if let Some(c) = fg {
                    run.color = rgb(c).into();
                }
                if let Some(on) = bold {
                    run.font.weight = if on {
                        FontWeight::BOLD
                    } else {
                        FontWeight::NORMAL
                    };
                }
                if let Some(on) = italic {
                    run.font.style = if on {
                        FontStyle::Italic
                    } else {
                        FontStyle::Normal
                    };
                }
            }
        }
        let typography = self.typography.as_ref().map(|info| {
            let mut metrics = info.metrics.clone();
            for m in &mut metrics {
                m.spacing.scaled(scale);
                m.points = (m.points * scale).clamp(6., 400.);
                if center {
                    m.align = 0.5;
                }
            }
            Typography::new(metrics)
        });
        Self {
            casing: self
                .casing
                .as_ref()
                .and_then(|plan| super::Plan::new(plan.cases.clone())),
            runs,
            typography,
            size: Default::default(),
        }
    }
}
