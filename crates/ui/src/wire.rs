use crate::{
    draw::{DrawCommand, Frame, UiAction},
    session::ActionTelemetry,
    style::Theme,
};

fn push_u8(out: &mut Vec<u8>, v: u8) {
    out.push(v);
}

fn push_u16(out: &mut Vec<u8>, v: u16) {
    out.extend_from_slice(&v.to_le_bytes());
}

fn push_u32(out: &mut Vec<u8>, v: u32) {
    out.extend_from_slice(&v.to_le_bytes());
}

fn push_u64(out: &mut Vec<u8>, v: u64) {
    out.extend_from_slice(&v.to_le_bytes());
}

fn push_f32(out: &mut Vec<u8>, v: f32) {
    out.extend_from_slice(&v.to_le_bytes());
}

fn push_str(out: &mut Vec<u8>, text: &str) {
    let bytes = text.as_bytes();
    push_u32(out, bytes.len() as u32);
    out.extend_from_slice(bytes);
}

pub fn encode_frame(frame: &Frame, telemetry: &ActionTelemetry) -> Vec<u8> {
    let mut out = Vec::with_capacity(frame.commands.len() * 44 + frame.semantics.len() * 48 + 256);

    push_u8(&mut out, u8::from(matches!(frame.theme, Theme::Dark)));
    push_f32(&mut out, frame.font_scale);
    push_u32(&mut out, frame.palette.canvas.to_argb());
    push_u32(&mut out, frame.palette.surface.to_argb());
    push_u32(&mut out, frame.palette.ink.to_argb());
    push_u32(&mut out, frame.palette.muted.to_argb());
    push_u32(&mut out, frame.palette.accent.to_argb());
    push_u32(&mut out, frame.palette.border.to_argb());

    push_u32(&mut out, frame.telemetry.total_columns as u32);
    push_u32(&mut out, frame.telemetry.visible_columns as u32);
    push_u32(&mut out, frame.telemetry.total_cards as u32);
    push_u32(&mut out, frame.telemetry.visible_cards as u32);
    push_u32(&mut out, frame.telemetry.draw_commands as u32);
    push_u32(&mut out, frame.telemetry.semantic_nodes as u32);
    push_u64(&mut out, frame.telemetry.layout_us);
    push_u64(&mut out, frame.telemetry.frame_seq);
    push_u64(&mut out, frame.telemetry.idle_skips);
    push_u64(&mut out, telemetry.last_command_us);
    push_str(&mut out, &telemetry.last_command);

    if let Some(editor) = &frame.editor {
        push_u8(&mut out, 1);
        push_str(&mut out, &editor.card_id);
        push_f32(&mut out, editor.title_rect.x);
        push_f32(&mut out, editor.title_rect.y);
        push_f32(&mut out, editor.title_rect.width);
        push_f32(&mut out, editor.title_rect.height);
        push_f32(&mut out, editor.description_rect.x);
        push_f32(&mut out, editor.description_rect.y);
        push_f32(&mut out, editor.description_rect.width);
        push_f32(&mut out, editor.description_rect.height);
        push_str(&mut out, &editor.title);
        push_str(&mut out, &editor.description);
        push_u64(&mut out, editor.text_sync_revision);
        let flags = u8::from(editor.can_undo)
            | (u8::from(editor.can_redo) << 1)
            | (u8::from(editor.dirty) << 2)
            | (u8::from(editor.has_secondary) << 3)
            | (u8::from(editor.read_only_preview) << 4);
        push_u8(&mut out, flags);
    } else {
        push_u8(&mut out, 0);
    }

    if let Some(qr) = &frame.qr_overlay {
        push_u8(&mut out, 1);
        push_f32(&mut out, qr.preview_rect.x);
        push_f32(&mut out, qr.preview_rect.y);
        push_f32(&mut out, qr.preview_rect.width);
        push_f32(&mut out, qr.preview_rect.height);
        push_u8(&mut out, qr.phase as u8);
        push_u8(&mut out, u8::from(qr.blocked));
        push_str(&mut out, &qr.message);
    } else {
        push_u8(&mut out, 0);
    }

    push_u32(&mut out, frame.commands.len() as u32);
    for cmd in &frame.commands {
        match cmd {
            DrawCommand::FillRect {
                rect,
                color,
                radius,
            } => {
                push_u8(&mut out, 0);
                push_f32(&mut out, rect.x);
                push_f32(&mut out, rect.y);
                push_f32(&mut out, rect.width);
                push_f32(&mut out, rect.height);
                push_u32(&mut out, color.to_argb());
                push_f32(&mut out, *radius);
            }
            DrawCommand::StrokeRect {
                rect,
                color,
                width,
                radius,
            } => {
                push_u8(&mut out, 1);
                push_f32(&mut out, rect.x);
                push_f32(&mut out, rect.y);
                push_f32(&mut out, rect.width);
                push_f32(&mut out, rect.height);
                push_u32(&mut out, color.to_argb());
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
                push_f32(&mut out, rect.x);
                push_f32(&mut out, rect.y);
                push_f32(&mut out, rect.width);
                push_f32(&mut out, rect.height);
                push_u32(&mut out, color.to_argb());
                push_u8(&mut out, *role as u8);
                push_u16(&mut out, u16::from(*max_lines));
                push_str(&mut out, text);
            }
            DrawCommand::PushClip(rect) => {
                push_u8(&mut out, 3);
                push_f32(&mut out, rect.x);
                push_f32(&mut out, rect.y);
                push_f32(&mut out, rect.width);
                push_f32(&mut out, rect.height);
            }
            DrawCommand::PopClip => {
                push_u8(&mut out, 4);
            }
        }
    }

    push_u32(&mut out, frame.semantics.len() as u32);
    for node in &frame.semantics {
        push_u32(&mut out, node.id);
        push_u32(&mut out, node.parent_id);
        push_u8(&mut out, node.role as u8);
        let flags = u8::from(node.focusable)
            | (u8::from(node.focused) << 1)
            | (u8::from(!matches!(node.action, UiAction::None)) << 2);
        push_u8(&mut out, flags);
        push_f32(&mut out, node.rect.x);
        push_f32(&mut out, node.rect.y);
        push_f32(&mut out, node.rect.width);
        push_f32(&mut out, node.rect.height);
        push_str(&mut out, &node.label);
        push_str(&mut out, &node.value);
    }

    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        layout::{EditorState, UiEngine},
        qr_scanner::{QrPhase, QrScannerState},
        state::{CardItem, ColumnItem, SpaceSummary},
    };

    #[test]
    fn encodes_frame_with_editor_and_qr_overlay() {
        let mut engine = UiEngine::new("ZeDone");
        engine.set_viewport(411.0, 860.0);
        engine.set_spaces(
            vec![SpaceSummary::simple("s1", "Inbox")],
            Some("s1".to_owned()),
        );
        let card = CardItem::new(
            "c1".to_owned(),
            "col1".to_owned(),
            "Заголовок".to_owned(),
            "Текст 🚀".to_owned(),
            zedone_core::replay::StateVersion([0; 32]),
        );
        let mut cards = std::collections::HashMap::new();
        cards.insert("c1".to_owned(), card.clone());
        engine.set_board(
            "Inbox".to_owned(),
            vec![ColumnItem::simple(
                "col1",
                "Колонка 1",
                vec!["c1".to_owned()],
            )],
            cards,
        );
        engine.editor = Some(EditorState::open(&card, Some("ed1".to_owned())));
        engine.set_qr_scanner(Some(QrScannerState {
            phase: QrPhase::Scanning,
            blocked: false,
            message: "Наведите камеру на QR-код".to_owned(),
            last_scanned: None,
            permission_pending: false,
        }));
        let frame = engine.render_now();
        assert!(frame.editor.is_some());
        assert!(frame.qr_overlay.is_some());
        let bytes = encode_frame(&frame, &ActionTelemetry::default());
        assert!(bytes.len() > 200);
        assert_eq!(bytes[0], 0);
    }
}
