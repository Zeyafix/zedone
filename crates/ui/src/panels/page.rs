use super::{Action, now};
use crate::{
    Color, DrawCommand, Rect, SemanticNode, SemanticRole, TextRole, UiAction, UiEngine,
    layout::alloc_id, views::RenderCtx,
};

struct Row {
    label: String,
    action: Option<Action>,
}

#[derive(Default)]
pub(crate) struct Page {
    pub admin: bool,
    pub check_updates_at: Option<i64>,
    pub title: String,
    pub generation: u64,
    pub scroll: f32,
    pub(super) home: bool,
    rows: Vec<Row>,
    pub(super) qr: Option<(Vec<Vec<bool>>, i64)>,
}

impl Page {
    pub(super) fn count(&self) -> usize {
        self.rows.len()
    }
    pub(super) fn new(title: &str) -> Self {
        Self {
            title: title.into(),
            ..Default::default()
        }
    }
    pub(super) fn note(&mut self, label: impl Into<String>) {
        self.rows.push(Row {
            label: label.into(),
            action: None,
        });
    }
    pub(super) fn button(&mut self, label: impl Into<String>, action: impl Into<Action>) {
        self.rows.push(Row {
            label: label.into(),
            action: Some(action.into()),
        });
    }
    pub(super) fn confirm(&mut self, label: &str, message: String, action: impl Into<Action>) {
        self.button(label, Action::Confirm(message, Box::new(action.into())));
    }
    pub(super) fn action(&self, index: usize) -> Option<Action> {
        self.rows.get(index)?.action.clone()
    }
    fn width(engine: &UiEngine) -> f32 {
        (engine.viewport_width - 32.).clamp(120., 680.)
    }
    fn height(row: &Row, engine: &UiEngine) -> f32 {
        let n = ((Self::width(engine) - 28.) / (9. * engine.font_scale)).max(1.) as usize;
        let lines: usize = row
            .label
            .lines()
            .map(|s| s.chars().count().max(1).div_ceil(n))
            .sum();
        (lines as f32 * 21. * engine.font_scale + 16.).max(44.)
    }
    fn qr_size(&self, engine: &UiEngine) -> f32 {
        if self.qr.is_some() {
            Self::width(engine).min(340.) + 12.
        } else {
            0.
        }
    }
    pub fn focus_scroll(
        &self,
        engine: &UiEngine,
        index: usize,
        forward: bool,
    ) -> Option<(u32, f32)> {
        let mut y = 12. + self.qr_size(engine);
        let mut candidate = None;
        for (i, row) in self.rows.iter().enumerate() {
            let h = Self::height(row, engine);
            if row.action.is_some() && ((forward && i > index) || (!forward && i < index)) {
                let bottom =
                    (y + h + 12. - engine.viewport_height + engine.topbar_height()).max(0.);
                candidate = Some((i as u32, self.scroll.clamp(bottom.min(y), y)));
                if forward {
                    break;
                }
            }
            y += h + 6.;
        }
        candidate
    }
    pub fn max_scroll(&self, engine: &UiEngine) -> f32 {
        (engine.topbar_height()
            + 32.
            + self.qr_size(engine)
            + self
                .rows
                .iter()
                .map(|r| Self::height(r, engine) + 6.)
                .sum::<f32>()
            - engine.viewport_height)
            .max(0.)
    }
    pub fn render(&self, engine: &UiEngine, root: u32, ctx: &mut RenderCtx<'_>) {
        let width = Self::width(engine);
        let x = (engine.viewport_width - width) * 0.5;
        let top = engine.topbar_height();
        let clip = Rect::new(
            0.,
            top,
            engine.viewport_width,
            (engine.viewport_height - top).max(0.),
        );
        let mut y = top + 12. - self.scroll.min(self.max_scroll(engine));
        ctx.commands.push(DrawCommand::PushClip(clip));
        if let Some((modules, until)) = &self.qr {
            let side = width.min(340.);
            if *until > now() && y + side > top {
                draw_qr(
                    ctx,
                    modules,
                    Rect::new((engine.viewport_width - side) / 2., y, side, side),
                );
            }
            y += self.qr_size(engine);
        }
        for (index, row) in self.rows.iter().enumerate() {
            let height = Self::height(row, engine);
            let rect = Rect::new(x, y, width, height);
            y += height + 6.;
            let id = alloc_id(ctx.next_id);
            let Some(hit) = rect.intersect(clip) else {
                continue;
            };
            let button = row.action.is_some();
            let focused = ctx.interactive && ctx.focused_node_id == Some(id);
            if button {
                ctx.commands.push(DrawCommand::FillRect {
                    rect,
                    color: if focused {
                        ctx.palette.selected
                    } else {
                        ctx.palette.surface
                    },
                    radius: 6.,
                });
                if focused {
                    ctx.commands.push(DrawCommand::StrokeRect {
                        rect,
                        color: ctx.palette.accent,
                        width: 2.,
                        radius: 6.,
                    });
                }
            }
            ctx.commands.push(DrawCommand::Text {
                rect: Rect::new(x + 12., rect.y + 8., width - 24., height - 12.),
                text: row.label.clone(),
                role: if button && height <= 48. {
                    TextRole::Button
                } else {
                    TextRole::CardBody
                },
                color: if button {
                    ctx.palette.accent
                } else {
                    ctx.palette.ink
                },
                max_lines: 255,
            });
            if ctx.interactive {
                ctx.semantics.push(SemanticNode {
                    id,
                    parent_id: root,
                    role: if button {
                        SemanticRole::Button
                    } else {
                        SemanticRole::Status
                    },
                    label: row.label.clone(),
                    value: String::new(),
                    rect: hit,
                    focusable: button,
                    focused,
                    action: if button {
                        UiAction::PanelRow {
                            generation: self.generation,
                            index,
                        }
                    } else {
                        UiAction::None
                    },
                });
            }
        }
        ctx.commands.push(DrawCommand::PopClip);
    }
}

fn draw_qr(ctx: &mut RenderCtx<'_>, matrix: &[Vec<bool>], rect: Rect) {
    let unit = rect.width / (matrix.len() + 8) as f32;
    ctx.commands.push(DrawCommand::FillRect {
        rect,
        color: Color::rgb(255, 255, 255),
        radius: 0.,
    });
    for (i, row) in matrix.iter().enumerate() {
        let mut x = 0;
        while x < row.len() {
            if !row[x] {
                x += 1;
                continue;
            }
            let start = x;
            while x < row.len() && row[x] {
                x += 1
            }
            ctx.commands.push(DrawCommand::FillRect {
                rect: Rect::new(
                    rect.x + (start + 4) as f32 * unit,
                    rect.y + (i + 4) as f32 * unit,
                    (x - start) as f32 * unit,
                    unit,
                ),
                color: Color::rgb(0, 0, 0),
                radius: 0.,
            });
        }
    }
}
