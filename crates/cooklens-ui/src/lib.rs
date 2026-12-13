use std::{
    collections::HashSet,
    rc::Rc,
    sync::{
        mpsc::{self, Receiver, Sender},
        Arc, RwLock,
    },
    time::Duration,
};

use cooklens_core::{
    CaptureMode, DisplayState, FixedRecipe, IngredientIcon as IngredientIconData, RecipeDataset,
    RecipeFilters,
};
use dioxus::prelude::*;

include!(concat!(env!("OUT_DIR"), "/ingredient_icon_assets.rs"));

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct UiDisplay {
    pub id: String,
    pub label: String,
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
    pub is_primary: bool,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct UiSnapshot {
    pub running: bool,
    pub starting: bool,
    pub mode: CaptureMode,
    pub display: DisplayState,
    pub error: Option<String>,
    pub available_displays: Vec<UiDisplay>,
    pub selected_display_id: String,
    pub capture_orb_enabled: bool,
    pub main_window_always_on_top: bool,
    pub update_status: UpdateStatus,
    pub update_preview_open: bool,
    pub update_preview_request_id: u64,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct UpdateReleaseLinks {
    pub github: String,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum UpdateStatus {
    Idle,
    Checking,
    UpToDate,
    Available {
        version: String,
        source: String,
        release_url: String,
        notice: Option<String>,
    },
    Downloading {
        version: String,
        source: String,
        received_bytes: u64,
        total_bytes: Option<u64>,
    },
    Cancelling {
        version: String,
        source: String,
    },
    ReadyToInstall {
        version: String,
        source: String,
    },
    Failed {
        message: String,
        links: UpdateReleaseLinks,
    },
    ManualDownload {
        message: String,
        links: UpdateReleaseLinks,
    },
}

impl UpdateStatus {
    pub fn should_show_update_window(&self) -> bool {
        matches!(
            self,
            Self::Available { .. }
                | Self::Downloading { .. }
                | Self::Cancelling { .. }
                | Self::ReadyToInstall { .. }
                | Self::Failed { .. }
                | Self::ManualDownload { .. }
        )
    }
}

impl UiSnapshot {
    pub fn new(available_displays: Vec<UiDisplay>) -> Self {
        let selected_display_id = available_displays
            .iter()
            .find(|display| display.is_primary)
            .or_else(|| available_displays.first())
            .map(|display| display.id.clone())
            .unwrap_or_default();
        Self {
            running: false,
            starting: false,
            mode: CaptureMode::Manual,
            display: DisplayState::Hidden,
            error: None,
            available_displays,
            selected_display_id,
            capture_orb_enabled: true,
            main_window_always_on_top: false,
            update_status: UpdateStatus::Idle,
            update_preview_open: false,
            update_preview_request_id: 0,
        }
    }

    pub fn selected_display(&self) -> Option<&UiDisplay> {
        self.available_displays
            .iter()
            .find(|display| display.id == self.selected_display_id)
    }
}

#[derive(Clone, Debug)]
pub enum UiAction {
    Start,
    Stop,
    StartAutomaticFromOrb,
    ReturnToManualFromOrb,
    TriggerManualCaptureFromOrb,
    SelectCaptureMode(CaptureMode),
    TriggerManualCapture,
    ClearManualDisplay,
    SelectDisplay(String),
    SetCaptureOrbEnabled(bool),
    SetMainWindowAlwaysOnTop(bool),
    CheckForUpdates,
    DownloadUpdate,
    CancelUpdateDownload,
    DismissUpdate,
    IgnoreUpdate,
    InstallUpdate,
    OpenUpdatePreview,
    DismissUpdatePreview,
    Exit,
}

#[derive(Clone)]
pub struct AppStore {
    snapshot: Arc<RwLock<UiSnapshot>>,
    actions: Sender<UiAction>,
}

impl AppStore {
    pub fn channel(displays: Vec<UiDisplay>) -> (Self, Receiver<UiAction>) {
        Self::channel_with_snapshot(UiSnapshot::new(displays))
    }

    pub fn channel_with_snapshot(snapshot: UiSnapshot) -> (Self, Receiver<UiAction>) {
        let (actions, receiver) = mpsc::channel();
        (
            Self {
                snapshot: Arc::new(RwLock::new(snapshot)),
                actions,
            },
            receiver,
        )
    }

    pub fn snapshot(&self) -> UiSnapshot {
        self.snapshot
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }

    pub fn update(&self, update: impl FnOnce(&mut UiSnapshot)) {
        update(
            &mut self
                .snapshot
                .write()
                .unwrap_or_else(std::sync::PoisonError::into_inner),
        );
    }

    pub fn dispatch(&self, action: UiAction) {
        let _ = self.actions.send(action);
    }
}

impl PartialEq for AppStore {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.snapshot, &other.snapshot)
    }
}

#[component]
pub fn UpdateWindow() -> Element {
    let store = use_context::<AppStore>();
    let snapshot = use_signal(|| store.snapshot());
    let snapshot_for_poll = snapshot;
    let store_for_poll = store.clone();
    use_future(move || {
        let mut snapshot = snapshot_for_poll;
        let store = store_for_poll.clone();
        async move {
            loop {
                snapshot.set(store.snapshot());
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
        }
    });
    let state = snapshot();

    rsx! {
        document::Stylesheet { href: asset!("/assets/cooklens.css") }
        main { class: "cooklens-manual update-window",
            header { class: "update-window-header",
                img { class: "update-window-logo", src: asset!("/assets/brand/logo.svg"), alt: "" }
                h1 { "软件更新" }
            }
            UpdatePanel { store, status: state.update_status }
        }
    }
}

#[component]
pub fn UpdatePreviewWindow() -> Element {
    let store = use_context::<AppStore>();
    let request_id = use_signal(|| store.snapshot().update_preview_request_id);
    let status = use_signal(|| UpdatePreviewStatus::Available);
    let request_id_for_poll = request_id;
    let status_for_poll = status;
    let store_for_poll = store.clone();
    use_future(move || {
        let mut request_id = request_id_for_poll;
        let mut status = status_for_poll;
        let store = store_for_poll.clone();
        async move {
            loop {
                let latest_request_id = store.snapshot().update_preview_request_id;
                if request_id() != latest_request_id {
                    request_id.set(latest_request_id);
                    status.set(UpdatePreviewStatus::Available);
                }
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
        }
    });

    rsx! {
        document::Stylesheet { href: asset!("/assets/cooklens.css") }
        main { class: "cooklens-manual update-window",
            header { class: "update-window-header",
                img { class: "update-window-logo", src: asset!("/assets/brand/logo.svg"), alt: "" }
                h1 { "软件更新预览" }
            }
            UpdatePreviewPanel { store, status }
        }
    }
}

#[component]
pub fn CookLensUi() -> Element {
    let store = use_context::<AppStore>();
    let snapshot = use_signal(|| store.snapshot());
    let snapshot_for_poll = snapshot;
    let store_for_poll = store.clone();
    use_future(move || {
        let mut snapshot = snapshot_for_poll;
        let store = store_for_poll.clone();
        async move {
            store.dispatch(UiAction::Start);
            loop {
                snapshot.set(store.snapshot());
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
        }
    });
    let exit_store = store.clone();
    use_drop(move || exit_store.dispatch(UiAction::Exit));
    let state = snapshot();
    let automatic = state.mode == CaptureMode::Automatic;
    let capture_orb_enabled = state.capture_orb_enabled;
    let main_window_always_on_top = state.main_window_always_on_top;
    let orb_toggle_store = store.clone();
    let mode_store = store.clone();
    let action_store = store.clone();
    let display_store = store.clone();
    let pin_store = store.clone();
    let theme_class = if automatic {
        "cooklens-automatic"
    } else {
        "cooklens-manual"
    };

    rsx! {
        document::Stylesheet { href: asset!("/assets/cooklens.css") }
        main { class: "desktop-control-panel {theme_class}",
            header { class: "desktop-header",
                img { class: "desktop-main-logo", src: asset!("/assets/brand/logo.svg"), alt: "CookLens 标志" }
                div { class: "desktop-brand-copy",
                    h1 { "CookLens" }
                    p { "菜谱助手" }
                }
                div { class: "header-spacer" }
                div { class: "orb-setting",
                    span { "显示悬浮球" }
                    button {
                        class: if state.capture_orb_enabled { "toggle-switch is-checked" } else { "toggle-switch" },
                        role: "switch",
                        "aria-checked": "{state.capture_orb_enabled}",
                        onclick: move |_| orb_toggle_store.dispatch(UiAction::SetCaptureOrbEnabled(!capture_orb_enabled)),
                        span { class: "toggle-thumb" }
                    }
                }
            }
            CaptureModeSelector { store: mode_store, mode: state.mode, enabled: !state.starting }
            div { class: "action-area",
                p { class: "action-hint",
                    img {
                        class: "action-hint-icon",
                        src: asset!("/assets/icons/ui/info.svg"),
                        alt: "",
                    }
                    if automatic {
                        "持续识别游戏画面，发现尚未掌握的菜肴时自动显示对应菜谱。"
                    } else if state.capture_orb_enabled {
                        "需要时点击中央「识别画面」按钮或悬浮球，识别当前画面并显示菜谱。"
                    } else {
                        "需要时点击中央「识别画面」按钮，识别当前画面并显示菜谱。"
                    }
                }
                ActionButton { store: action_store, state: state.clone() }
            }
            div { class: "runtime-status",
                span { class: if state.error.is_some() && !state.running { "status-dot error" } else if automatic && state.running { "status-dot active" } else { "status-dot" } }
                span { class: if state.error.is_some() && !state.running { "status-text error" } else if automatic && state.running { "status-text active" } else { "status-text" },
                    if state.starting { "启动中" }
                    else if state.error.is_some() && !state.running { "启动失败" }
                    else if automatic && state.running { "运行中" }
                    else if automatic { "未运行" }
                    else { "待命中" }
                }
            }
            div { class: "desktop-footer",
                DisplaySelector { store: display_store, state: state.clone() }
                button {
                    class: if state.main_window_always_on_top { "pin-button is-active" } else { "pin-button" },
                    title: "主窗口置顶",
                    "aria-label": "主窗口置顶",
                    "aria-pressed": "{state.main_window_always_on_top}",
                    onclick: move |_| pin_store.dispatch(UiAction::SetMainWindowAlwaysOnTop(!main_window_always_on_top)),
                    img { src: asset!("/assets/icons/ui/pushpin.svg"), alt: "" }
                }
            }
        }
    }
}

#[component]
fn UpdatePanel(store: AppStore, status: UpdateStatus) -> Element {
    let information = update_information(&status);
    match status {
        UpdateStatus::Idle | UpdateStatus::Checking | UpdateStatus::UpToDate => rsx! {},
        UpdateStatus::Available { .. } => {
            let Some(information) = information else {
                return rsx! {};
            };
            let UpdateInformation {
                version,
                source,
                release_url,
                notice,
            } = information;
            let download_store = store.clone();
            let ignore_store = store.clone();
            let dismiss_store = store;
            rsx! {
                section { class: "update-panel", role: "status", "aria-live": "polite",
                    div { class: "update-copy",
                        h2 { class: "update-message", "发现新版本 {version}" }
                        span { class: "update-source", "来源：{source}" }
                        if let Some(notice) = notice {
                            div { class: "update-notice",
                                h3 { "发行说明" }
                                p { "{notice}" }
                            }
                        }
                        a { class: "update-release-link", href: "{release_url}", target: "_blank", rel: "noopener noreferrer", "打开发行页面" }
                    }
                    div { class: "update-actions",
                        button {
                            class: "update-action primary",
                            onclick: move |_| dispatch_update_window_action(&download_store, UpdateWindowAction::Download),
                            "立即更新"
                        }
                        button {
                            class: "update-action secondary",
                            onclick: move |_| dispatch_update_window_action(&ignore_store, UpdateWindowAction::Ignore),
                            "忽略这次更新"
                        }
                        button {
                            class: "update-action secondary",
                            onclick: move |_| dispatch_update_window_action(&dismiss_store, UpdateWindowAction::RemindLater),
                            "下次提醒我"
                        }
                    }
                }
            }
        }
        UpdateStatus::Downloading {
            version,
            source,
            received_bytes,
            total_bytes,
        } => {
            let cancel_store = store;
            let percentage = update_progress_percent(received_bytes, total_bytes).unwrap_or(0);
            let progress_text = total_bytes
                .map(|_| format!("{percentage}%"))
                .unwrap_or_else(|| format!("已下载 {} 字节", received_bytes));
            rsx! {
                section { class: "update-panel", role: "status", "aria-live": "polite",
                    div { class: "update-copy",
                        span { class: "update-message", "正在下载 CookLens {version}" }
                        span { class: "update-source", "来源：{source} · {progress_text}" }
                        div { class: "update-progress-track",
                            div { class: "update-progress-value", style: "width: {percentage}%" }
                        }
                    }
                    button {
                        class: "update-action secondary",
                        onclick: move |_| dispatch_update_window_action(&cancel_store, UpdateWindowAction::CancelDownload),
                        "取消"
                    }
                }
            }
        }
        UpdateStatus::Cancelling { version, source } => rsx! {
            section { class: "update-panel", role: "status", "aria-live": "polite",
                span { class: "update-message", "正在取消下载 {version}（{source}）…" }
            }
        },
        UpdateStatus::ReadyToInstall { version, source } => {
            let install_store = store.clone();
            let dismiss_store = store;
            rsx! {
                section { class: "update-panel", role: "status", "aria-live": "polite",
                    div { class: "update-copy",
                        span { class: "update-message", "CookLens {version} 已校验完成" }
                        span { class: "update-source", "来源：{source}" }
                    }
                    div { class: "update-actions",
                        button {
                            class: "update-action primary",
                            onclick: move |_| dispatch_update_window_action(&install_store, UpdateWindowAction::Install),
                            "安装并退出"
                        }
                        button {
                            class: "update-action secondary",
                            onclick: move |_| dispatch_update_window_action(&dismiss_store, UpdateWindowAction::RemindLater),
                            "下次提醒我"
                        }
                    }
                }
            }
        }
        UpdateStatus::Failed { message, links } => {
            let retry_store = store.clone();
            let dismiss_store = store;
            rsx! {
                section { class: "update-panel update-panel-error", role: "alert", "aria-live": "assertive",
                    span { class: "update-message", "更新失败：{message}" }
                    div { class: "update-actions",
                        button {
                            class: "update-action secondary",
                            onclick: move |_| dispatch_update_window_action(&retry_store, UpdateWindowAction::Retry),
                            "重试"
                        }
                        button {
                            class: "update-action secondary",
                            onclick: move |_| dispatch_update_window_action(&dismiss_store, UpdateWindowAction::RemindLater),
                            "关闭"
                        }
                        ReleaseLinks { links }
                    }
                }
            }
        }
        UpdateStatus::ManualDownload { message, links } => {
            let dismiss_store = store;
            rsx! {
                section { class: "update-panel update-panel-error", role: "alert", "aria-live": "assertive",
                    span { class: "update-message", "{message}" }
                    ReleaseLinks { links }
                    button {
                        class: "update-action secondary",
                        onclick: move |_| dispatch_update_window_action(&dismiss_store, UpdateWindowAction::RemindLater),
                        "关闭"
                    }
                }
            }
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
struct UpdateInformation {
    version: String,
    source: String,
    release_url: String,
    notice: Option<String>,
}

fn update_information(status: &UpdateStatus) -> Option<UpdateInformation> {
    match status {
        UpdateStatus::Available {
            version,
            source,
            release_url,
            notice,
        } => Some(UpdateInformation {
            version: version.clone(),
            source: source.clone(),
            release_url: release_url.clone(),
            notice: notice.clone(),
        }),
        _ => None,
    }
}

#[derive(Clone, Copy)]
enum UpdateWindowAction {
    Download,
    Ignore,
    RemindLater,
    CancelDownload,
    Install,
    Retry,
}

fn dispatch_update_window_action(store: &AppStore, action: UpdateWindowAction) {
    store.dispatch(match action {
        UpdateWindowAction::Download => UiAction::DownloadUpdate,
        UpdateWindowAction::Ignore => UiAction::IgnoreUpdate,
        UpdateWindowAction::RemindLater => UiAction::DismissUpdate,
        UpdateWindowAction::CancelDownload => UiAction::CancelUpdateDownload,
        UpdateWindowAction::Install => UiAction::InstallUpdate,
        UpdateWindowAction::Retry => UiAction::CheckForUpdates,
    });
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum UpdatePreviewStatus {
    Available,
    Downloading,
    ReadyToInstall,
    Completed,
}

#[derive(Clone, Copy)]
enum UpdatePreviewAction {
    Download,
    Ignore,
    RemindLater,
    CancelDownload,
    CompleteDownload,
    Install,
    Reopen,
}

#[component]
fn UpdatePreviewPanel(store: AppStore, status: Signal<UpdatePreviewStatus>) -> Element {
    match status() {
        UpdatePreviewStatus::Available => {
            let download_store = store.clone();
            let ignore_store = store.clone();
            let dismiss_store = store;
            rsx! {
                section { class: "update-panel", role: "status", "aria-live": "polite",
                    div { class: "update-copy",
                        h2 { class: "update-message", "发现新版本 99.0.0-preview" }
                        span { class: "update-source", "来源：模拟发行源" }
                        div { class: "update-notice",
                            h3 { "发行说明" }
                            p { "这是仅用于界面验证的模拟发行说明。点击“立即更新”可体验下载、校验和安装状态；所有操作都只影响此演示窗口。" }
                        }
                        a { class: "update-release-link", href: "https://example.test/releases/99.0.0-preview", target: "_blank", rel: "noopener noreferrer", "打开发行页面" }
                    }
                    div { class: "update-actions",
                        button {
                            class: "update-action primary",
                            onclick: move |_| dispatch_preview_action(&download_store, status, UpdatePreviewAction::Download),
                            "立即更新"
                        }
                        button {
                            class: "update-action secondary",
                            onclick: move |_| dispatch_preview_action(&ignore_store, status, UpdatePreviewAction::Ignore),
                            "忽略这次更新"
                        }
                        button {
                            class: "update-action secondary",
                            onclick: move |_| dispatch_preview_action(&dismiss_store, status, UpdatePreviewAction::RemindLater),
                            "下次提醒我"
                        }
                    }
                }
            }
        }
        UpdatePreviewStatus::Downloading => {
            let cancel_store = store.clone();
            let complete_store = store;
            rsx! {
                section { class: "update-panel", role: "status", "aria-live": "polite",
                    div { class: "update-copy",
                        h2 { class: "update-message", "正在模拟下载与校验" }
                        span { class: "update-source", "模拟下载进度：67%" }
                        div { class: "update-progress-track",
                            div { class: "update-progress-value", style: "width: 67%" }
                        }
                    }
                    div { class: "update-actions",
                        button {
                            class: "update-action primary",
                            onclick: move |_| dispatch_preview_action(&complete_store, status, UpdatePreviewAction::CompleteDownload),
                            "模拟完成校验"
                        }
                        button {
                            class: "update-action secondary",
                            onclick: move |_| dispatch_preview_action(&cancel_store, status, UpdatePreviewAction::CancelDownload),
                            "取消演示"
                        }
                    }
                }
            }
        }
        UpdatePreviewStatus::ReadyToInstall => {
            let install_store = store.clone();
            let dismiss_store = store;
            rsx! {
                section { class: "update-panel", role: "status", "aria-live": "polite",
                    div { class: "update-copy",
                        h2 { class: "update-message", "模拟安装包已校验完成" }
                        span { class: "update-source", "来源：模拟发行源" }
                    }
                    div { class: "update-actions",
                        button {
                            class: "update-action primary",
                            onclick: move |_| dispatch_preview_action(&install_store, status, UpdatePreviewAction::Install),
                            "模拟安装"
                        }
                        button {
                            class: "update-action secondary",
                            onclick: move |_| dispatch_preview_action(&dismiss_store, status, UpdatePreviewAction::RemindLater),
                            "下次提醒我"
                        }
                    }
                }
            }
        }
        UpdatePreviewStatus::Completed => {
            let reopen_store = store.clone();
            let dismiss_store = store;
            rsx! {
                section { class: "update-panel", role: "status", "aria-live": "polite",
                    div { class: "update-copy",
                        h2 { class: "update-message", "演示完成" }
                        span { class: "update-source", "未执行实际下载、安装或偏好写入。" }
                    }
                    div { class: "update-actions",
                        button {
                            class: "update-action primary",
                            onclick: move |_| dispatch_preview_action(&reopen_store, status, UpdatePreviewAction::Reopen),
                            "重新预览"
                        }
                        button {
                            class: "update-action secondary",
                            onclick: move |_| dispatch_preview_action(&dismiss_store, status, UpdatePreviewAction::RemindLater),
                            "关闭"
                        }
                    }
                }
            }
        }
    }
}

fn transition_preview_status(
    status: &mut UpdatePreviewStatus,
    action: UpdatePreviewAction,
) -> Option<UiAction> {
    match action {
        UpdatePreviewAction::Download => *status = UpdatePreviewStatus::Downloading,
        UpdatePreviewAction::Ignore | UpdatePreviewAction::RemindLater => {
            *status = UpdatePreviewStatus::Available;
            return Some(UiAction::DismissUpdatePreview);
        }
        UpdatePreviewAction::CancelDownload => *status = UpdatePreviewStatus::Available,
        UpdatePreviewAction::CompleteDownload => *status = UpdatePreviewStatus::ReadyToInstall,
        UpdatePreviewAction::Install => *status = UpdatePreviewStatus::Completed,
        UpdatePreviewAction::Reopen => return Some(UiAction::OpenUpdatePreview),
    }
    None
}

fn dispatch_preview_action(
    store: &AppStore,
    mut status: Signal<UpdatePreviewStatus>,
    action: UpdatePreviewAction,
) {
    if let Some(action) = transition_preview_status(&mut status.write(), action) {
        store.dispatch(action);
    }
}

#[component]
fn ReleaseLinks(links: UpdateReleaseLinks) -> Element {
    let no_links = links.github.is_empty();
    rsx! {
        div { class: "update-release-links",
            if !links.github.is_empty() {
                a { href: "{links.github}", target: "_blank", "GitHub Releases" }
            }
            if no_links {
                span { "更新发行源尚未配置，请联系维护者。" }
            }
        }
    }
}

fn update_progress_percent(received_bytes: u64, total_bytes: Option<u64>) -> Option<u8> {
    let total_bytes = total_bytes.filter(|total| *total > 0)?;
    Some((received_bytes.saturating_mul(100) / total_bytes).min(100) as u8)
}

#[component]
pub fn CookLensCatalogApp() -> Element {
    let dataset = use_signal(|| {
        RecipeDataset::from_json(include_str!("../../../assets/recipes.json"))
            .expect("bundled recipes.json must be valid")
    });
    let dataset = dataset();
    rsx! {
        document::Stylesheet { href: asset!("/assets/cooklens.css") }
        main { class: "cooklens-theme cooklens-manual control-panel",
            header { class: "app-heading",
                img { class: "app-logo", src: asset!("/assets/brand/app_icon_512.png"), alt: "CookLens 标志" }
                h1 { "CookLens 菜谱助手" }
            }
            RecipeCatalogPanel { dataset }
        }
    }
}

#[component]
fn CaptureModeSelector(store: AppStore, mode: CaptureMode, enabled: bool) -> Element {
    let automatic_store = store.clone();
    let manual_store = store;
    rsx! {
        div { class: "capture-mode-selector",
            button {
                class: if mode == CaptureMode::Automatic { "mode-option selected" } else { "mode-option" },
                disabled: !enabled,
                onclick: move |_| automatic_store.dispatch(UiAction::SelectCaptureMode(CaptureMode::Automatic)),
                "自动识别"
            }
            button {
                class: if mode == CaptureMode::Manual { "mode-option selected" } else { "mode-option" },
                disabled: !enabled,
                onclick: move |_| manual_store.dispatch(UiAction::SelectCaptureMode(CaptureMode::Manual)),
                "手动触发"
            }
        }
    }
}

#[component]
fn ActionButton(store: AppStore, state: UiSnapshot) -> Element {
    let automatic = state.mode == CaptureMode::Automatic;
    let action = if !automatic && state.running {
        UiAction::TriggerManualCapture
    } else if automatic && state.running {
        UiAction::Stop
    } else {
        UiAction::Start
    };
    let text = if state.starting {
        "启动中"
    } else if !automatic {
        "识别画面"
    } else if state.running {
        "停止识别"
    } else {
        "开始识别"
    };
    let icon_class = if !automatic {
        "action-icon manual"
    } else if state.running {
        "action-icon stop"
    } else {
        "action-icon start"
    };
    rsx! {
        div { class: "main-action-shell",
            div { class: if state.running && !state.starting { "main-action-ripple active" } else { "main-action-ripple" } }
            button {
                class: "main-action-button",
                disabled: state.starting,
                onclick: move |_| store.dispatch(action.clone()),
                span { class: "{icon_class}" }
                span { class: "main-action-label", "{text}" }
            }
        }
    }
}

#[component]
fn DisplaySelector(store: AppStore, state: UiSnapshot) -> Element {
    let mut expanded = use_signal(|| false);
    let expanded_for_events = expanded;
    use_future(move || {
        let mut expanded = expanded_for_events;
        async move {
            let mut eval = document::eval(
                r#"
                    const selector = document.querySelector(".display-selector");
                    if (selector) {
                        const onPointerDown = (event) => {
                            if (selector.querySelector(".display-menu") && !selector.contains(event.target)) {
                                try { dioxus.send("outside"); } catch (_) {}
                            }
                        };
                        const onKeyDown = (event) => {
                            if (event.key === "Escape" && selector.querySelector(".display-menu")) {
                                try { dioxus.send("escape"); } catch (_) {}
                            }
                        };
                        const onWindowBlur = () => {
                            if (selector.querySelector(".display-menu")) {
                                try { dioxus.send("outside"); } catch (_) {}
                            }
                        };
                        const cleanup = () => {
                            document.removeEventListener("pointerdown", onPointerDown, true);
                            document.removeEventListener("keydown", onKeyDown, true);
                            window.removeEventListener("blur", onWindowBlur);
                            observer.disconnect();
                        };
                        const observer = new MutationObserver(() => {
                            if (!selector.isConnected) cleanup();
                        });
                        document.addEventListener("pointerdown", onPointerDown, true);
                        document.addEventListener("keydown", onKeyDown, true);
                        window.addEventListener("blur", onWindowBlur);
                        observer.observe(document.documentElement, { childList: true, subtree: true });
                    }
                "#,
            );
            while let Ok(event) = eval.recv::<String>().await {
                if event == "outside" || event == "escape" {
                    expanded.set(false);
                }
            }
        }
    });
    let selected = state.selected_display();
    let display_name = selected
        .map(|display| {
            display
                .label
                .split('，')
                .next()
                .unwrap_or(&display.label)
                .split('（')
                .next()
                .unwrap_or(&display.label)
        })
        .unwrap_or("未找到显示器");
    let display_resolution = selected
        .map(|display| format!("{}×{}", display.width, display.height))
        .unwrap_or_default();

    rsx! {
        div { class: "display-selector",
            button {
                class: if expanded() { "display-field is-expanded" } else { "display-field" },
                id: "display-selector-trigger",
                "aria-controls": "display-selection-menu",
                "aria-expanded": "{expanded}",
                "aria-haspopup": "menu",
                onclick: move |_| expanded.toggle(),
                span { class: "display-field-label", "识别显示器" }
                span { class: "display-field-value", "{display_name} · {display_resolution}" }
                span {
                    class: if expanded() { "display-chevron is-expanded" } else { "display-chevron" },
                    "aria-hidden": "true",
                }
            }
            if expanded() {
                div {
                    id: "display-selection-menu",
                    class: "display-menu",
                    role: "menu",
                    "aria-labelledby": "display-selector-trigger",
                    for display in state.available_displays.iter() {
                        DisplayOption {
                            store: store.clone(),
                            display: display.clone(),
                            selected: display.id == state.selected_display_id,
                            on_select: move |_| expanded.set(false),
                        }
                    }
                }
            }
        }
    }
}

#[component]
fn DisplayOption(
    store: AppStore,
    display: UiDisplay,
    selected: bool,
    on_select: EventHandler<()>,
) -> Element {
    rsx! {
        button {
            class: if selected { "display-option selected" } else { "display-option" },
            role: "menuitemradio",
            "aria-checked": "{selected}",
            onclick: move |_| {
                store.dispatch(UiAction::SelectDisplay(display.id.clone()));
                on_select.call(());
            },
            span { "{display.label}" }
            if selected {
                img { class: "display-check", src: asset!("/assets/icons/ui/check.svg"), alt: "当前已选显示器" }
            }
        }
    }
}

#[component]
pub fn OverlayWindow() -> Element {
    let store = use_context::<AppStore>();
    let snapshot = use_signal(|| store.snapshot());
    let mut card_element = use_signal(|| None::<Rc<MountedData>>);
    let desktop_window = dioxus::desktop::window();
    let store_for_poll = store.clone();
    use_future(move || {
        let store = store_for_poll.clone();
        let mut snapshot = snapshot;
        let mut card_element = card_element;
        let desktop_window = desktop_window.clone();
        async move {
            let mut last_size = None;
            loop {
                let state = store.snapshot();
                if matches!(&state.display, DisplayState::Hidden) {
                    card_element.set(None);
                    last_size = None;
                } else {
                    let element = card_element.read().clone();
                    if let Some(element) = element {
                        if let Ok(rect) = element.get_client_rect().await {
                            let size =
                                (rect.width().ceil().max(1.0), rect.height().ceil().max(1.0));
                            if last_size != Some(size) {
                                desktop_window.set_inner_size(dioxus::desktop::LogicalSize::new(
                                    size.0, size.1,
                                ));
                                last_size = Some(size);
                            }
                        }
                    }
                }
                snapshot.set(state);
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
        }
    });
    let state = snapshot();
    let overlay_theme = if state.mode == CaptureMode::Automatic {
        "cooklens-automatic"
    } else {
        "cooklens-manual"
    };
    rsx! {
        document::Stylesheet { href: asset!("/assets/cooklens.css") }
        main { class: "overlay-window {overlay_theme}",
            if let DisplayState::Show { dish_name, dish_matched, ocr_recognized, recipes, .. } = state.display.clone() {
                OverlayCard {
                    store,
                    mode: state.mode,
                    dish_name,
                    dish_matched,
                    ocr_recognized,
                    recipes,
                    onmounted: move |element: Rc<MountedData>| {
                        card_element.set(Some(element))
                    },
                }
            }
        }
    }
}

#[component]
fn OverlayCard(
    store: AppStore,
    mode: CaptureMode,
    dish_name: String,
    dish_matched: bool,
    ocr_recognized: bool,
    recipes: Vec<FixedRecipe>,
    onmounted: EventHandler<Rc<MountedData>>,
) -> Element {
    let query = if !recipes.is_empty() {
        QueryState::Found
    } else if dish_matched {
        QueryState::MatchedNoDetail
    } else if ocr_recognized {
        QueryState::NotInDatabase
    } else {
        QueryState::Unrecognized
    };
    let query_label = query.label(recipes.len());
    let mark_class = query.mark_class();
    let content_class = query.mark_content_class();
    let refresh_store = store.clone();
    let clear_store = store;

    rsx! {
        section {
            class: "overlay-card",
            onmounted: move |event| onmounted.call(event.data()),
            div { class: "overlay-name-ribbon",
                div { class: "overlay-name-plate",
                    span { class: "overlay-dish-name style-default", "{dish_name}" }
                    if mode == CaptureMode::Manual {
                        div { class: "overlay-actions",
                            button {
                                class: "overlay-action secondary",
                                onclick: move |_| refresh_store.dispatch(UiAction::TriggerManualCapture),
                                "刷新"
                            }
                            button {
                                class: "overlay-action secondary-container",
                                onclick: move |_| clear_store.dispatch(UiAction::ClearManualDisplay),
                                "关闭"
                            }
                        }
                    }
                }
            }
            CheckerStrip {}
            div { class: "overlay-body",
                div { class: "query-chip",
                    span { class: "query-mark {mark_class} {content_class}",
                        if query == QueryState::Found {
                            span { class: "query-checkmark" }
                        } else if query == QueryState::MatchedNoDetail { "i" }
                        else if query == QueryState::NotInDatabase { "?" }
                        else { "×" }
                    }
                    span { "{query_label}" }
                }
                for (index, recipe) in recipes.iter().enumerate() {
                    if index > 0 { DashedDivider {} }
                    RecipeBlock { recipe: recipe.clone(), index, count: recipes.len() }
                }
            }
        }
    }
}

#[derive(Clone, Copy, Eq, PartialEq)]
enum QueryState {
    Found,
    MatchedNoDetail,
    NotInDatabase,
    Unrecognized,
}

impl QueryState {
    fn label(self, count: usize) -> String {
        match self {
            Self::Found => format!("找到 {count} 条菜谱记录"),
            Self::MatchedNoDetail => "未找到该菜名的菜谱数据".to_owned(),
            Self::NotInDatabase => "未找到匹配的菜谱数据".to_owned(),
            Self::Unrecognized => "未能识别菜名".to_owned(),
        }
    }

    fn mark_class(self) -> &'static str {
        match self {
            Self::Found => "query-found",
            Self::MatchedNoDetail => "query-info",
            Self::NotInDatabase => "query-unknown",
            Self::Unrecognized => "query-error",
        }
    }

    fn mark_content_class(self) -> &'static str {
        match self {
            Self::Found => "on-primary",
            Self::MatchedNoDetail => "on-tertiary",
            Self::NotInDatabase => "on-surface",
            Self::Unrecognized => "on-error",
        }
    }
}

#[component]
fn CheckerStrip() -> Element {
    rsx! { div { class: "checker-strip" } }
}

#[component]
fn RecipeBlock(recipe: FixedRecipe, index: usize, count: usize) -> Element {
    let effect = if recipe.effect.is_empty() {
        "无".to_owned()
    } else {
        recipe.effect.clone()
    };
    let difficulty_class = difficulty_chip_class(&recipe.difficulty);
    rsx! {
        section { class: "overlay-recipe-block",
            if count > 1 { h3 { "记录 {index + 1}/{count}" } }
            h4 { "所需食材" }
            div { class: "overlay-ingredients",
                for ingredient in recipe.required_ingredients.iter() {
                    IngredientBubble {
                        name: ingredient.name.clone(),
                        icon: ingredient.icon.clone(),
                        style: ingredient.style.clone(),
                    }
                }
            }
            InfoLine { label: "恢复体力".to_owned(), value: recipe.stamina.to_string() }
            InfoLine { label: "效果".to_owned(), value: effect }
            div { class: "overlay-tool-difficulty",
                span { class: "overlay-field-label", "厨具" }
                InfoChip { text: recipe.cookware.clone(), chip_class: "cookware-theme".to_owned() }
                span { class: "overlay-tool-spacer" }
                span { class: "overlay-field-label", "难度" }
                InfoChip { text: recipe.difficulty.clone(), chip_class: difficulty_class.to_owned() }
            }
        }
    }
}

fn difficulty_chip_class(difficulty: &str) -> &'static str {
    match difficulty {
        "简单" => "difficulty-simple",
        "招牌" => "difficulty-signature",
        "宴客" => "difficulty-banquet",
        _ => "difficulty-default",
    }
}

#[component]
fn IngredientBubble(name: String, icon: IngredientIconData, style: String) -> Element {
    let style_class = ingredient_style_class(&style);
    rsx! {
        div { class: "ingredient-bubble",
            IngredientIcon { icon }
            span { class: "ingredient-name {style_class}", "{name}" }
        }
    }
}

fn ingredient_style_class(style: &str) -> &'static str {
    match style {
        "紫色" => "style-purple",
        "金色" => "style-gold",
        _ => "style-default",
    }
}

#[component]
fn IngredientIcon(icon: IngredientIconData) -> Element {
    let icon_sources = ingredient_icon_sources(&icon);
    rsx! {
        for src in icon_sources {
            img { class: "ingredient-icon", src, alt: "食材图标" }
        }
    }
}

fn ingredient_icon_sources(icon: &IngredientIconData) -> Vec<String> {
    let filenames = match icon {
        IngredientIconData::Single(filename) => std::slice::from_ref(filename),
        IngredientIconData::Multiple(filenames) => filenames.as_slice(),
    };
    let mut sources = Vec::new();
    for filename in filenames {
        if let Some(source) = bundled_ingredient_icon_asset(filename) {
            if !sources.contains(&source) {
                sources.push(source);
            }
        }
    }
    if sources.is_empty() {
        sources.push(asset!("/assets/icons/categories/other.png").to_string());
    }
    sources
}

#[component]
fn InfoLine(label: String, value: String) -> Element {
    rsx! {
        div { class: "overlay-info-line",
            span { class: "overlay-field-label", "{label}" }
            span { class: "overlay-info-value", "{value}" }
        }
    }
}

#[component]
fn InfoChip(text: String, chip_class: String) -> Element {
    rsx! {
        span { class: "overlay-info-chip {chip_class}",
            "{text}"
        }
    }
}

#[component]
fn DashedDivider() -> Element {
    rsx! { div { class: "overlay-divider" } }
}

const CAPTURE_ORB_COLLAPSED_WIDTH: f64 = 64.0;
const CAPTURE_ORB_MANUAL_EXPANDED_WIDTH: f64 = 240.0;
const CAPTURE_ORB_AUTOMATIC_EXPANDED_WIDTH: f64 = 168.0;
const CAPTURE_ORB_HEIGHT: f64 = 64.0;

fn capture_orb_automatic_active(mode: CaptureMode, running: bool, starting: bool) -> bool {
    mode == CaptureMode::Automatic && (running || starting)
}

fn capture_orb_window_width(automatic_active: bool, expanded: bool) -> f64 {
    if expanded && automatic_active {
        CAPTURE_ORB_AUTOMATIC_EXPANDED_WIDTH
    } else if expanded {
        CAPTURE_ORB_MANUAL_EXPANDED_WIDTH
    } else {
        CAPTURE_ORB_COLLAPSED_WIDTH
    }
}

#[component]
pub fn CaptureOrbWindow() -> Element {
    let store = use_context::<AppStore>();
    let snapshot = use_signal(|| store.snapshot());
    let mut hovered = use_signal(|| false);
    let window = dioxus::desktop::window();
    let snapshot_for_poll = snapshot;
    let hovered_for_poll = hovered;
    let store_for_poll = store.clone();
    let window_for_poll = window.clone();
    use_future(move || {
        let store = store_for_poll.clone();
        let mut snapshot = snapshot_for_poll;
        let hovered = hovered_for_poll;
        let window = window_for_poll.clone();
        async move {
            let mut last_width = None;
            loop {
                let state = store.snapshot();
                let automatic_active =
                    capture_orb_automatic_active(state.mode, state.running, state.starting);
                let expanded = automatic_active || hovered();
                let width = capture_orb_window_width(automatic_active, expanded);
                if last_width != Some(width) {
                    window.set_inner_size(dioxus::desktop::LogicalSize::new(
                        width,
                        CAPTURE_ORB_HEIGHT,
                    ));
                    last_width = Some(width);
                }
                snapshot.set(state);
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
        }
    });
    let state = snapshot();
    let automatic_active = capture_orb_automatic_active(state.mode, state.running, state.starting);
    let expanded = automatic_active || hovered();
    let theme_class = if automatic_active {
        "cooklens-automatic"
    } else {
        "cooklens-manual"
    };
    let enter_width = capture_orb_window_width(automatic_active, true);
    let leave_width = capture_orb_window_width(automatic_active, automatic_active);
    let expand_window = window.clone();
    let collapse_window = window.clone();
    let drag_window = window;
    let start_automatic_store = store.clone();
    let manual_capture_store = store.clone();
    let stop_automatic_store = store;
    rsx! {
        document::Stylesheet { href: asset!("/assets/cooklens.css") }
        main {
            class: if expanded {
                "capture-orb-window is-expanded {theme_class}"
            } else {
                "capture-orb-window {theme_class}"
            },
            onmousedown: move |_| drag_window.drag(),
            onmouseenter: move |_| {
                hovered.set(true);
                expand_window.set_inner_size(dioxus::desktop::LogicalSize::new(enter_width, CAPTURE_ORB_HEIGHT));
            },
            onmouseleave: move |_| {
                hovered.set(false);
                collapse_window.set_inner_size(dioxus::desktop::LogicalSize::new(leave_width, CAPTURE_ORB_HEIGHT));
            },
            div {
                class: if automatic_active {
                    "capture-orb is-expanded is-automatic-expanded"
                } else if expanded {
                    "capture-orb is-expanded"
                } else {
                    "capture-orb"
                },
                div { class: "capture-orb-base" }
                div {
                    class: "capture-orb-drag-handle",
                    title: "拖动悬浮球",
                    img { src: asset!("/assets/brand/logo_1024.png"), alt: "" }
                }
                if expanded {
                    if automatic_active {
                        button {
                            class: "capture-orb-action",
                            title: "停止自动识别",
                            onmousedown: move |event| event.stop_propagation(),
                            onclick: move |_| stop_automatic_store.dispatch(UiAction::ReturnToManualFromOrb),
                            if hovered() { "停止识别" } else { "自动识别中" }
                        }
                    } else {
                        button {
                            class: "capture-orb-action",
                            title: "开始自动识别",
                            onmousedown: move |event| event.stop_propagation(),
                            onclick: move |_| start_automatic_store.dispatch(UiAction::StartAutomaticFromOrb),
                            "自动识别"
                        }
                        button {
                            class: "capture-orb-action",
                            title: "点击识别画面",
                            onmousedown: move |event| event.stop_propagation(),
                            onclick: move |_| manual_capture_store.dispatch(UiAction::TriggerManualCaptureFromOrb),
                            "手动触发"
                        }
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod capture_orb_tests {
    use super::*;

    #[test]
    fn orb_layout_uses_the_selected_mode_only_after_automatic_capture_starts() {
        assert!(!capture_orb_automatic_active(
            CaptureMode::Automatic,
            false,
            false
        ));
        assert!(capture_orb_automatic_active(
            CaptureMode::Automatic,
            true,
            false
        ));
        assert!(capture_orb_automatic_active(
            CaptureMode::Automatic,
            false,
            true
        ));
        assert!(!capture_orb_automatic_active(
            CaptureMode::Manual,
            true,
            false
        ));

        assert_eq!(capture_orb_window_width(false, false), 64.0);
        assert_eq!(capture_orb_window_width(false, true), 240.0);
        assert_eq!(capture_orb_window_width(true, true), 168.0);
    }
}

#[component]
pub fn RecipeCatalogPanel(dataset: RecipeDataset) -> Element {
    let mut filters = use_signal(RecipeFilters::default);
    let current_filters = filters();
    let recipes = dataset.filter(&current_filters);
    let difficulties = dataset.difficulties();
    let cookwares = dataset.cookwares();
    let effects = dataset.effects();
    let stamina_recoveries = dataset
        .stamina_recoveries()
        .into_iter()
        .map(|value| value.to_string())
        .collect::<Vec<_>>();

    rsx! {
        section { class: "catalog-panel",
            div { class: if current_filters.query.is_empty() { "search-field" } else { "search-field has-value" },
                label { class: "search-label", r#for: "recipe-search", "搜索菜名、食材、效果或数值" }
                input {
                    id: "recipe-search",
                    class: "recipe-search",
                    r#type: "text",
                    value: "{current_filters.query}",
                    oninput: move |event| filters.with_mut(|state| state.query = event.value()),
                }
            }
            FilterLine {
                title: "难度".to_owned(),
                options: difficulties,
                selected: current_filters.difficulties.clone(),
                on_toggle: move |value| filters.with_mut(|state| toggle(&mut state.difficulties, value)),
            }
            FilterLine {
                title: "厨具".to_owned(),
                options: cookwares,
                selected: current_filters.cookwares.clone(),
                on_toggle: move |value| filters.with_mut(|state| toggle(&mut state.cookwares, value)),
            }
            FilterLine {
                title: "效果".to_owned(),
                options: effects,
                selected: current_filters.effects.clone(),
                on_toggle: move |value| filters.with_mut(|state| toggle(&mut state.effects, value)),
            }
            FilterLine {
                title: "体力".to_owned(),
                options: stamina_recoveries,
                selected: current_filters.stamina_recoveries.iter().map(ToString::to_string).collect(),
                on_toggle: move |value: String| {
                    if let Ok(value) = value.parse::<i32>() {
                        filters.with_mut(|state| {
                            if !state.stamina_recoveries.remove(&value) {
                                state.stamina_recoveries.insert(value);
                            }
                        });
                    }
                },
            }
            div { class: "catalog-summary",
                div { class: "catalog-summary-actions",
                    span { "菜谱 {recipes.len()} / {dataset.fixed_recipes.len()} 条" }
                    button {
                        class: "clear-filters",
                        onclick: move |_| filters.set(RecipeFilters::default()),
                        "清除筛选"
                    }
                }
                span { class: "catalog-meta", "数据更新于 {dataset.page_updated} · 筛选项可多选" }
            }
            div { class: "recipe-list",
                if recipes.is_empty() {
                    p { class: "empty-results", "没有符合条件的菜谱" }
                }
                for recipe in recipes.iter() {
                    RecipeCard { recipe: recipe.clone() }
                }
            }
        }
    }
}

#[component]
fn FilterLine(
    title: String,
    options: Vec<String>,
    selected: HashSet<String>,
    on_toggle: EventHandler<String>,
) -> Element {
    rsx! {
        div { class: "filter-line",
            span { class: "filter-title", "{title}" }
            div { class: "filter-options",
                for option in options.iter() {
                    FilterChip {
                        label: option.clone(),
                        selected: selected.contains(option),
                        on_toggle,
                    }
                }
            }
        }
    }
}

#[component]
fn FilterChip(label: String, selected: bool, on_toggle: EventHandler<String>) -> Element {
    let value = label.clone();
    rsx! {
        button {
            class: if selected { "filter-chip selected" } else { "filter-chip" },
            "aria-pressed": "{selected}",
            onclick: move |_| on_toggle.call(value.clone()),
            "{label}"
        }
    }
}

#[component]
fn RecipeCard(recipe: FixedRecipe) -> Element {
    let effect = if recipe.effect.is_empty() {
        "无".to_owned()
    } else {
        recipe.effect.clone()
    };

    rsx! {
        article { class: "recipe-card",
            h2 { class: "recipe-name style-default", "{recipe.name}" }
            p { class: "ingredient-heading", "所需食材（顺序不固定）" }
            div { class: "ingredient-row",
                for ingredient in recipe.required_ingredients.iter() {
                    span { class: "ingredient-chip style-default", "{ingredient.name}" }
                }
            }
            p { class: "recipe-info", "恢复体力：{recipe.stamina}" }
            p { class: "recipe-info", "效果：{effect}" }
            div { class: "recipe-details",
                span { class: "recipe-detail style-default", "厨具：{recipe.cookware}" }
                span { class: "recipe-detail style-default", "难度：{recipe.difficulty}" }
            }
        }
    }
}

fn toggle(selected: &mut HashSet<String>, value: String) {
    if !selected.remove(&value) {
        selected.insert(value);
    }
}

#[cfg(test)]
mod update_status_tests {
    use super::*;

    #[test]
    fn update_progress_is_bounded_and_unknown_totals_are_indeterminate() {
        assert_eq!(update_progress_percent(25, Some(100)), Some(25));
        assert_eq!(update_progress_percent(150, Some(100)), Some(100));
        assert_eq!(update_progress_percent(25, None), None);
        assert_eq!(update_progress_percent(25, Some(0)), None);
    }

    #[test]
    fn snapshots_start_with_no_update_prompt() {
        assert_eq!(
            UiSnapshot::new(Vec::new()).update_status,
            UpdateStatus::Idle
        );
    }

    #[test]
    fn update_window_visibility_excludes_checking_and_up_to_date_states() {
        assert!(!UpdateStatus::Idle.should_show_update_window());
        assert!(!UpdateStatus::Checking.should_show_update_window());
        assert!(!UpdateStatus::UpToDate.should_show_update_window());
        assert!(UpdateStatus::Available {
            version: "0.2.0".to_owned(),
            source: "GitHub".to_owned(),
            release_url: "https://example.test/releases/0.2.0".to_owned(),
            notice: None,
        }
        .should_show_update_window());
        assert!(UpdateStatus::Failed {
            message: "download failed".to_owned(),
            links: UpdateReleaseLinks {
                github: String::new(),
            },
        }
        .should_show_update_window());
    }

    #[test]
    fn available_update_information_preserves_release_details() {
        let status = UpdateStatus::Available {
            version: "0.2.0".to_owned(),
            source: "GitHub".to_owned(),
            release_url: "https://example.test/releases/0.2.0".to_owned(),
            notice: Some("修复问题".to_owned()),
        };

        assert_eq!(
            update_information(&status),
            Some(UpdateInformation {
                version: "0.2.0".to_owned(),
                source: "GitHub".to_owned(),
                release_url: "https://example.test/releases/0.2.0".to_owned(),
                notice: Some("修复问题".to_owned()),
            })
        );
        assert_eq!(update_information(&UpdateStatus::Idle), None);
    }

    #[test]
    fn update_window_buttons_dispatch_controller_actions() {
        let (store, actions) = AppStore::channel(Vec::new());

        dispatch_update_window_action(&store, UpdateWindowAction::Download);
        assert!(matches!(actions.recv().unwrap(), UiAction::DownloadUpdate));
        dispatch_update_window_action(&store, UpdateWindowAction::Ignore);
        assert!(matches!(actions.recv().unwrap(), UiAction::IgnoreUpdate));
        dispatch_update_window_action(&store, UpdateWindowAction::RemindLater);
        assert!(matches!(actions.recv().unwrap(), UiAction::DismissUpdate));
        dispatch_update_window_action(&store, UpdateWindowAction::CancelDownload);
        assert!(matches!(
            actions.recv().unwrap(),
            UiAction::CancelUpdateDownload
        ));
        dispatch_update_window_action(&store, UpdateWindowAction::Install);
        assert!(matches!(actions.recv().unwrap(), UiAction::InstallUpdate));
        dispatch_update_window_action(&store, UpdateWindowAction::Retry);
        assert!(matches!(actions.recv().unwrap(), UiAction::CheckForUpdates));
    }

    #[test]
    fn preview_actions_only_change_local_demo_state_or_preview_visibility() {
        let mut status = UpdatePreviewStatus::Available;

        assert!(transition_preview_status(&mut status, UpdatePreviewAction::Download).is_none());
        assert_eq!(status, UpdatePreviewStatus::Downloading);
        assert!(
            transition_preview_status(&mut status, UpdatePreviewAction::CompleteDownload).is_none()
        );
        assert_eq!(status, UpdatePreviewStatus::ReadyToInstall);
        assert!(transition_preview_status(&mut status, UpdatePreviewAction::Install).is_none());
        assert_eq!(status, UpdatePreviewStatus::Completed);
        assert!(matches!(
            transition_preview_status(&mut status, UpdatePreviewAction::Reopen),
            Some(UiAction::OpenUpdatePreview)
        ));
        assert!(matches!(
            transition_preview_status(&mut status, UpdatePreviewAction::Ignore),
            Some(UiAction::DismissUpdatePreview)
        ));
        assert_eq!(status, UpdatePreviewStatus::Available);
    }
}

#[cfg(test)]
mod ingredient_style_tests {
    use super::ingredient_style_class;

    #[test]
    fn ingredient_style_maps_to_overlay_text_color_class() {
        assert_eq!(ingredient_style_class("紫色"), "style-purple");
        assert_eq!(ingredient_style_class("金色"), "style-gold");
        assert_eq!(ingredient_style_class(""), "style-default");
    }
}

#[cfg(test)]
mod difficulty_chip_tests {
    use super::difficulty_chip_class;

    #[test]
    fn difficulty_levels_map_to_their_overlay_color_classes() {
        assert_eq!(difficulty_chip_class("简单"), "difficulty-simple");
        assert_eq!(difficulty_chip_class("招牌"), "difficulty-signature");
        assert_eq!(difficulty_chip_class("宴客"), "difficulty-banquet");
        assert_eq!(difficulty_chip_class("未知"), "difficulty-default");
    }
}

#[cfg(test)]
mod ingredient_icon_tests {
    use super::{ingredient_icon_sources, IngredientIconData};

    #[test]
    fn string_icon_matches_a_bundled_file_by_exact_filename() {
        let sources = ingredient_icon_sources(&IngredientIconData::Single("fruits.png".to_owned()));

        assert_eq!(sources.len(), 1);
        assert!(sources[0].contains("fruits.png"));
    }

    #[test]
    fn missing_string_icon_uses_the_other_fallback() {
        let sources = ingredient_icon_sources(&IngredientIconData::Single(
            "FoodTypeIcon_001.png".to_owned(),
        ));

        assert_eq!(sources.len(), 1);
        assert!(sources[0].contains("other.png"));
    }

    #[test]
    fn icon_array_uses_each_matching_file() {
        let sources = ingredient_icon_sources(&IngredientIconData::Multiple(vec![
            "fruits.png".to_owned(),
            "vegetables.png".to_owned(),
        ]));

        assert_eq!(sources.len(), 2);
        assert!(sources[0].contains("fruits.png"));
        assert!(sources[1].contains("vegetables.png"));
    }

    #[test]
    fn icon_array_with_no_matches_uses_one_other_fallback() {
        let sources = ingredient_icon_sources(&IngredientIconData::Multiple(vec![
            "FoodTypeIcon_001.png".to_owned(),
            "FoodTypeIcon_005.png".to_owned(),
        ]));

        assert_eq!(sources.len(), 1);
        assert!(sources[0].contains("other.png"));
    }
}
