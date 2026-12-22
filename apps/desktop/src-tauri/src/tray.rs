use kitbar_protocol::ipc::{DaemonSnapshot, OverallHealth};
use serde_json::Value;
use tauri::image::Image;
use tauri::menu::{Menu, MenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Emitter, Manager, PhysicalPosition, Rect};
use tauri_plugin_opener::OpenerExt;

#[cfg(not(target_os = "macos"))]
use tauri::{LogicalSize, Monitor};

use crate::daemon_bridge::AppBridgeState;
use crate::updater::{self, AppUpdaterState};

pub const TRAY_ID: &str = "kitbar-tray";

const POPOVER_LOGICAL_WIDTH: f64 = 360.0;
const POPOVER_LOGICAL_HEIGHT: f64 = 480.0;
const MACOS_BAR_GAP_PT: f64 = 6.0;
const MACOS_MIN_MENU_BAR_PT: f64 = 24.0;
const EDGE_MARGIN_PT: f64 = 10.0;
#[cfg(not(target_os = "macos"))]
const OTHER_BAR_GAP_PT: f64 = 8.0;

#[derive(Debug, Clone, Copy, PartialEq)]
struct MacScreenRect {
    x: f64,
    y: f64,
    width: f64,
    height: f64,
}

impl MacScreenRect {
    fn contains_point(&self, px: f64, py: f64) -> bool {
        px >= self.x
            && px <= self.x + self.width
            && py >= self.y
            && py <= self.y + self.height
    }

    fn distance_sq_to_point(&self, px: f64, py: f64) -> f64 {
        let x0 = self.x;
        let x1 = self.x + self.width;
        let y0 = self.y;
        let y1 = self.y + self.height;
        let dx = if px < x0 {
            x0 - px
        } else if px > x1 {
            px - x1
        } else {
            0.0
        };
        let dy = if py < y0 {
            y0 - py
        } else if py > y1 {
            py - y1
        } else {
            0.0
        };
        dx * dx + dy * dy
    }
}

#[allow(dead_code)]
fn find_macos_screen_for_point(screens: &[MacScreenRect], px: f64, py: f64) -> Option<usize> {
    if screens.is_empty() {
        return None;
    }
    if let Some(exact) = screens.iter().position(|s| s.contains_point(px, py)) {
        return Some(exact);
    }
    screens
        .iter()
        .enumerate()
        .min_by(|(_, a), (_, b)| {
            a.distance_sq_to_point(px, py)
                .total_cmp(&b.distance_sq_to_point(px, py))
        })
        .map(|(idx, _)| idx)
}

#[allow(dead_code)]
fn compute_macos_popover_rect(
    frame: MacScreenRect,
    visible: MacScreenRect,
    anchor_x: f64,
) -> MacScreenRect {
    let visible_top = visible.y + visible.height;
    let frame_top = frame.y + frame.height;
    let bar_bottom = visible_top.min(frame_top - MACOS_MIN_MENU_BAR_PT);
    let top_y = bar_bottom - MACOS_BAR_GAP_PT;

    let min_origin_y = visible.y + EDGE_MARGIN_PT;
    let max_origin_y = (visible_top - POPOVER_LOGICAL_HEIGHT - MACOS_BAR_GAP_PT).max(min_origin_y);
    let origin_y = (top_y - POPOVER_LOGICAL_HEIGHT).clamp(min_origin_y, max_origin_y);

    let min_origin_x = visible.x + EDGE_MARGIN_PT;
    let max_origin_x = (visible.x + visible.width - POPOVER_LOGICAL_WIDTH - EDGE_MARGIN_PT)
        .max(min_origin_x);
    let origin_x = (anchor_x - POPOVER_LOGICAL_WIDTH / 2.0).clamp(min_origin_x, max_origin_x);

    MacScreenRect {
        x: origin_x,
        y: origin_y,
        width: POPOVER_LOGICAL_WIDTH,
        height: POPOVER_LOGICAL_HEIGHT,
    }
}

#[cfg(not(target_os = "macos"))]
#[derive(Debug, Clone, Copy, PartialEq)]
struct MonitorMetrics {
    origin_x: i32,
    origin_y: i32,
    width: i32,
    height: i32,
    area_x: i32,
    area_y: i32,
    area_w: i32,
    area_h: i32,
    scale: f64,
}

#[cfg(not(target_os = "macos"))]
impl MonitorMetrics {
    fn from_monitor(monitor: &Monitor) -> Self {
        let pos = monitor.position();
        let size = monitor.size();
        let work = monitor.work_area();
        Self {
            origin_x: pos.x,
            origin_y: pos.y,
            width: size.width as i32,
            height: size.height as i32,
            area_x: work.position.x,
            area_y: work.position.y,
            area_w: work.size.width as i32,
            area_h: work.size.height as i32,
            scale: monitor.scale_factor(),
        }
    }

    fn contains_point(&self, px: f64, py: f64) -> bool {
        let x0 = self.origin_x as f64;
        let y0 = self.origin_y as f64;
        let x1 = x0 + self.width as f64;
        let y1 = y0 + self.height as f64;
        px >= x0 && px < x1 && py >= y0 && py < y1
    }

    fn distance_sq_to_point(&self, px: f64, py: f64) -> f64 {
        let x0 = self.origin_x as f64;
        let y0 = self.origin_y as f64;
        let x1 = x0 + self.width as f64;
        let y1 = y0 + self.height as f64;
        let dx = if px < x0 {
            x0 - px
        } else if px > x1 {
            px - x1
        } else {
            0.0
        };
        let dy = if py < y0 {
            y0 - py
        } else if py > y1 {
            py - y1
        } else {
            0.0
        };
        dx * dx + dy * dy
    }

    fn same_bounds(&self, other: &Self) -> bool {
        self.origin_x == other.origin_x
            && self.origin_y == other.origin_y
            && self.width == other.width
            && self.height == other.height
    }
}

pub fn setup_tray(
    app: &AppHandle,
    state: AppBridgeState,
    updater_state: AppUpdaterState,
) -> tauri::Result<()> {
    let toggle_item = MenuItem::with_id(app, "toggle", "显示 / 隐藏 Kitbar", true, None::<&str>)?;
    let sync_item = MenuItem::with_id(app, "sync", "立即同步团队清单", true, None::<&str>)?;
    let update_item = MenuItem::with_id(app, "check_update", "检查 Kitbar 更新", true, None::<&str>)?;
    let logs_item = MenuItem::with_id(app, "logs", "打开日志目录", true, None::<&str>)?;
    let bug_item = MenuItem::with_id(app, "bug_report", "反馈 Bug（GitHub）", true, None::<&str>)?;
    let quit_item = MenuItem::with_id(app, "quit", "退出并停止全部服务", true, None::<&str>)?;

    let menu = Menu::with_items(
        app,
        &[&toggle_item, &sync_item, &update_item, &logs_item, &bug_item, &quit_item],
    )?;

    let app_for_menu = app.clone();
    let state_for_menu = state.clone();
    let updater_for_menu = updater_state.clone();
    let app_for_tray = app.clone();
    let state_for_tray = state.clone();

    TrayIconBuilder::with_id(TRAY_ID)
        .icon(build_tray_icon(OverallHealth::Busy))
        .tooltip("Kitbar · 正在连接守护进程...")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(move |_tray, event| match event.id.as_ref() {
            "toggle" => toggle_popover(&app_for_menu, &state_for_menu, None, None),
            "sync" => {
                let st = state_for_menu.clone();
                tauri::async_runtime::spawn(async move {
                    let _ = st.client.call_raw("sync_catalog", Value::Null).await;
                });
            }
            "check_update" => {
                if let Some(window) = app_for_menu.get_webview_window("main") {
                    if !window.is_visible().unwrap_or(false) {
                        toggle_popover(&app_for_menu, &state_for_menu, None, None);
                    } else {
                        let _ = window.set_focus();
                    }
                }
                let _ = app_for_menu.emit("kitbar://open-settings", ());
                let app_h = app_for_menu.clone();
                let updater_st = updater_for_menu.clone();
                tauri::async_runtime::spawn(async move {
                    let _ = updater::check_for_update(&app_h, &updater_st, false).await;
                });
            }
            "logs" => {
                let log_dir = state_for_menu.paths.daemon_logs_dir();
                let _ = std::fs::create_dir_all(&log_dir);
                let _ = app_for_menu
                    .opener()
                    .open_path(log_dir.to_string_lossy().to_string(), None::<&str>);
            }
            "bug_report" => {
                if let Some(window) = app_for_menu.get_webview_window("main") {
                    if !window.is_visible().unwrap_or(false) {
                        toggle_popover(&app_for_menu, &state_for_menu, None, None);
                    } else {
                        let _ = window.set_focus();
                    }
                }
                let _ = app_for_menu.emit_to("main", "kitbar://open-bug-report", ());
            }
            "quit" => {
                let app_h = app_for_menu.clone();
                let st = state_for_menu.clone();
                tauri::async_runtime::spawn(async move {
                    crate::graceful_quit(&app_h, &st, true).await;
                });
            }
            _ => {}
        })
        .on_tray_icon_event(move |_tray, event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                position,
                rect,
                ..
            } = event
            {
                toggle_popover(&app_for_tray, &state_for_tray, Some(position), Some(rect));
            }
        })
        .build(app)?;

    Ok(())
}

pub fn update_tray_status(app: &AppHandle, snap: &DaemonSnapshot) {
    if let Some(tray) = app.tray_by_id(TRAY_ID) {
        let _ = tray.set_icon(Some(build_tray_icon(snap.overall)));
        let label = match snap.overall {
            OverallHealth::Healthy => "全部就绪",
            OverallHealth::Busy => "初始化或升级中",
            OverallHealth::Warning => {
                if snap.offline_mode {
                    "离线缓存运行中"
                } else {
                    "有可用更新"
                }
            }
            OverallHealth::Error => "存在服务异常",
        };
        let _ = tray.set_tooltip(Some(format!("Kitbar · {} ({label})", snap.team)));
    }
}

pub fn toggle_popover(
    app: &AppHandle,
    state: &AppBridgeState,
    click_pos: Option<PhysicalPosition<f64>>,
    tray_rect: Option<Rect>,
) {
    #[cfg(target_os = "macos")]
    {
        let _ = (click_pos, tray_rect);
        let app_h = app.clone();
        let st = state.clone();
        let _ = app.run_on_main_thread(move || {
            toggle_popover_macos(&app_h, &st);
        });
    }

    #[cfg(not(target_os = "macos"))]
    {
        let _ = state;
        toggle_popover_non_macos(app, click_pos, tray_rect);
    }
}

#[cfg(target_os = "macos")]
fn nsrect_to_mac(r: objc2_foundation::NSRect) -> MacScreenRect {
    MacScreenRect {
        x: r.origin.x,
        y: r.origin.y,
        width: r.size.width,
        height: r.size.height,
    }
}

#[cfg(target_os = "macos")]
fn toggle_popover_macos(app: &AppHandle, state: &AppBridgeState) {
    use std::time::Duration;

    use objc2::MainThreadMarker;
    use objc2_app_kit::{NSEvent, NSScreen, NSWindow, NSWindowCollectionBehavior};
    use objc2_foundation::{NSPoint, NSRect, NSSize};
    use tracing::info;

    let Some(window) = app.get_webview_window("main") else {
        return;
    };
    // SAFETY: `run_on_main_thread` executes on the macOS AppKit main thread.
    let Some(mtm) = MainThreadMarker::new() else {
        return;
    };

    let mouse = NSEvent::mouseLocation();
    let screens = NSScreen::screens(mtm);
    let mut screen_objs = Vec::with_capacity(screens.count());
    let mut screen_frames = Vec::with_capacity(screens.count());

    for idx in 0..screens.count() {
        let scr = screens.objectAtIndex(idx);
        screen_frames.push(nsrect_to_mac(scr.frame()));
        screen_objs.push(scr);
    }

    let target_idx = find_macos_screen_for_point(&screen_frames, mouse.x, mouse.y);
    let target_screen = target_idx.and_then(|idx| screen_objs.get(idx));

    let Ok(ns_win_ptr) = window.ns_window() else {
        return;
    };
    if ns_win_ptr.is_null() {
        return;
    }
    // SAFETY: `window.ns_window()` is non-null and owned by Tauri on the main thread.
    let ns_win = unsafe { &*(ns_win_ptr as *const NSWindow) };

    let current_screen = ns_win.screen();
    let same_screen = match (current_screen.as_deref(), target_screen.map(|s| &**s)) {
        (Some(cur), Some(tgt)) => {
            let cf = nsrect_to_mac(cur.frame());
            let tf = nsrect_to_mac(tgt.frame());
            (cf.x - tf.x).abs() < 1.0
                && (cf.y - tf.y).abs() < 1.0
                && (cf.width - tf.width).abs() < 1.0
                && (cf.height - tf.height).abs() < 1.0
        }
        _ => true,
    };

    if window.is_visible().unwrap_or(false) && same_screen {
        let _ = window.hide();
        return;
    }

    // If clicking the same screen's tray icon just caused Focused(false) to hide the popover
    // milliseconds earlier, treat the click as "dismiss" instead of immediately reopening.
    if state.was_recently_blurred(Duration::from_millis(180)) && same_screen {
        return;
    }

    let fallback_screen = target_screen
        .map(|s| &**s)
        .or(current_screen.as_deref());

    if let Some(scr) = fallback_screen {
        let frame = nsrect_to_mac(scr.frame());
        let visible = nsrect_to_mac(scr.visibleFrame());
        let target = compute_macos_popover_rect(frame, visible, mouse.x);
        let ns_rect = NSRect::new(
            NSPoint::new(target.x, target.y),
            NSSize::new(target.width, target.height),
        );

        info!(
            mouse_x = mouse.x,
            mouse_y = mouse.y,
            screen_frame = ?frame,
            visible_frame = ?visible,
            target_rect = ?target,
            "macOS 托盘弹窗定位到当前鼠标所在屏幕"
        );

        ns_win.setCollectionBehavior(
            NSWindowCollectionBehavior::CanJoinAllSpaces
                | NSWindowCollectionBehavior::FullScreenAuxiliary,
        );
        ns_win.setFrame_display(ns_rect, true);
        let _ = window.show();
        ns_win.setFrame_display(ns_rect, true);
        ns_win.orderFrontRegardless();
        let _ = window.set_focus();
    } else {
        let _ = window.show();
        let _ = window.set_focus();
    }
}

#[cfg(not(target_os = "macos"))]
fn toggle_popover_non_macos(
    app: &AppHandle,
    click_pos: Option<PhysicalPosition<f64>>,
    tray_rect: Option<Rect>,
) {
    let Some(window) = app.get_webview_window("main") else {
        return;
    };

    let target_monitor = resolve_target_monitor(&window, click_pos, tray_rect);

    if window.is_visible().unwrap_or(false) {
        let is_same_monitor =
            match (window.current_monitor().ok().flatten(), target_monitor.as_ref()) {
                (Some(cur), Some(target)) => {
                    MonitorMetrics::from_monitor(&cur).same_bounds(&MonitorMetrics::from_monitor(target))
                }
                _ => true,
            };
        if is_same_monitor {
            let _ = window.hide();
            return;
        }
    }

    if let Some(ref monitor) = target_monitor {
        position_popover_on_monitor(&window, monitor, click_pos, tray_rect);
    }

    let _ = window.show();

    if let Some(ref target) = target_monitor {
        let target_metrics = MonitorMetrics::from_monitor(target);
        if let Ok(Some(actual_cur)) = window.current_monitor() {
            if (actual_cur.scale_factor() - target_metrics.scale).abs() > f64::EPSILON {
                let _ = window.set_size(LogicalSize::new(
                    POPOVER_LOGICAL_WIDTH,
                    POPOVER_LOGICAL_HEIGHT,
                ));
                position_popover_on_monitor(&window, &actual_cur, click_pos, tray_rect);
            }
        } else {
            let _ = window.set_size(LogicalSize::new(
                POPOVER_LOGICAL_WIDTH,
                POPOVER_LOGICAL_HEIGHT,
            ));
            position_popover_on_monitor(&window, target, click_pos, tray_rect);
        }
    }

    let _ = window.set_focus();
}

#[cfg(not(target_os = "macos"))]
fn resolve_target_monitor(
    window: &tauri::WebviewWindow,
    click_pos: Option<PhysicalPosition<f64>>,
    tray_rect: Option<Rect>,
) -> Option<Monitor> {
    let monitors = window.available_monitors().unwrap_or_default();
    if monitors.is_empty() {
        return window
            .current_monitor()
            .ok()
            .flatten()
            .or_else(|| window.primary_monitor().ok().flatten());
    }

    let metrics: Vec<MonitorMetrics> = monitors.iter().map(MonitorMetrics::from_monitor).collect();

    if let Some(pos) = click_pos {
        if let Some(idx) = find_monitor_for_point(&metrics, pos.x, pos.y) {
            return monitors.into_iter().nth(idx);
        }
    }

    if let Some(rect) = tray_rect {
        for (idx, m) in metrics.iter().enumerate() {
            let rp = rect.position.to_physical::<f64>(m.scale);
            let rs = rect.size.to_physical::<f64>(m.scale);
            if rs.width > 0.0 && rs.height > 0.0 {
                let cx = rp.x + rs.width / 2.0;
                let cy = rp.y + rs.height / 2.0;
                if m.contains_point(cx, cy) {
                    return monitors.into_iter().nth(idx);
                }
            }
        }
    }

    if let Ok(cursor) = window.cursor_position() {
        if let Some(idx) = find_monitor_for_point(&metrics, cursor.x, cursor.y) {
            return monitors.into_iter().nth(idx);
        }
    }

    window
        .current_monitor()
        .ok()
        .flatten()
        .or_else(|| window.primary_monitor().ok().flatten())
        .or_else(|| monitors.into_iter().next())
}

#[cfg(not(target_os = "macos"))]
fn find_monitor_for_point(monitors: &[MonitorMetrics], px: f64, py: f64) -> Option<usize> {
    if let Some(exact) = monitors.iter().position(|m| m.contains_point(px, py)) {
        return Some(exact);
    }
    monitors
        .iter()
        .enumerate()
        .min_by(|(_, a), (_, b)| {
            a.distance_sq_to_point(px, py)
                .total_cmp(&b.distance_sq_to_point(px, py))
        })
        .map(|(idx, _)| idx)
}

#[cfg(not(target_os = "macos"))]
fn position_popover_on_monitor(
    window: &tauri::WebviewWindow,
    monitor: &Monitor,
    click_pos: Option<PhysicalPosition<f64>>,
    tray_rect: Option<Rect>,
) {
    let m = MonitorMetrics::from_monitor(monitor);
    let tray_bounds = tray_rect.and_then(|rect| {
        let pos = rect.position.to_physical::<i32>(m.scale);
        let size = rect.size.to_physical::<i32>(m.scale);
        if size.width > 0 && size.height > 0 {
            Some((pos.x, pos.y, size.width, size.height))
        } else {
            None
        }
    });

    let _ = window.set_size(LogicalSize::new(
        POPOVER_LOGICAL_WIDTH,
        POPOVER_LOGICAL_HEIGHT,
    ));
    let fallback_click = click_pos.map(|p| (p.x.round() as i32, p.y.round() as i32));
    let (x, y) = compute_popover_position(
        &m,
        tray_bounds,
        fallback_click,
        false,
        cfg!(target_os = "windows"),
    );
    let _ = window.set_position(PhysicalPosition::new(x, y));
}

#[cfg(not(target_os = "macos"))]
fn compute_popover_position(
    m: &MonitorMetrics,
    tray_bounds: Option<(i32, i32, i32, i32)>,
    click_pos: Option<(i32, i32)>,
    is_macos: bool,
    is_windows: bool,
) -> (i32, i32) {
    let win_w = (POPOVER_LOGICAL_WIDTH * m.scale).round() as i32;
    let win_h = (POPOVER_LOGICAL_HEIGHT * m.scale).round() as i32;
    let margin_x = (EDGE_MARGIN_PT * m.scale).round() as i32;
    let margin_y = (EDGE_MARGIN_PT * m.scale).round() as i32;
    let min_x = m.area_x + margin_x;
    let max_x = (m.area_x + m.area_w - win_w - margin_x).max(m.area_x);
    let max_y = (m.area_y + m.area_h - win_h - margin_y).max(m.area_y);

    if let Some((rx, ry, rw, rh)) = tray_bounds {
        let center_x = rx + rw / 2 - win_w / 2;
        let clamped_x = center_x.clamp(min_x, max_x.max(min_x));

        let target_y = if is_macos {
            let gap = (MACOS_BAR_GAP_PT * m.scale).round() as i32;
            let bar_bottom = (ry + rh).max(m.area_y);
            (bar_bottom + gap).min(max_y.max(m.area_y))
        } else {
            let gap = (OTHER_BAR_GAP_PT * m.scale).round() as i32;
            if ry > m.area_y + m.area_h / 2 {
                (ry - win_h - gap).max(m.area_y + margin_y)
            } else {
                (ry + rh + gap).min(max_y.max(m.area_y))
            }
        };

        return (clamped_x, target_y);
    }

    if let Some((cx, cy)) = click_pos {
        let clamped_x = (cx - win_w / 2).clamp(min_x, max_x.max(min_x));
        let gap = ((if is_macos {
            MACOS_BAR_GAP_PT
        } else {
            OTHER_BAR_GAP_PT
        }) * m.scale)
            .round() as i32;
        let target_y = if is_macos {
            (m.area_y + gap).min(max_y.max(m.area_y))
        } else if cy > m.area_y + m.area_h / 2 {
            (cy - win_h - gap).max(m.area_y + margin_y)
        } else {
            (cy + gap).min(max_y.max(m.area_y))
        };
        return (clamped_x, target_y);
    }

    let x = max_x.max(m.area_x);
    let y = if is_windows {
        max_y.max(m.area_y)
    } else {
        let gap = (MACOS_BAR_GAP_PT * m.scale).round() as i32;
        (m.area_y + gap).min(max_y.max(m.area_y))
    };
    (x, y)
}

/// Synthesize an anti-aliased 36x36 tray glyph with crisp outline & high-contrast status dot.
fn build_tray_icon(health: OverallHealth) -> Image<'static> {
    const SIZE: usize = 36;
    let mut rgba = vec![0u8; SIZE * SIZE * 4];

    let dot_rgb: [u8; 3] = match health {
        OverallHealth::Healthy => [40, 205, 65],   // Apple systemGreen vibrant
        OverallHealth::Busy => [10, 132, 255],     // Apple systemBlue
        OverallHealth::Warning => [255, 159, 10],  // Apple systemOrange
        OverallHealth::Error => [255, 69, 58],     // Apple systemRed
    };

    for y in 0..SIZE {
        for x in 0..SIZE {
            let idx = (y * SIZE + x) * 4;
            let fx = x as f32 + 0.5;
            let fy = y as f32 + 0.5;

            let sdf_box = rounded_box_sdf(fx - 16.0, fy - 16.5, 11.2, 11.2, 3.6);
            let outer_alpha = smooth_coverage(sdf_box, 0.9);
            let inner_alpha = smooth_coverage(sdf_box + 1.3, 0.9);

            let mut r = 0.0f32;
            let mut g = 0.0f32;
            let mut b = 0.0f32;
            let mut a = 0.0f32;

            if outer_alpha > 0.0 {
                r = 255.0;
                g = 255.0;
                b = 255.0;
                a = outer_alpha * 0.92;
            }

            if inner_alpha > 0.0 {
                let fill_r = 28.0f32;
                let fill_g = 28.0f32;
                let fill_b = 30.0f32;
                r = r * (1.0 - inner_alpha) + fill_r * inner_alpha;
                g = g * (1.0 - inner_alpha) + fill_g * inner_alpha;
                b = b * (1.0 - inner_alpha) + fill_b * inner_alpha;
                a = a.max(inner_alpha);

                let nx = fx - 16.0;
                let ny = fy - 16.5;
                let stem = (-5.6..=-2.8).contains(&nx) && (-6.0..=6.0).contains(&ny);
                let upper_arm = (-2.8..=5.4).contains(&nx)
                    && ((ny + 0.5) + (nx + 2.8) * 0.72).abs() <= 1.55
                    && ny <= 0.5;
                let lower_arm = (-2.8..=5.6).contains(&nx)
                    && ((ny - 0.2) - (nx + 2.8) * 0.78).abs() <= 1.55
                    && ny >= -0.5;
                if stem || upper_arm || lower_arm {
                    r = r * (1.0 - inner_alpha) + 255.0 * inner_alpha;
                    g = g * (1.0 - inner_alpha) + 255.0 * inner_alpha;
                    b = b * (1.0 - inner_alpha) + 255.0 * inner_alpha;
                }
            }

            let dx = fx - 27.5;
            let dy = fy - 27.5;
            let dist = (dx * dx + dy * dy).sqrt();
            let halo_alpha = smooth_coverage(dist - 6.4, 0.9);
            let dot_alpha = smooth_coverage(dist - 4.7, 0.9);

            if halo_alpha > 0.0 {
                r = r * (1.0 - halo_alpha) + 255.0 * halo_alpha;
                g = g * (1.0 - halo_alpha) + 255.0 * halo_alpha;
                b = b * (1.0 - halo_alpha) + 255.0 * halo_alpha;
                a = a.max(halo_alpha);
            }
            if dot_alpha > 0.0 {
                r = r * (1.0 - dot_alpha) + dot_rgb[0] as f32 * dot_alpha;
                g = g * (1.0 - dot_alpha) + dot_rgb[1] as f32 * dot_alpha;
                b = b * (1.0 - dot_alpha) + dot_rgb[2] as f32 * dot_alpha;
                a = a.max(dot_alpha);
            }

            rgba[idx] = r.round().clamp(0.0, 255.0) as u8;
            rgba[idx + 1] = g.round().clamp(0.0, 255.0) as u8;
            rgba[idx + 2] = b.round().clamp(0.0, 255.0) as u8;
            rgba[idx + 3] = (a * 255.0).round().clamp(0.0, 255.0) as u8;
        }
    }

    Image::new_owned(rgba, SIZE as u32, SIZE as u32)
}

fn rounded_box_sdf(px: f32, py: f32, half_w: f32, half_h: f32, radius: f32) -> f32 {
    let qx = px.abs() - (half_w - radius);
    let qy = py.abs() - (half_h - radius);
    let out_dist = (qx.max(0.0).powi(2) + qy.max(0.0).powi(2)).sqrt();
    let in_dist = qx.max(qy).min(0.0);
    out_dist + in_dist - radius
}

fn smooth_coverage(signed_dist: f32, feather: f32) -> f32 {
    ((feather - signed_dist) / (2.0 * feather)).clamp(0.0, 1.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mac_primary_notched() -> (MacScreenRect, MacScreenRect) {
        let frame = MacScreenRect {
            x: 0.0,
            y: 0.0,
            width: 1512.0,
            height: 982.0,
        };
        let visible = MacScreenRect {
            x: 0.0,
            y: 65.0,
            width: 1512.0,
            height: 880.0, // visible_top = 945 (37pt notch menu bar)
        };
        (frame, visible)
    }

    fn mac_right_external() -> (MacScreenRect, MacScreenRect) {
        let frame = MacScreenRect {
            x: 1512.0,
            y: 0.0,
            width: 2560.0,
            height: 1440.0,
        };
        let visible = MacScreenRect {
            x: 1512.0,
            y: 0.0,
            width: 2560.0,
            height: 1415.0, // visible_top = 1415 (25pt menu bar)
        };
        (frame, visible)
    }

    #[test]
    fn macos_matches_external_screen_in_appkit_point_space() {
        let (p_frame, _) = mac_primary_notched();
        let (r_frame, _) = mac_right_external();
        let left_frame = MacScreenRect {
            x: -2560.0,
            y: 0.0,
            width: 2560.0,
            height: 1440.0,
        };
        let top_frame = MacScreenRect {
            x: 0.0,
            y: 982.0,
            width: 1920.0,
            height: 1080.0,
        };

        let screens = [p_frame, r_frame, left_frame, top_frame];
        assert_eq!(find_macos_screen_for_point(&screens, 3500.0, 1428.0), Some(1));
        assert_eq!(find_macos_screen_for_point(&screens, -200.0, 1428.0), Some(2));
        assert_eq!(find_macos_screen_for_point(&screens, 1700.0, 2050.0), Some(3));
        assert_eq!(find_macos_screen_for_point(&screens, 1200.0, 960.0), Some(0));
    }

    #[test]
    fn macos_positions_popover_6pt_below_target_screen_bar_and_clamps_edges() {
        let (r_frame, r_visible) = mac_right_external();
        // Click near right edge of right external screen (anchor_x = 4060)
        let rect = compute_macos_popover_rect(r_frame, r_visible, 4060.0);
        // top edge of popover = visible_top (1415) - 6 = 1409; origin_y = 1409 - 480 = 929
        assert_eq!(rect.y, 929.0);
        // right edge clamped inside 1512 + 2560 - 10 = 4062 => origin_x = 4062 - 360 = 3702
        assert_eq!(rect.x, 3702.0);
        assert_eq!(rect.width, 360.0);
        assert_eq!(rect.height, 480.0);

        // Auto-hide menu bar on primary (visible_top == frame_top == 982):
        let (p_frame, _) = mac_primary_notched();
        let auto_hide_visible = MacScreenRect {
            x: 0.0,
            y: 0.0,
            width: 1512.0,
            height: 982.0,
        };
        let ah_rect = compute_macos_popover_rect(p_frame, auto_hide_visible, 1200.0);
        // bar_bottom capped at frame_top - 24 = 958; top_y = 952; origin_y = 952 - 480 = 472
        assert_eq!(ah_rect.y, 472.0);
    }
}
