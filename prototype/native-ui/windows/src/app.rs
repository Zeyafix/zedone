#![forbid(unsafe_code)]

use std::{
    path::{Path, PathBuf},
    sync::{Arc, RwLock},
};

use serde::Serialize;
use zedone_native_ui::{Frame, PrototypeSession, Theme, UiAction, WorkloadKind};

#[derive(Debug, Clone)]
pub struct LaunchConfig {
    pub data_dir: PathBuf,
    pub workload: WorkloadKind,
    pub archive: Option<PathBuf>,
    pub initial_theme: Theme,
    pub bench_output: Option<PathBuf>,
}

#[derive(Debug, Clone, Serialize)]
pub struct BenchReport {
    pub workload: String,
    pub cards_total: usize,
    pub columns_total: usize,
    pub startup_ms: f64,
    pub board_open_ms: f64,
    pub board_command_ms: f64,
    pub visible_columns: usize,
    pub visible_cards: usize,
    pub draw_commands: usize,
    pub semantic_nodes: usize,
    pub layout_us: u64,
    pub paint_us: u64,
    pub scroll_frames_ms: Vec<f64>,
    pub scroll_paint_us: Vec<u64>,
    pub vertical_scroll_worked: bool,
    pub horizontal_scroll_worked: bool,
    pub move_and_back_ok: bool,
    pub move_command_ms: f64,
    pub theme_toggle_ok: bool,
    pub editor_open_ms: f64,
    pub editor_lines: usize,
    pub type_ms: f64,
    pub cyrillic_emoji_multiline_ok: bool,
    pub selection_paste_ok: bool,
    pub undo_redo_ok: bool,
    pub cancel_reopen_ok: bool,
    pub save_persisted_ok: bool,
    pub background_resume_draft_ok: bool,
    pub uia_nodes_count: usize,
    pub uia_root_name: String,
    pub idle_redraws_during_3s: u64,
    pub idle_skips_count: u64,
    pub idle_cpu_cores: f64,
    pub board_idle_ws_bytes: u64,
    pub editor_ws_bytes: u64,
    pub peak_ws_bytes: u64,
}

pub struct AppController {
    runtime: tokio::runtime::Runtime,
    pub session: PrototypeSession,
    pub shared_frame: Arc<RwLock<Option<Frame>>>,
}

impl AppController {
    pub fn open(config: &LaunchConfig) -> Result<Self, String> {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .map_err(|_| "runtime_unavailable".to_owned())?;
        let archive_bytes = match &config.archive {
            Some(path) => Some(std::fs::read(path).map_err(|_| "archive_read_failed".to_owned())?),
            None => None,
        };
        let mut session = runtime
            .block_on(PrototypeSession::open_or_seed(
                &config.data_dir,
                config.workload,
                archive_bytes.as_deref(),
            ))
            .map_err(|err| format!("{:?}", err.code))?;
        session.set_theme(config.initial_theme);
        Ok(Self {
            runtime,
            session,
            shared_frame: Arc::new(RwLock::new(None)),
        })
    }

    pub fn set_viewport(&mut self, width_dp: f32, height_dp: f32) -> Option<Frame> {
        self.session.engine.set_viewport(width_dp, height_dp);
        self.render_if_dirty()
    }

    pub fn render_if_dirty(&mut self) -> Option<Frame> {
        let frame = self.session.render_if_dirty()?;
        if let Ok(mut slot) = self.shared_frame.write() {
            *slot = Some(frame.clone());
        }
        Some(frame)
    }

    pub fn render_force(&mut self) -> Frame {
        self.session.engine.mark_dirty();
        let frame = self.session.engine.render_now();
        if let Ok(mut slot) = self.shared_frame.write() {
            *slot = Some(frame.clone());
        }
        frame
    }

    pub fn current_frame(&self) -> Option<Frame> {
        self.shared_frame.read().ok().and_then(|slot| slot.clone())
    }

    pub fn reload_board(&mut self) -> Result<u64, String> {
        self.runtime
            .block_on(self.session.reload_board())
            .map_err(|err| format!("{:?}", err.code))
    }

    pub fn apply_action(&mut self, action: UiAction) -> bool {
        if matches!(action, UiAction::None) {
            return false;
        }
        self.runtime
            .block_on(self.session.apply_action(action))
            .unwrap_or(false)
    }

    pub fn scroll(&mut self, dx: f32, dy: f32, x: f32, y: f32) -> bool {
        self.session.engine.scroll_by(dx, dy, x, y)
    }

    pub fn hit_test(&self, x: f32, y: f32) -> UiAction {
        self.session.engine.hit_test(x, y)
    }

    pub fn action_for_node(&self, node_id: u32) -> UiAction {
        self.session.engine.action_for_node(node_id)
    }

    pub fn editor_text_changed(&mut self, field: u8, text: String) -> bool {
        match field {
            0 => self.session.update_editor_title(text),
            1 => self.session.update_editor_description(text),
            _ => false,
        }
    }

    pub fn on_background(&mut self) {
        self.session.persist_on_background();
    }

    pub fn on_resume(&mut self) -> bool {
        self.runtime
            .block_on(self.session.resume_from_background())
            .unwrap_or(false)
    }

    pub fn shutdown(self) {
        let _ = self.runtime.block_on(self.session.shutdown());
    }

    pub fn write_report(path: &Path, report: &BenchReport) -> Result<(), String> {
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let json =
            serde_json::to_string_pretty(report).map_err(|_| "serialize_failed".to_owned())?;
        std::fs::write(path, json).map_err(|_| "write_failed".to_owned())
    }
}
