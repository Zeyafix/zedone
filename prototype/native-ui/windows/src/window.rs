#![allow(unsafe_code)]

use std::{
    ffi::c_void,
    time::{Duration, Instant},
};

use windows::{
    Win32::{
        Foundation::{FILETIME, HINSTANCE, HWND, LPARAM, LRESULT, RECT, WPARAM},
        Graphics::{
            Dwm::{DWMWA_USE_IMMERSIVE_DARK_MODE, DwmSetWindowAttribute},
            Gdi::{BeginPaint, EndPaint, InvalidateRect, PAINTSTRUCT, UpdateWindow},
        },
        System::{
            Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize},
            LibraryLoader::GetModuleHandleW,
            ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS},
            Threading::{GetCurrentProcess, GetProcessTimes},
        },
        UI::{
            Accessibility::{
                IRawElementProviderFragment, IRawElementProviderSimple,
                NavigateDirection_FirstChild, NavigateDirection_NextSibling, UIA_NamePropertyId,
                UiaReturnRawElementProvider, UiaRootObjectId,
            },
            HiDpi::{
                DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, GetDpiForWindow,
                SetProcessDpiAwarenessContext,
            },
            Input::KeyboardAndMouse::{
                GetKeyState, ReleaseCapture, SetCapture, VK_CONTROL, VK_ESCAPE, VK_RETURN,
                VK_SHIFT, VK_TAB, VK_Y, VK_Z,
            },
            WindowsAndMessaging::{
                CREATESTRUCTW, CS_HREDRAW, CS_VREDRAW, CW_USEDEFAULT, CreateWindowExW,
                DefWindowProcW, DispatchMessageW, EN_CHANGE, GWLP_USERDATA, GetClientRect,
                GetMessageW, GetWindowLongPtrW, IDC_ARROW, LoadCursorW, MSG, PM_REMOVE,
                PeekMessageW, PostQuitMessage, RegisterClassExW, SIZE_MINIMIZED, SW_SHOW,
                SetWindowLongPtrW, ShowWindow, TranslateMessage, WINDOW_EX_STYLE, WM_ACTIVATE,
                WM_CLOSE, WM_COMMAND, WM_DESTROY, WM_DPICHANGED, WM_ERASEBKGND, WM_GETOBJECT,
                WM_KEYDOWN, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEHWHEEL, WM_MOUSEMOVE,
                WM_MOUSEWHEEL, WM_NCCREATE, WM_PAINT, WM_SIZE, WNDCLASSEXW, WS_OVERLAPPEDWINDOW,
                WS_VISIBLE,
            },
        },
    },
    core::w,
};
use zedone_native_ui::{Theme, UiAction};

use crate::{
    accessibility::{WM_ZEDONE_UIA_INVOKE, WindowUiaProvider},
    app::{AppController, BenchReport, LaunchConfig},
    editor::{ID_DESC_EDIT, ID_TITLE_EDIT, NativeEditorControls},
    renderer::Direct2dRenderer,
};

struct WindowState {
    hwnd: HWND,
    app: AppController,
    renderer: Direct2dRenderer,
    editor: NativeEditorControls,
    dpi: f32,
    width_px: u32,
    height_px: u32,
    dragging: bool,
    drag_moved: bool,
    down_x: f32,
    down_y: f32,
    last_x: f32,
    last_y: f32,
    applied_dark_bar: Option<bool>,
}

impl WindowState {
    fn sync_ui(&mut self, force: bool) {
        let frame = if force {
            Some(self.app.render_force())
        } else {
            self.app.render_if_dirty()
        };
        let Some(frame) = frame else {
            return;
        };
        let is_dark = matches!(frame.theme, Theme::Dark);
        if self.applied_dark_bar != Some(is_dark) {
            apply_dark_titlebar(self.hwnd, is_dark);
            self.applied_dark_bar = Some(is_dark);
        }
        self.editor
            .sync(frame.editor.as_ref(), frame.palette, self.dpi);
        unsafe {
            let _ = InvalidateRect(Some(self.hwnd), None, false);
        }
    }

    fn paint_now(&mut self) -> u64 {
        let Some(frame) = self.app.current_frame() else {
            return 0;
        };
        self.renderer
            .paint(self.hwnd, self.width_px, self.height_px, self.dpi, &frame)
            .unwrap_or(0)
    }

    fn paint_immediate(&mut self, force: bool) -> u64 {
        self.sync_ui(force);
        unsafe {
            let _ = UpdateWindow(self.hwnd);
        }
        self.renderer.last_paint_us
    }
}

fn apply_dark_titlebar(hwnd: HWND, dark: bool) {
    let flag: i32 = i32::from(dark);
    unsafe {
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_USE_IMMERSIVE_DARK_MODE,
            &flag as *const i32 as *const c_void,
            std::mem::size_of::<i32>() as u32,
        );
    }
}

fn sample_memory() -> (u64, u64) {
    let mut counters = PROCESS_MEMORY_COUNTERS {
        cb: std::mem::size_of::<PROCESS_MEMORY_COUNTERS>() as u32,
        ..Default::default()
    };
    let ok = unsafe {
        GetProcessMemoryInfo(
            GetCurrentProcess(),
            &mut counters,
            std::mem::size_of::<PROCESS_MEMORY_COUNTERS>() as u32,
        )
    };
    if ok.is_ok() {
        (
            counters.WorkingSetSize as u64,
            counters.PeakWorkingSetSize as u64,
        )
    } else {
        (0, 0)
    }
}

fn sample_cpu_seconds() -> f64 {
    let mut created = FILETIME::default();
    let mut exited = FILETIME::default();
    let mut kernel = FILETIME::default();
    let mut user = FILETIME::default();
    let ok = unsafe {
        GetProcessTimes(
            GetCurrentProcess(),
            &mut created,
            &mut exited,
            &mut kernel,
            &mut user,
        )
    };
    if ok.is_err() {
        return 0.0;
    }
    let to_u64 = |ft: FILETIME| ((ft.dwHighDateTime as u64) << 32) | (ft.dwLowDateTime as u64);
    (to_u64(kernel) + to_u64(user)) as f64 / 10_000_000.0
}

fn drain_messages() {
    let mut msg = MSG::default();
    unsafe {
        while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}

fn loword_i16(value: isize) -> f32 {
    (value as i16) as f32
}

fn hiword_i16(value: isize) -> f32 {
    ((value >> 16) as i16) as f32
}

fn key_down(vk: u16) -> bool {
    unsafe { (GetKeyState(i32::from(vk)) as u16 & 0x8000) != 0 }
}

unsafe extern "system" fn wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if msg == WM_NCCREATE {
        let cs = unsafe { &*(lparam.0 as *const CREATESTRUCTW) };
        unsafe {
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, cs.lpCreateParams as isize);
        }
        return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
    }
    let ptr = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) } as *mut WindowState;
    if ptr.is_null() {
        return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
    }
    let state = unsafe { &mut *ptr };
    let scale = state.dpi / 96.0;

    match msg {
        WM_ERASEBKGND => LRESULT(1),
        WM_SIZE => {
            if wparam.0 as u32 == SIZE_MINIMIZED {
                state.app.on_background();
                return LRESULT(0);
            }
            let width_px = (lparam.0 & 0xffff) as u32;
            let height_px = ((lparam.0 >> 16) & 0xffff) as u32;
            state.width_px = width_px.max(1);
            state.height_px = height_px.max(1);
            state
                .renderer
                .resize(state.width_px, state.height_px, state.dpi);
            if state
                .app
                .set_viewport(
                    state.width_px as f32 / scale,
                    state.height_px as f32 / scale,
                )
                .is_some()
            {
                state.sync_ui(true);
            }
            LRESULT(0)
        }
        WM_DPICHANGED => {
            let new_dpi = (wparam.0 & 0xffff) as f32;
            if new_dpi > 0.0 {
                state.dpi = new_dpi;
                state
                    .renderer
                    .resize(state.width_px, state.height_px, state.dpi);
                let s = state.dpi / 96.0;
                let _ = state
                    .app
                    .set_viewport(state.width_px as f32 / s, state.height_px as f32 / s);
                state.sync_ui(true);
            }
            LRESULT(0)
        }
        WM_ACTIVATE => {
            let active = (wparam.0 & 0xffff) != 0;
            if !active {
                state.app.on_background();
            } else if state.app.on_resume() {
                state.sync_ui(false);
            }
            LRESULT(0)
        }
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            unsafe {
                let _ = BeginPaint(hwnd, &mut ps);
            }
            let _ = state.paint_now();
            unsafe {
                let _ = EndPaint(hwnd, &ps);
            }
            LRESULT(0)
        }
        WM_MOUSEWHEEL => {
            let delta = ((wparam.0 >> 16) as i16) as f32 / 120.0;
            let shift = key_down(VK_SHIFT.0);
            let step = -delta * 96.0;
            let mut pt = windows::Win32::Foundation::POINT {
                x: loword_i16(lparam.0) as i32,
                y: hiword_i16(lparam.0) as i32,
            };
            unsafe {
                let _ = windows::Win32::Graphics::Gdi::ScreenToClient(hwnd, &mut pt);
            }
            let x_dp = pt.x as f32 / scale;
            let y_dp = pt.y as f32 / scale;
            let changed = if shift {
                state.app.scroll(step, 0.0, x_dp, y_dp)
            } else {
                state.app.scroll(0.0, step, x_dp, y_dp)
            };
            if changed {
                state.sync_ui(false);
            }
            LRESULT(0)
        }
        WM_MOUSEHWHEEL => {
            let delta = ((wparam.0 >> 16) as i16) as f32 / 120.0;
            let step = delta * 96.0;
            if state.app.scroll(step, 0.0, 200.0, 200.0) {
                state.sync_ui(false);
            }
            LRESULT(0)
        }
        WM_LBUTTONDOWN => {
            let x_dp = loword_i16(lparam.0) / scale;
            let y_dp = hiword_i16(lparam.0) / scale;
            state.dragging = true;
            state.drag_moved = false;
            state.down_x = x_dp;
            state.down_y = y_dp;
            state.last_x = x_dp;
            state.last_y = y_dp;
            unsafe {
                let _ = SetCapture(hwnd);
            }
            LRESULT(0)
        }
        WM_MOUSEMOVE => {
            if state.dragging {
                let x_dp = loword_i16(lparam.0) / scale;
                let y_dp = hiword_i16(lparam.0) / scale;
                if !state.drag_moved
                    && ((x_dp - state.down_x).abs() > 6.0 || (y_dp - state.down_y).abs() > 6.0)
                {
                    state.drag_moved = true;
                }
                if state.drag_moved {
                    let dx = state.last_x - x_dp;
                    let dy = state.last_y - y_dp;
                    state.last_x = x_dp;
                    state.last_y = y_dp;
                    if state.app.scroll(dx, dy, x_dp, y_dp) {
                        state.sync_ui(false);
                    }
                }
            }
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            if state.dragging {
                unsafe {
                    let _ = ReleaseCapture();
                }
                let x_dp = loword_i16(lparam.0) / scale;
                let y_dp = hiword_i16(lparam.0) / scale;
                let was_click = !state.drag_moved;
                state.dragging = false;
                state.drag_moved = false;
                if was_click {
                    let action = state.app.hit_test(x_dp, y_dp);
                    if state.app.apply_action(action) {
                        state.sync_ui(false);
                    }
                }
            }
            LRESULT(0)
        }
        WM_KEYDOWN => {
            let vk = wparam.0 as u16;
            let ctrl = key_down(VK_CONTROL.0);
            let shift = key_down(VK_SHIFT.0);
            let action = if ctrl && vk == VK_Z.0 {
                if shift {
                    UiAction::EditorRedo
                } else {
                    UiAction::EditorUndo
                }
            } else if ctrl && vk == VK_Y.0 {
                UiAction::EditorRedo
            } else if vk == VK_TAB.0 {
                if shift {
                    UiAction::FocusPrev
                } else {
                    UiAction::FocusNext
                }
            } else if vk == VK_RETURN.0 {
                UiAction::ActivateFocused
            } else if vk == VK_ESCAPE.0 {
                UiAction::CancelEditor
            } else {
                UiAction::None
            };
            if state.app.apply_action(action) {
                state.sync_ui(false);
            }
            LRESULT(0)
        }
        WM_COMMAND => {
            let control_id = wparam.0 & 0xffff;
            let notif = ((wparam.0 >> 16) & 0xffff) as u32;
            if notif == EN_CHANGE && !state.editor.suppressing_changes {
                if control_id == ID_TITLE_EDIT {
                    let text = state.editor.read_title();
                    if state.app.editor_text_changed(0, text) {
                        state.sync_ui(false);
                    }
                } else if control_id == ID_DESC_EDIT {
                    let text = state.editor.read_description();
                    if state.app.editor_text_changed(1, text) {
                        state.sync_ui(false);
                    }
                }
            }
            LRESULT(0)
        }
        WM_GETOBJECT => {
            if lparam.0 as i32 == UiaRootObjectId {
                let provider: IRawElementProviderSimple =
                    WindowUiaProvider::new(hwnd, state.app.shared_frame.clone()).into();
                return unsafe { UiaReturnRawElementProvider(hwnd, wparam, lparam, &provider) };
            }
            unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
        }
        WM_ZEDONE_UIA_INVOKE => {
            let action = state.app.action_for_node(wparam.0 as u32);
            if state.app.apply_action(action) {
                state.sync_ui(false);
            }
            LRESULT(0)
        }
        WM_CLOSE => {
            state.app.on_background();
            unsafe {
                PostQuitMessage(0);
            }
            LRESULT(0)
        }
        WM_DESTROY => {
            unsafe {
                PostQuitMessage(0);
            }
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

pub fn run(config: LaunchConfig) -> Result<(), String> {
    let process_start = Instant::now();
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
    }

    let app = AppController::open(&config)?;
    let renderer = Direct2dRenderer::new().map_err(|e| format!("d2d_init: {e}"))?;
    let hinstance: HINSTANCE = unsafe {
        GetModuleHandleW(None)
            .map_err(|e| format!("module: {e}"))?
            .into()
    };

    let class_name = w!("ZeDoneNativePrototypeWindow");
    let wc = WNDCLASSEXW {
        cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
        style: CS_HREDRAW | CS_VREDRAW,
        lpfnWndProc: Some(wnd_proc),
        hInstance: hinstance,
        hCursor: unsafe { LoadCursorW(None, IDC_ARROW).unwrap_or_default() },
        lpszClassName: class_name,
        ..Default::default()
    };
    unsafe {
        RegisterClassExW(&wc);
    }

    let mut boxed_state = Box::new(WindowState {
        hwnd: HWND::default(),
        app,
        renderer,
        editor: NativeEditorControls::create(HWND::default(), hinstance, 96.0),
        dpi: 96.0,
        width_px: 1280,
        height_px: 800,
        dragging: false,
        drag_moved: false,
        down_x: 0.0,
        down_y: 0.0,
        last_x: 0.0,
        last_y: 0.0,
        applied_dark_bar: None,
    });

    let hwnd = unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE(0),
            class_name,
            w!("ZeDone Native Prototype"),
            WS_OVERLAPPEDWINDOW | WS_VISIBLE,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            1280,
            800,
            None,
            None,
            Some(hinstance),
            Some(boxed_state.as_mut() as *mut WindowState as *const c_void),
        )
        .map_err(|e| format!("create_window: {e}"))?
    };

    boxed_state.hwnd = hwnd;
    let dpi = unsafe { GetDpiForWindow(hwnd) };
    boxed_state.dpi = if dpi > 0 { dpi as f32 } else { 96.0 };
    let mut client = RECT::default();
    unsafe {
        let _ = GetClientRect(hwnd, &mut client);
    }
    boxed_state.width_px = (client.right - client.left).max(1) as u32;
    boxed_state.height_px = (client.bottom - client.top).max(1) as u32;
    boxed_state.editor = NativeEditorControls::create(hwnd, hinstance, boxed_state.dpi);
    let scale = boxed_state.dpi / 96.0;
    let _ = boxed_state.app.set_viewport(
        boxed_state.width_px as f32 / scale,
        boxed_state.height_px as f32 / scale,
    );

    unsafe {
        let _ = ShowWindow(hwnd, SW_SHOW);
    }
    let _ = boxed_state.paint_immediate(true);
    let startup_ms = process_start.elapsed().as_secs_f64() * 1000.0;

    let result = if let Some(output_path) = &config.bench_output {
        run_benchmark(&mut boxed_state, &config, startup_ms, output_path)
    } else {
        let mut msg = MSG::default();
        unsafe {
            while GetMessageW(&mut msg, None, 0, 0).as_bool() {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
        Ok(())
    };

    unsafe {
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
        let _ = windows::Win32::UI::WindowsAndMessaging::DestroyWindow(hwnd);
        CoUninitialize();
    }
    boxed_state.app.shutdown();
    result
}

fn run_benchmark(
    state: &mut WindowState,
    config: &LaunchConfig,
    startup_ms: f64,
    output_path: &std::path::Path,
) -> Result<(), String> {
    let board_start = Instant::now();
    let board_cmd_us = state.app.reload_board()?;
    let _ = state.paint_immediate(true);
    let board_open_ms = board_start.elapsed().as_secs_f64() * 1000.0;
    let initial_frame = state
        .app
        .current_frame()
        .ok_or_else(|| "missing_frame".to_owned())?;

    let paints_before_idle = state.renderer.paint_count;
    let cpu_before = sample_cpu_seconds();
    let idle_start = Instant::now();
    for _ in 0..30 {
        let _ = state.app.render_if_dirty();
        drain_messages();
        std::thread::sleep(Duration::from_millis(100));
    }
    let idle_elapsed_s = idle_start.elapsed().as_secs_f64().max(0.001);
    let idle_cpu_cores = (sample_cpu_seconds() - cpu_before) / idle_elapsed_s;
    let idle_redraws_during_3s = state
        .renderer
        .paint_count
        .saturating_sub(paints_before_idle);
    let (board_idle_ws_bytes, _) = sample_memory();

    let mut scroll_frames_ms = Vec::with_capacity(60);
    let mut scroll_paint_us = Vec::with_capacity(60);
    let max_x = state.app.session.engine.max_board_scroll_x().min(600.0);
    let mut horiz_ok = false;
    for step in 1..=60 {
        let target_x = max_x * (1.0 - ((step as f32 - 30.0).abs() / 30.0));
        let t0 = Instant::now();
        let _ = state
            .app
            .session
            .engine
            .set_scroll_positions(target_x, 0, 0.0);
        let paint_us = state.paint_immediate(false);
        drain_messages();
        scroll_frames_ms.push(t0.elapsed().as_secs_f64() * 1000.0);
        scroll_paint_us.push(paint_us);
        if step == 30 && state.app.session.engine.board_scroll_x > 1.0 {
            horiz_ok = true;
        }
    }
    let vertical_scroll_worked = if state.app.session.engine.max_column_scroll_y(0) > 1.0 {
        let moved = state.app.scroll(0.0, 600.0, 100.0, 200.0);
        let _ = state.paint_immediate(false);
        let pos = state.app.session.engine.column_scroll_y[0];
        let _ = state.app.session.engine.set_scroll_positions(0.0, 0, 0.0);
        let _ = state.paint_immediate(false);
        moved && pos > 1.0
    } else {
        true
    };

    let col0 = state.app.session.engine.columns[0].id.clone();
    let col1 = state.app.session.engine.columns[1].id.clone();
    let first_card_id = state.app.session.engine.columns[0].card_ids[0].clone();
    let move_t0 = Instant::now();
    let m1 = state.app.apply_action(UiAction::MoveCard {
        card_id: first_card_id.clone(),
        target_column: col1.clone(),
    });
    let _ = state.paint_immediate(false);
    let in_col1 = state.app.session.engine.cards[&first_card_id].column_id == col1;
    let m2 = state.app.apply_action(UiAction::MoveCard {
        card_id: first_card_id.clone(),
        target_column: col0.clone(),
    });
    let _ = state.paint_immediate(false);
    let back_in_col0 = state.app.session.engine.cards[&first_card_id].column_id == col0;
    let move_command_ms = move_t0.elapsed().as_secs_f64() * 1000.0;
    let move_and_back_ok = m1 && m2 && in_col1 && back_in_col0;

    let before_theme = state.app.session.engine.theme;
    state.app.apply_action(UiAction::ToggleTheme);
    let _ = state.paint_immediate(false);
    let toggled_theme = state.app.session.engine.theme;
    state.app.apply_action(UiAction::ToggleTheme);
    let _ = state.paint_immediate(false);
    let theme_toggle_ok =
        toggled_theme != before_theme && state.app.session.engine.theme == before_theme;

    let provider: IRawElementProviderSimple =
        WindowUiaProvider::new(state.hwnd, state.app.shared_frame.clone()).into();
    let root_name_var = unsafe { provider.GetPropertyValue(UIA_NamePropertyId) }
        .ok()
        .map(|v| unsafe { (*v.Anonymous.Anonymous).Anonymous.bstrVal.to_string() })
        .unwrap_or_default();
    let frag: IRawElementProviderFragment =
        WindowUiaProvider::new(state.hwnd, state.app.shared_frame.clone()).into();
    let mut uia_nodes_count = 0usize;
    if let Ok(mut cur) = unsafe { frag.Navigate(NavigateDirection_FirstChild) } {
        loop {
            uia_nodes_count += 1;
            match unsafe { cur.Navigate(NavigateDirection_NextSibling) } {
                Ok(next) => cur = next,
                Err(_) => break,
            }
        }
    }

    let ed_t0 = Instant::now();
    let original_title = state.app.session.engine.cards[&first_card_id].title.clone();
    let original_desc = state.app.session.engine.cards[&first_card_id]
        .description
        .clone();
    state.app.apply_action(UiAction::OpenCard {
        card_id: first_card_id.clone(),
    });
    let _ = state.paint_immediate(false);
    drain_messages();
    let editor_open_ms = ed_t0.elapsed().as_secs_f64() * 1000.0;
    let live_desc = state.editor.read_description();
    let editor_lines = live_desc.lines().count();

    state.editor.focus_description();
    let type_t0 = Instant::now();
    state.editor.select_range(state.editor.desc_hwnd, -1, -1);
    state
        .editor
        .replace_selection(state.editor.desc_hwnd, "\nКириллица 🚀 тест");
    drain_messages();
    let _ = state.paint_immediate(false);
    let type_ms = type_t0.elapsed().as_secs_f64() * 1000.0;
    let after_type = state.editor.read_description();
    let cyrillic_emoji_multiline_ok =
        after_type.contains("Кириллица 🚀 тест") && after_type.lines().count() > editor_lines;

    state.editor.select_range(state.editor.desc_hwnd, -1, -1);
    let pasted =
        state
            .editor
            .paste_unicode_text(state.hwnd, state.editor.desc_hwnd, " [Вставка 📋]");
    drain_messages();
    let after_paste = state.editor.read_description();
    let selection_paste_ok = pasted && after_paste.contains("[Вставка 📋]");

    let did_undo = state.editor.native_undo(state.editor.desc_hwnd);
    drain_messages();
    let after_undo = state.editor.read_description();
    let did_redo = state.editor.native_redo(state.editor.desc_hwnd);
    drain_messages();
    let after_redo = state.editor.read_description();
    let undo_redo_ok = did_undo
        && !after_undo.contains("[Вставка 📋]")
        && did_redo
        && after_redo.contains("[Вставка 📋]");

    state.app.on_background();
    state.app.session.engine.editor = None;
    let restored = state.app.on_resume();
    let _ = state.paint_immediate(false);
    let background_resume_draft_ok =
        restored && state.editor.read_description().contains("[Вставка 📋]");

    let (editor_ws_bytes, peak_ws_bytes) = sample_memory();

    state.app.apply_action(UiAction::CancelEditor);
    let _ = state.paint_immediate(false);
    state.app.apply_action(UiAction::OpenCard {
        card_id: first_card_id.clone(),
    });
    let _ = state.paint_immediate(false);
    let reopened_desc = state.editor.read_description();
    let cancel_reopen_ok = reopened_desc == original_desc;

    state.editor.select_range(state.editor.title_hwnd, 0, -1);
    state
        .editor
        .replace_selection(state.editor.title_hwnd, &format!("{original_title} ✓"));
    drain_messages();
    state.app.apply_action(UiAction::SaveEditor);
    let _ = state.paint_immediate(false);
    let saved_ok =
        state.app.session.engine.cards[&first_card_id].title == format!("{original_title} ✓");

    state.app.apply_action(UiAction::OpenCard {
        card_id: first_card_id.clone(),
    });
    let _ = state.paint_immediate(false);
    state.editor.select_range(state.editor.title_hwnd, 0, -1);
    state
        .editor
        .replace_selection(state.editor.title_hwnd, &original_title);
    drain_messages();
    state.app.apply_action(UiAction::SaveEditor);
    let _ = state.paint_immediate(false);

    let report = BenchReport {
        workload: config.workload.name().to_owned(),
        cards_total: initial_frame.telemetry.total_cards,
        columns_total: initial_frame.telemetry.total_columns,
        startup_ms,
        board_open_ms,
        board_command_ms: board_cmd_us as f64 / 1000.0,
        visible_columns: initial_frame.telemetry.visible_columns,
        visible_cards: initial_frame.telemetry.visible_cards,
        draw_commands: initial_frame.telemetry.draw_commands,
        semantic_nodes: initial_frame.telemetry.semantic_nodes,
        layout_us: initial_frame.telemetry.layout_us,
        paint_us: state.renderer.last_paint_us,
        scroll_frames_ms,
        scroll_paint_us,
        vertical_scroll_worked,
        horizontal_scroll_worked: horiz_ok,
        move_and_back_ok,
        move_command_ms,
        theme_toggle_ok,
        editor_open_ms,
        editor_lines,
        type_ms,
        cyrillic_emoji_multiline_ok,
        selection_paste_ok,
        undo_redo_ok,
        cancel_reopen_ok,
        save_persisted_ok: saved_ok,
        background_resume_draft_ok,
        uia_nodes_count,
        uia_root_name: root_name_var,
        idle_redraws_during_3s,
        idle_skips_count: state.app.session.engine.idle_skips(),
        idle_cpu_cores,
        board_idle_ws_bytes,
        editor_ws_bytes,
        peak_ws_bytes,
    };
    AppController::write_report(output_path, &report)
}
