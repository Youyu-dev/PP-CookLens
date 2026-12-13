mod assets;
mod bootstrap;
mod capture;
mod controller;
mod display_selection;
mod host;
mod onnx;
mod preferences;
mod update;
mod win32;

#[cfg(all(test, feature = "screenshot-fixtures"))]
mod fixtures;

use cooklens_ui::{AppStore, UiSnapshot, UpdateStatus};

fn main() {
    win32::enable_dpi_awareness();
    let displays = display_selection::enumerate_displays();
    let preferences = preferences::DesktopPreferences::new();
    let mut initial_state = UiSnapshot::new(displays);
    initial_state.capture_orb_enabled = preferences.capture_orb_enabled();
    initial_state.main_window_always_on_top = preferences.main_window_always_on_top();
    initial_state.update_status = UpdateStatus::Checking;
    let (store, actions) = AppStore::channel_with_snapshot(initial_state);
    let _controller = controller::spawn_controller(actions, store.clone());
    store.dispatch(cooklens_ui::UiAction::CheckForUpdates);

    let icon: dioxus::desktop::tao::window::Icon =
        dioxus::desktop::icon_from_memory(include_bytes!("../../../assets/brand/app_icon_512.png"))
            .expect("bundled CookLens app icon must be valid");
    let window = dioxus::desktop::WindowBuilder::new()
        .with_title(controller::CONTROL_WINDOW_TITLE)
        .with_inner_size(dioxus::desktop::LogicalSize::new(432.0, 628.0))
        .with_resizable(false)
        .with_maximizable(false)
        .with_always_on_top(store.snapshot().main_window_always_on_top);
    let config = dioxus::desktop::Config::new()
        .with_window(window)
        .with_icon(icon)
        .with_menu(None);

    dioxus::LaunchBuilder::desktop()
        .with_context(store)
        .with_cfg(config)
        .launch(host::DesktopHost);
}
