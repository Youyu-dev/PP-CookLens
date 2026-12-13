use std::time::Duration;

use cooklens_core::{CaptureMode, DisplayState};
#[cfg(debug_assertions)]
use cooklens_ui::UpdatePreviewWindow;
use cooklens_ui::{AppStore, CaptureOrbWindow, OverlayWindow, UiSnapshot, UpdateWindow};
use dioxus::desktop::tao::dpi::PhysicalPosition;
use dioxus::desktop::tao::platform::windows::WindowBuilderExtWindows;
use dioxus::desktop::{self, Config, LogicalSize, WindowBuilder, WindowCloseBehaviour};
use dioxus::prelude::*;

use crate::{
    controller::{CAPTURE_ORB_TITLE, CONTROL_WINDOW_TITLE, OVERLAY_TITLE},
    display_selection::top_center_window_position,
    win32::{self, ScreenRect},
};

#[component]
pub fn DesktopHost() -> Element {
    let store = use_context::<AppStore>();
    let desktop = desktop::window();
    let store_for_windows = store.clone();
    use_future(move || {
        let desktop = desktop.clone();
        let store = store_for_windows.clone();
        async move {
            let mut overlay_dom = VirtualDom::new(OverlayWindow);
            overlay_dom.insert_any_root_context(Box::new(store.clone()));
            let overlay_config = Config::new()
                .with_window(
                    WindowBuilder::new()
                        .with_title(OVERLAY_TITLE)
                        .with_inner_size(LogicalSize::new(340.0, 1.0))
                        .with_decorations(false)
                        .with_always_on_top(true)
                        .with_resizable(false)
                        .with_visible(false),
                )
                .with_close_behaviour(WindowCloseBehaviour::WindowCloses)
                .with_background_color((239, 245, 242, 255));
            let overlay = desktop.new_window(overlay_dom, overlay_config).await;

            let mut orb_dom = VirtualDom::new(CaptureOrbWindow);
            orb_dom.insert_any_root_context(Box::new(store.clone()));
            let orb_config = Config::new()
                .with_window(
                    WindowBuilder::new()
                        .with_title(CAPTURE_ORB_TITLE)
                        .with_inner_size(LogicalSize::new(64.0, 64.0))
                        .with_position(PhysicalPosition::new(0, 0))
                        .with_skip_taskbar(true)
                        .with_decorations(false)
                        .with_always_on_top(true)
                        .with_resizable(false)
                        .with_visible(false),
                )
                .with_close_behaviour(WindowCloseBehaviour::WindowCloses)
                .with_background_color((18, 165, 148, 255));
            let orb = desktop.new_window(orb_dom, orb_config).await;
            if let Some(hwnd) = win32::find_window_by_title(CAPTURE_ORB_TITLE) {
                win32::style_interactive_tool_window(hwnd);
            }

            let mut update_dom = VirtualDom::new(UpdateWindow);
            update_dom.insert_any_root_context(Box::new(store.clone()));
            let update_config = Config::new()
                .with_window(
                    WindowBuilder::new()
                        .with_title("CookLens 软件更新")
                        .with_inner_size(LogicalSize::new(400.0, 280.0))
                        .with_resizable(false)
                        .with_maximizable(false)
                        .with_visible(false),
                )
                .with_menu(None)
                .with_close_behaviour(WindowCloseBehaviour::WindowHides)
                .with_background_color((245, 251, 248, 255));
            let update_window = desktop.new_window(update_dom, update_config).await;

            #[cfg(debug_assertions)]
            let preview_window = {
                let mut preview_dom = VirtualDom::new(UpdatePreviewWindow);
                preview_dom.insert_any_root_context(Box::new(store.clone()));
                let preview_config = Config::new()
                    .with_window(
                        WindowBuilder::new()
                            .with_title("CookLens 更新预览")
                            .with_inner_size(LogicalSize::new(400.0, 420.0))
                            .with_resizable(false)
                            .with_maximizable(false)
                            .with_visible(false),
                    )
                    .with_menu(None)
                    .with_close_behaviour(WindowCloseBehaviour::WindowHides)
                    .with_background_color((245, 251, 248, 255));
                desktop.new_window(preview_dom, preview_config).await
            };

            let mut last_positioned_display = String::new();
            let mut last_caption_mode = None;
            let mut last_update_window_visible = false;
            #[cfg(debug_assertions)]
            let mut last_preview_request_id = 0;
            loop {
                let state = store.snapshot();
                if last_caption_mode != Some(state.mode) {
                    if let Some(hwnd) = win32::find_window_by_title(CONTROL_WINDOW_TITLE) {
                        if let Err(error) =
                            win32::set_caption_color(hwnd, caption_color_for_mode(state.mode))
                        {
                            eprintln!(
                                "[CookLens] 无法设置主窗口标题栏颜色（DWM 错误：{error:#x}）"
                            );
                        }
                        last_caption_mode = Some(state.mode);
                    }
                }
                let show_result = matches!(&state.display, DisplayState::Show { .. });
                overlay
                    .window
                    .set_visible(should_show_overlay(&state, show_result));
                orb.window
                    .set_visible(should_show_capture_orb(&state, show_result));
                let show_update_window = state.update_status.should_show_update_window();
                if show_update_window && !last_update_window_visible {
                    update_window.window.set_visible(true);
                } else if !show_update_window {
                    update_window.window.set_visible(false);
                }
                last_update_window_visible = show_update_window;
                #[cfg(debug_assertions)]
                {
                    if state.update_preview_open
                        && state.update_preview_request_id != last_preview_request_id
                    {
                        preview_window.window.set_visible(true);
                    }
                    if !state.update_preview_open {
                        preview_window.window.set_visible(false);
                    }
                    last_preview_request_id = state.update_preview_request_id;
                }
                if let Some(display) = state.selected_display() {
                    if display.id != last_positioned_display {
                        let bounds = ScreenRect {
                            x: display.x,
                            y: display.y,
                            width: display.width,
                            height: display.height,
                        };
                        let width = orb.window.outer_size().width as i32;
                        let (x, y) = top_center_window_position(bounds, width);
                        orb.window.set_outer_position(PhysicalPosition::new(x, y));
                        last_positioned_display.clone_from(&display.id);
                    }
                }
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
        }
    });
    rsx! { cooklens_ui::CookLensUi {} }
}

fn caption_color_for_mode(mode: CaptureMode) -> (u8, u8, u8) {
    match mode {
        CaptureMode::Manual => (245, 251, 248),
        CaptureMode::Automatic => (249, 249, 255),
    }
}

fn should_show_capture_orb(state: &UiSnapshot, show_result: bool) -> bool {
    state.capture_orb_enabled
        && (state.mode == CaptureMode::Automatic || (state.running && !show_result))
}

fn should_show_overlay(state: &UiSnapshot, show_result: bool) -> bool {
    show_result && (state.running || state.mode == CaptureMode::Automatic)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn orb_remains_visible_over_automatic_results_but_yields_to_manual_results() {
        let mut state = UiSnapshot::new(Vec::new());
        state.running = true;
        state.capture_orb_enabled = true;

        state.mode = CaptureMode::Automatic;
        assert!(should_show_capture_orb(&state, true));
        assert!(!should_show_overlay(&state, false));
        assert!(should_show_overlay(&state, true));
        state.running = false;
        assert!(should_show_capture_orb(&state, false));
        assert!(should_show_capture_orb(&state, true));
        assert!(should_show_overlay(&state, true));

        state.mode = CaptureMode::Manual;
        state.running = true;
        assert!(!should_show_capture_orb(&state, true));
        assert!(should_show_capture_orb(&state, false));
        assert!(should_show_overlay(&state, true));

        state.capture_orb_enabled = false;
        assert!(!should_show_capture_orb(&state, false));
    }

    #[test]
    fn caption_color_matches_the_control_panel_surface_for_each_mode() {
        assert_eq!(caption_color_for_mode(CaptureMode::Manual), (245, 251, 248));
        assert_eq!(
            caption_color_for_mode(CaptureMode::Automatic),
            (249, 249, 255)
        );
    }
}
