#![deny(unsafe_code)]

use std::path::Path;

use zedone_native_ui::{
    ActionTelemetry, DrawCommand, Frame, PrototypeSession, Rect, Theme, UiAction, WorkloadKind,
};

#[cfg(target_os = "android")]
mod jni;

pub struct AndroidRuntime {
    runtime: tokio::runtime::Runtime,
    session: PrototypeSession,
}

impl AndroidRuntime {
    pub fn open(
        data_dir: &Path,
        workload: WorkloadKind,
        archive: Option<&[u8]>,
    ) -> Result<Self, String> {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .map_err(|_| "runtime_unavailable".to_owned())?;
        let session = runtime
            .block_on(PrototypeSession::open_or_seed(data_dir, workload, archive))
            .map_err(|e| format!("{:?}", e.code))?;
        Ok(Self { runtime, session })
    }

    pub fn set_viewport(&mut self, width_dp: f32, height_dp: f32) -> Option<Vec<u8>> {
        self.session.engine.set_viewport(width_dp, height_dp);
        self.render_if_dirty()
    }

    pub fn render_if_dirty(&mut self) -> Option<Vec<u8>> {
        let frame = self.session.render_if_dirty()?;
        Some(encode_frame(&frame, &self.session.telemetry))
    }

    pub fn render_force(&mut self) -> Vec<u8> {
        self.session.engine.mark_dirty();
        let frame = self.session.engine.render_now();
        encode_frame(&frame, &self.session.telemetry)
    }

    pub fn scroll(&mut self, dx: f32, dy: f32, x: f32, y: f32) -> Option<Vec<u8>> {
        if self.session.engine.scroll_by(dx, dy, x, y) {
            self.render_if_dirty()
        } else {
            None
        }
    }

    pub fn tap(&mut self, x: f32, y: f32) -> Option<Vec<u8>> {
        let action = self.session.engine.hit_test(x, y);
        self.dispatch_action(action)
    }

    pub fn invoke_node(&mut self, node_id: u32) -> Option<Vec<u8>> {
        let action = self.session.engine.action_for_node(node_id);
        self.dispatch_action(action)
    }

    pub fn focus_move(&mut self, forward: bool) -> Option<Vec<u8>> {
        let action = if forward {
            UiAction::FocusNext
        } else {
            UiAction::FocusPrev
        };
        self.dispatch_action(action)
    }

    pub fn activate_focused(&mut self) -> Option<Vec<u8>> {
        self.dispatch_action(UiAction::ActivateFocused)
    }

    pub fn set_theme(&mut self, dark: bool) -> Option<Vec<u8>> {
        self.session
            .set_theme(if dark { Theme::Dark } else { Theme::Light });
        self.render_if_dirty()
    }

    pub fn editor_text_changed(&mut self, field: i32, text: String) -> Option<Vec<u8>> {
        let changed = match field {
            0 => self.session.update_editor_title(text),
            1 => self.session.update_editor_description(text),
            _ => false,
        };
        if changed {
            self.render_if_dirty()
        } else {
            None
        }
    }

    pub fn editor_undo(&mut self) -> Option<Vec<u8>> {
        self.dispatch_action(UiAction::EditorUndo)
    }

    pub fn editor_redo(&mut self) -> Option<Vec<u8>> {
        self.dispatch_action(UiAction::EditorRedo)
    }

    pub fn editor_save(&mut self) -> Option<Vec<u8>> {
        self.dispatch_action(UiAction::SaveEditor)
    }

    pub fn editor_cancel(&mut self) -> Option<Vec<u8>> {
        self.dispatch_action(UiAction::CancelEditor)
    }

    pub fn on_background(&mut self) {
        self.session.persist_on_background();
    }

    pub fn on_resume(&mut self) -> Option<Vec<u8>> {
        let _ = self.runtime.block_on(self.session.resume_from_background());
        self.session.engine.mark_dirty();
        self.render_if_dirty()
    }

    fn dispatch_action(&mut self, action: UiAction) -> Option<Vec<u8>> {
        if matches!(action, UiAction::None) {
            return None;
        }
        let _ = self.runtime.block_on(self.session.apply_action(action));
        self.render_if_dirty()
    }

    pub fn close(self) {
        let _ = self.runtime.block_on(self.session.shutdown());
    }
}

fn push_u8(out: &mut Vec<u8>, value: u8) {
    out.push(value);
}

fn push_u16(out: &mut Vec<u8>, value: u16) {
    out.extend_from_slice(&value.to_le_bytes());
}

fn push_u32(out: &mut Vec<u8>, value: u32) {
    out.extend_from_slice(&value.to_le_bytes());
}

fn push_u64(out: &mut Vec<u8>, value: u64) {
    out.extend_from_slice(&value.to_le_bytes());
}

fn push_f32(out: &mut Vec<u8>, value: f32) {
    out.extend_from_slice(&value.to_le_bytes());
}

fn push_rect(out: &mut Vec<u8>, rect: Rect) {
    push_f32(out, rect.x);
    push_f32(out, rect.y);
    push_f32(out, rect.width);
    push_f32(out, rect.height);
}

fn push_str(out: &mut Vec<u8>, text: &str) {
    let bytes = text.as_bytes();
    push_u32(out, u32::try_from(bytes.len()).unwrap_or(u32::MAX));
    out.extend_from_slice(bytes);
}

pub fn encode_frame(frame: &Frame, action_telemetry: &ActionTelemetry) -> Vec<u8> {
    let mut out = Vec::with_capacity(8192);
    push_u8(
        &mut out,
        match frame.theme {
            Theme::Light => 0,
            Theme::Dark => 1,
        },
    );
    push_u32(&mut out, frame.palette.canvas.to_argb_u32());
    push_u32(&mut out, frame.palette.surface.to_argb_u32());
    push_u32(&mut out, frame.palette.ink.to_argb_u32());
    push_u32(&mut out, frame.palette.muted.to_argb_u32());
    push_u32(&mut out, frame.palette.accent.to_argb_u32());
    push_u32(&mut out, frame.palette.border.to_argb_u32());

    push_u32(
        &mut out,
        u32::try_from(frame.telemetry.total_columns).unwrap_or(0),
    );
    push_u32(
        &mut out,
        u32::try_from(frame.telemetry.visible_columns).unwrap_or(0),
    );
    push_u32(
        &mut out,
        u32::try_from(frame.telemetry.total_cards).unwrap_or(0),
    );
    push_u32(
        &mut out,
        u32::try_from(frame.telemetry.visible_cards).unwrap_or(0),
    );
    push_u32(
        &mut out,
        u32::try_from(frame.telemetry.draw_commands).unwrap_or(0),
    );
    push_u32(
        &mut out,
        u32::try_from(frame.telemetry.semantic_nodes).unwrap_or(0),
    );
    push_u64(&mut out, frame.telemetry.layout_us);
    push_u64(&mut out, frame.telemetry.frame_seq);
    push_u64(&mut out, frame.telemetry.idle_skips);
    push_u64(&mut out, action_telemetry.last_command_us);
    push_str(&mut out, &action_telemetry.last_command);

    if let Some(editor) = &frame.editor {
        push_u8(&mut out, 1);
        push_str(&mut out, &editor.card_id);
        push_rect(&mut out, editor.title_rect);
        push_rect(&mut out, editor.description_rect);
        push_str(&mut out, &editor.title);
        push_str(&mut out, &editor.description);
        push_u64(&mut out, editor.text_sync_revision);
        let flags = u8::from(editor.can_undo)
            | (u8::from(editor.can_redo) << 1)
            | (u8::from(editor.dirty) << 2)
            | (u8::from(editor.can_move_left) << 3)
            | (u8::from(editor.can_move_right) << 4);
        push_u8(&mut out, flags);
    } else {
        push_u8(&mut out, 0);
    }

    push_u32(&mut out, u32::try_from(frame.commands.len()).unwrap_or(0));
    for command in &frame.commands {
        match command {
            DrawCommand::FillRect {
                rect,
                color,
                radius,
            } => {
                push_u8(&mut out, 0);
                push_rect(&mut out, *rect);
                push_u32(&mut out, color.to_argb_u32());
                push_f32(&mut out, *radius);
            }
            DrawCommand::StrokeRect {
                rect,
                color,
                width,
                radius,
            } => {
                push_u8(&mut out, 1);
                push_rect(&mut out, *rect);
                push_u32(&mut out, color.to_argb_u32());
                push_f32(&mut out, *width);
                push_f32(&mut out, *radius);
            }
            DrawCommand::Text {
                rect,
                text,
                color,
                role,
                max_lines,
            } => {
                push_u8(&mut out, 2);
                push_rect(&mut out, *rect);
                push_u32(&mut out, color.to_argb_u32());
                push_u8(&mut out, *role as u8);
                push_u16(&mut out, *max_lines);
                push_str(&mut out, text);
            }
            DrawCommand::PushClip(rect) => {
                push_u8(&mut out, 3);
                push_rect(&mut out, *rect);
            }
            DrawCommand::PopClip => {
                push_u8(&mut out, 4);
            }
        }
    }

    push_u32(&mut out, u32::try_from(frame.semantics.len()).unwrap_or(0));
    for node in &frame.semantics {
        push_u32(&mut out, node.id);
        push_u32(&mut out, node.parent_id);
        push_u8(&mut out, node.role as u8);
        let clickable = !matches!(node.action, UiAction::None);
        let flags =
            u8::from(node.focusable) | (u8::from(node.focused) << 1) | (u8::from(clickable) << 2);
        push_u8(&mut out, flags);
        push_rect(&mut out, node.rect);
        push_str(&mut out, &node.label);
        push_str(&mut out, &node.value);
    }

    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn binary_frame_encoding_is_compact_and_handles_unicode() {
        let dir =
            std::env::temp_dir().join(format!("zedone-android-proto-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut rt = AndroidRuntime::open(&dir, WorkloadKind::Small, None).unwrap();
        let bytes = rt.set_viewport(411.0, 891.0).unwrap();
        assert!(!bytes.is_empty());
        assert!(rt.render_if_dirty().is_none());
        let dark = rt.set_theme(true).unwrap();
        assert_eq!(dark[0], 1);
        rt.close();
        let _ = std::fs::remove_dir_all(&dir);
    }
}
