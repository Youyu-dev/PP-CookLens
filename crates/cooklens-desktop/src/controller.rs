use std::{
    path::{Path, PathBuf},
    process::Command,
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering},
        mpsc::Receiver,
        Arc, Mutex,
    },
    thread::{self, JoinHandle},
    time::Duration,
};

use cooklens_core::{
    ButtonStatus, CaptureControl, CaptureMode, DisplayState, FrameEvent, OverlayEngine,
    OverlaySpec, RoiMapper,
};
use cooklens_ui::{AppStore, UiAction, UpdateReleaseLinks, UpdateStatus};
use winreg::{
    enums::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_READ, KEY_WOW64_32KEY, KEY_WOW64_64KEY},
    RegKey,
};

use crate::{
    bootstrap::{create_runtime, RuntimeBundle},
    capture::GameWindowSource,
    preferences::DesktopPreferences,
    update::{self, AvailableUpdate, DownloadProgress, InstallerKind, VerifiedInstaller},
    win32::{self, ScreenRect},
};

pub const CONTROL_WINDOW_TITLE: &str = "CookLens 菜谱助手";
pub const OVERLAY_TITLE: &str = "CookLensOverlay";
pub const CAPTURE_ORB_TITLE: &str = "CookLensCaptureOrb";

struct ControllerRuntime {
    spec: OverlaySpec,
    engine: Arc<Mutex<OverlayEngine>>,
    capture_control: CaptureControl,
}

struct FollowTask {
    stopped: Arc<AtomicBool>,
    thread: JoinHandle<()>,
}

impl FollowTask {
    fn stop(self) {
        self.stopped.store(true, Ordering::Release);
        let _ = self.thread.join();
    }
}

pub fn spawn_controller(receiver: Receiver<UiAction>, store: AppStore) -> JoinHandle<()> {
    thread::Builder::new()
        .name("cooklens-controller".to_owned())
        .spawn(move || {
            let mut controller = DesktopController::new(receiver, store);
            controller.run();
        })
        .expect("failed to create CookLens controller thread")
}

struct DesktopController {
    receiver: Receiver<UiAction>,
    store: AppStore,
    runtime: Option<ControllerRuntime>,
    source: Option<GameWindowSource>,
    follower: Option<FollowTask>,
    capture_generation: u64,
    running: bool,
    update_check_running: Arc<AtomicBool>,
    update_generation: Arc<AtomicU64>,
    available_update: Arc<Mutex<Option<AvailableUpdate>>>,
    download_cancel: Option<Arc<AtomicBool>>,
    verified_installer: Arc<Mutex<Option<VerifiedInstaller>>>,
}

impl DesktopController {
    fn new(receiver: Receiver<UiAction>, store: AppStore) -> Self {
        Self {
            receiver,
            store,
            runtime: None,
            source: None,
            follower: None,
            capture_generation: 0,
            running: false,
            update_check_running: Arc::new(AtomicBool::new(false)),
            update_generation: Arc::new(AtomicU64::new(0)),
            available_update: Arc::new(Mutex::new(None)),
            download_cancel: None,
            verified_installer: Arc::new(Mutex::new(None)),
        }
    }

    fn run(&mut self) {
        while let Ok(action) = self.receiver.recv() {
            if matches!(action, UiAction::Exit) {
                self.cancel_update_work();
                self.stop();
                self.close_child_windows();
                return;
            }
            self.handle_action(action);
        }
        self.cancel_update_work();
        self.stop();
        self.close_child_windows();
    }

    fn cancel_update_work(&mut self) {
        self.update_generation.fetch_add(1, Ordering::AcqRel);
        if let Some(cancelled) = self.download_cancel.take() {
            cancelled.store(true, Ordering::Release);
        }
        *self
            .verified_installer
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = None;
        *self
            .available_update
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = None;
    }

    fn handle_action(&mut self, action: UiAction) {
        match action {
            UiAction::Start => self.start(),
            UiAction::Stop => self.stop(),
            UiAction::StartAutomaticFromOrb => self.start_automatic_from_orb(),
            UiAction::ReturnToManualFromOrb => self.return_to_manual_from_orb(),
            UiAction::TriggerManualCaptureFromOrb => self.trigger_manual_capture_from_orb(),
            UiAction::SelectCaptureMode(mode) => self.select_capture_mode(mode),
            UiAction::TriggerManualCapture => self.trigger_manual_capture(),
            UiAction::ClearManualDisplay => self.clear_manual_display(),
            UiAction::SelectDisplay(id) => self.select_display(&id),
            UiAction::SetCaptureOrbEnabled(enabled) => {
                self.store
                    .update(|state| state.capture_orb_enabled = enabled);
                DesktopPreferences::new().set_capture_orb_enabled(enabled);
            }
            UiAction::SetMainWindowAlwaysOnTop(enabled) => {
                self.store
                    .update(|state| state.main_window_always_on_top = enabled);
                DesktopPreferences::new().set_main_window_always_on_top(enabled);
                if let Some(window) = win32::find_visible_window(CONTROL_WINDOW_TITLE, None, false)
                {
                    win32::set_always_on_top(window.hwnd, enabled);
                }
            }
            UiAction::CheckForUpdates => self.check_for_updates(),
            UiAction::DownloadUpdate => self.download_update(),
            UiAction::CancelUpdateDownload => self.cancel_update_download(),
            UiAction::DismissUpdate => self.dismiss_update(),
            UiAction::IgnoreUpdate => self.ignore_update(),
            UiAction::InstallUpdate => self.install_update(),
            UiAction::OpenUpdatePreview => self.open_update_preview(),
            UiAction::DismissUpdatePreview => self.dismiss_update_preview(),
            UiAction::Exit => unreachable!(),
        }
    }

    fn check_for_updates(&mut self) {
        if self
            .update_check_running
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .is_err()
        {
            return;
        }
        if let Some(cancelled) = &self.download_cancel {
            cancelled.store(true, Ordering::Release);
        }
        let generation = self.update_generation.fetch_add(1, Ordering::AcqRel) + 1;
        *self
            .available_update
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = None;
        *self
            .verified_installer
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = None;
        self.store
            .update(|state| state.update_status = UpdateStatus::Checking);

        let store = self.store.clone();
        let available_update = Arc::clone(&self.available_update);
        let generation_counter = Arc::clone(&self.update_generation);
        let check_running = Arc::clone(&self.update_check_running);
        let spawn_result = thread::Builder::new()
            .name("cooklens-update-check".to_owned())
            .spawn(move || {
                let result = update::check_for_update();
                let preferences = DesktopPreferences::new();
                match result {
                    Ok(Some(update)) => {
                        if preferences.is_update_version_ignored(&update.version.to_string()) {
                            store_update_status_if_current(
                                &store,
                                &generation_counter,
                                generation,
                                UpdateStatus::Idle,
                            );
                        } else {
                            let status = UpdateStatus::Available {
                                version: update.version.to_string(),
                                source: update.source.to_string(),
                                release_url: update.release_url.clone(),
                                notice: update.notice.clone(),
                            };
                            let mut available_update = available_update
                                .lock()
                                .unwrap_or_else(std::sync::PoisonError::into_inner);
                            if generation_counter.load(Ordering::Acquire) == generation {
                                *available_update = Some(update);
                                store_update_status_if_current(
                                    &store,
                                    &generation_counter,
                                    generation,
                                    status,
                                );
                            }
                        }
                    }
                    Ok(None) => store_update_status_if_current(
                        &store,
                        &generation_counter,
                        generation,
                        UpdateStatus::UpToDate,
                    ),
                    Err(error) => {
                        set_update_check_failure(
                            &store,
                            &generation_counter,
                            generation,
                            error.to_string(),
                        );
                    }
                }
                check_running.store(false, Ordering::Release);
            });
        if let Err(error) = spawn_result {
            self.update_check_running.store(false, Ordering::Release);
            set_update_check_failure(
                &self.store,
                &self.update_generation,
                generation,
                format!("无法启动后台更新检查：{error}"),
            );
        }
    }

    fn download_update(&mut self) {
        if !matches!(
            self.store.snapshot().update_status,
            UpdateStatus::Available { .. }
        ) {
            return;
        }
        let update = self
            .available_update
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone();
        let Some(update) = update else {
            self.store.update(|state| {
                state.update_status = failed_update_status("更新信息已失效，请重新检查".to_owned());
            });
            return;
        };
        let Some(kind) = detect_install_channel() else {
            self.store.update(|state| {
                state.update_status = UpdateStatus::ManualDownload {
                    message: "无法可靠识别当前安装渠道，已停用自动安装。请从正式发布页面手动下载。"
                        .to_owned(),
                    links: update_release_links(),
                };
            });
            return;
        };
        if !update.assets.iter().any(|asset| asset.kind == kind) {
            self.store.update(|state| {
                state.update_status = UpdateStatus::ManualDownload {
                    message: "该版本没有与当前安装渠道匹配的安装包，请手动下载。".to_owned(),
                    links: update_release_links(),
                };
            });
            return;
        }

        let cancelled = Arc::new(AtomicBool::new(false));
        self.download_cancel = Some(Arc::clone(&cancelled));
        let generation = self.update_generation.fetch_add(1, Ordering::AcqRel) + 1;
        let initial_version = update.version.to_string();
        let initial_source = update.source.to_string();
        self.store.update(|state| {
            state.update_status = UpdateStatus::Downloading {
                version: initial_version.clone(),
                source: initial_source.clone(),
                received_bytes: 0,
                total_bytes: None,
            }
        });

        let store = self.store.clone();
        let generation_counter = Arc::clone(&self.update_generation);
        let verified_installer = Arc::clone(&self.verified_installer);
        let update_for_download = update.clone();
        let spawn_result = thread::Builder::new()
            .name("cooklens-update-download".to_owned())
            .spawn(move || {
                let result = update::download_update(
                    &update_for_download,
                    kind,
                    &cancelled,
                    |progress: DownloadProgress| {
                        if cancelled.load(Ordering::Acquire) {
                            return;
                        }
                        let version = update_for_download.version.to_string();
                        let source = progress.source.to_string();
                        store_update_status_if_current(
                            &store,
                            &generation_counter,
                            generation,
                            UpdateStatus::Downloading {
                                version,
                                source,
                                received_bytes: progress.received_bytes,
                                total_bytes: progress.total_bytes,
                            },
                        );
                    },
                );
                if generation_counter.load(Ordering::Acquire) != generation {
                    return;
                }
                match result {
                    Ok(installer) => {
                        let version = installer.version.to_string();
                        let source = installer.source.to_string();
                        if cancelled.load(Ordering::Acquire) {
                            store_update_status_if_current(
                                &store,
                                &generation_counter,
                                generation,
                                UpdateStatus::Available {
                                    version: update_for_download.version.to_string(),
                                    source: update_for_download.source.to_string(),
                                    release_url: update_for_download.release_url.clone(),
                                    notice: Some("下载已取消，可重新尝试".to_owned()),
                                },
                            );
                            return;
                        }
                        let mut verified_installer = verified_installer
                            .lock()
                            .unwrap_or_else(std::sync::PoisonError::into_inner);
                        if generation_counter.load(Ordering::Acquire) == generation {
                            *verified_installer = Some(installer);
                            store_update_status_if_current(
                                &store,
                                &generation_counter,
                                generation,
                                UpdateStatus::ReadyToInstall { version, source },
                            );
                        }
                    }
                    Err(update::UpdateDownloadError::Cancelled) => {
                        store_update_status_if_current(
                            &store,
                            &generation_counter,
                            generation,
                            UpdateStatus::Available {
                                version: update_for_download.version.to_string(),
                                source: update_for_download.source.to_string(),
                                release_url: update_for_download.release_url.clone(),
                                notice: Some("下载已取消，可重新尝试".to_owned()),
                            },
                        );
                    }
                    Err(error) => store_update_status_if_current(
                        &store,
                        &generation_counter,
                        generation,
                        failed_update_status(error.to_string()),
                    ),
                }
            });
        if let Err(error) = spawn_result {
            self.download_cancel = None;
            self.store.update(|state| {
                state.update_status =
                    failed_update_status(format!("无法启动后台更新下载：{error}"));
            });
        }
    }

    fn cancel_update_download(&mut self) {
        let status = self.store.snapshot().update_status;
        if let (
            Some(cancelled),
            UpdateStatus::Downloading {
                version, source, ..
            },
        ) = (&self.download_cancel, status)
        {
            cancelled.store(true, Ordering::Release);
            self.store.update(|state| {
                state.update_status = UpdateStatus::Cancelling { version, source };
            });
        }
    }

    fn dismiss_update(&mut self) {
        self.update_generation.fetch_add(1, Ordering::AcqRel);
        if let Some(cancelled) = &self.download_cancel {
            cancelled.store(true, Ordering::Release);
        }
        *self
            .available_update
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = None;
        *self
            .verified_installer
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = None;
        self.store
            .update(|state| state.update_status = UpdateStatus::Idle);
    }

    fn ignore_update(&mut self) {
        if !matches!(
            self.store.snapshot().update_status,
            UpdateStatus::Available { .. }
        ) {
            return;
        }
        let version = self
            .available_update
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref()
            .map(|update| update.version.to_string());
        if let Some(version) = version {
            DesktopPreferences::new().set_ignored_update_version(&version);
            self.dismiss_update();
        }
    }

    fn open_update_preview(&self) {
        self.store.update(|state| {
            state.update_preview_open = true;
            state.update_preview_request_id = state.update_preview_request_id.wrapping_add(1);
        });
    }

    fn dismiss_update_preview(&self) {
        self.store.update(|state| state.update_preview_open = false);
    }

    fn install_update(&mut self) {
        if !matches!(
            self.store.snapshot().update_status,
            UpdateStatus::ReadyToInstall { .. }
        ) {
            return;
        }
        let installer = self
            .verified_installer
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .take();
        let Some(installer) = installer else {
            self.store.update(|state| {
                state.update_status =
                    failed_update_status("没有已验证的更新安装包可供启动".to_owned());
            });
            return;
        };

        debug(format!(
            "用户确认安装 CookLens {} 更新（{}）",
            installer.version, installer.source
        ));
        let kind = installer.kind;
        let path = match installer.persist_for_install() {
            Ok(path) => path,
            Err(error) => {
                self.store.update(|state| {
                    state.update_status =
                        failed_update_status(format!("无法准备已验证的安装程序：{error}"));
                });
                return;
            }
        };
        if let Err(error) =
            launch_installer_after_confirmation(path, kind, &WindowsInstallerLauncher, || {
                win32::close_window_by_title(CONTROL_WINDOW_TITLE)
            })
        {
            debug(format!("启动更新安装程序失败：{error}"));
            self.store.update(|state| {
                state.update_status =
                    failed_update_status(format!("启动更新安装程序失败：{error}"));
            });
        }
    }

    fn start(&mut self) {
        if self.running {
            return;
        }
        self.store.update(|state| {
            state.starting = true;
            state.error = None;
        });
        if let Err(error) = self.start_runtime() {
            self.store.update(|state| {
                state.starting = false;
                state.running = false;
                state.error = Some(format!("启动失败：{error}"));
            });
            set_display(&self.store, DisplayState::Hidden);
            debug(format!("启动失败：{error}"));
        }
    }

    fn start_runtime(&mut self) -> Result<(), String> {
        self.ensure_runtime()?;

        let runtime = self.runtime.as_ref().expect("runtime was initialized");
        self.capture_generation += 1;
        let mode = self.store.snapshot().mode;
        runtime
            .capture_control
            .configure_capture(mode, self.capture_generation, true);

        if self.source.is_none() {
            self.source = Some(GameWindowSource::new(
                runtime.spec.game_window_title.clone(),
                runtime.spec.sample_interval_ms,
            ));
        }
        let source = self.source.as_mut().expect("source was initialized");
        source.set_display_bounds(selected_bounds(&self.store.snapshot()));
        source.set_capture_mode(mode, self.capture_generation);

        let engine = Arc::clone(&runtime.engine);
        let store = self.store.clone();
        source.start(Arc::new(move |event| {
            let display = lock_engine(&engine).process_event(event);
            set_display(&store, display);
        }))?;

        if self.follower.is_none() {
            self.follower = Some(start_overlay_follower(
                runtime.spec.clone(),
                self.store.clone(),
            ));
        }
        self.running = true;
        self.store.update(|state| {
            state.starting = false;
            state.running = true;
        });
        set_display(&self.store, DisplayState::Hidden);
        Ok(())
    }

    fn ensure_runtime(&mut self) -> Result<(), String> {
        if self.runtime.is_none() {
            debug(format!(
                "开始识别；目标显示器：{}",
                self.store
                    .snapshot()
                    .selected_display()
                    .map(|display| display.label.as_str())
                    .unwrap_or("未找到显示器"),
            ));
            let on_debug: Arc<dyn Fn(String) + Send + Sync> = Arc::new(debug);
            let RuntimeBundle { spec, engine, .. } = create_runtime(Some(on_debug))?;
            let capture_control = engine.capture_control();
            self.runtime = Some(ControllerRuntime {
                spec,
                engine: Arc::new(Mutex::new(engine)),
                capture_control,
            });
        }
        Ok(())
    }

    fn stop(&mut self) {
        if self.running {
            debug("停止识别".to_owned());
        }
        self.capture_generation += 1;
        if let Some(runtime) = &self.runtime {
            runtime.capture_control.configure_capture(
                self.store.snapshot().mode,
                self.capture_generation,
                true,
            );
            lock_engine(&runtime.engine).stop();
        }
        if let Some(source) = &mut self.source {
            source.set_capture_mode(self.store.snapshot().mode, self.capture_generation);
            source.stop();
        }
        if let Some(follower) = self.follower.take() {
            follower.stop();
        }
        self.running = false;
        self.store.update(|state| {
            state.starting = false;
            state.running = false;
        });
        set_display(&self.store, DisplayState::Hidden);
    }

    fn select_capture_mode(&mut self, mode: CaptureMode) {
        let current = self.store.snapshot().mode;
        if current == mode {
            return;
        }
        if mode == CaptureMode::Automatic && self.running {
            self.stop();
        }
        self.configure_capture_mode(mode);
        if mode == CaptureMode::Manual && !self.running {
            self.start();
        }
    }

    fn start_automatic_from_orb(&mut self) {
        if self.store.snapshot().mode != CaptureMode::Automatic {
            if self.running {
                self.configure_capture_mode(CaptureMode::Automatic);
            } else {
                self.store
                    .update(|state| state.mode = CaptureMode::Automatic);
                set_display(&self.store, DisplayState::Hidden);
            }
        }
        if !self.running {
            self.start();
        }
    }

    fn return_to_manual_from_orb(&mut self) {
        if self.store.snapshot().mode != CaptureMode::Manual {
            self.configure_capture_mode(CaptureMode::Manual);
        }
    }

    fn configure_capture_mode(&mut self, mode: CaptureMode) {
        self.capture_generation += 1;
        if let Some(runtime) = &self.runtime {
            runtime
                .capture_control
                .configure_capture(mode, self.capture_generation, true);
        }
        if let Some(source) = &self.source {
            source.set_capture_mode(mode, self.capture_generation);
        }
        self.store.update(|state| {
            state.mode = mode;
        });
        set_display(&self.store, DisplayState::Hidden);
        if !self.running {
            if let Some(follower) = self.follower.take() {
                follower.stop();
            }
        }
    }

    fn trigger_manual_capture(&mut self) {
        let state = self.store.snapshot();
        if should_capture_manual_frame_while_idle(state.mode, self.running, state.starting) {
            self.trigger_manual_frame_while_idle(state);
            return;
        }
        if !self.running || state.mode != CaptureMode::Manual {
            return;
        }
        self.capture_generation += 1;
        if let Some(runtime) = &self.runtime {
            runtime.capture_control.configure_capture(
                CaptureMode::Manual,
                self.capture_generation,
                false,
            );
        }
        if let Some(source) = &self.source {
            source.set_capture_mode(CaptureMode::Manual, self.capture_generation);
            source.request_capture(self.capture_generation);
        }
    }

    fn trigger_manual_capture_from_orb(&mut self) {
        if self.switch_to_manual_from_orb() {
            self.start();
        }
        self.trigger_manual_capture();
    }

    fn switch_to_manual_from_orb(&mut self) -> bool {
        let state = self.store.snapshot();
        if !should_capture_manual_frame_while_idle(state.mode, self.running, state.starting) {
            return false;
        }
        self.configure_capture_mode(CaptureMode::Manual);
        true
    }

    fn trigger_manual_frame_while_idle(&mut self, state: cooklens_ui::UiSnapshot) {
        if let Err(error) = self.ensure_runtime() {
            self.store
                .update(|state| state.error = Some(format!("识别失败：{error}")));
            debug(format!("单帧识别失败：{error}"));
            return;
        }

        self.capture_generation += 1;
        let generation = self.capture_generation;
        let (capture_control, engine, game_title, spec) = {
            let runtime = self.runtime.as_ref().expect("runtime was initialized");
            (
                runtime.capture_control.clone(),
                Arc::clone(&runtime.engine),
                runtime.spec.game_window_title.clone(),
                runtime.spec.clone(),
            )
        };
        capture_control.configure_capture(CaptureMode::Manual, generation, false);

        let frame = win32::find_visible_window(&game_title, selected_bounds(&state), true)
            .and_then(|window| match win32::capture_rect(window.client_rect) {
                Ok(frame) => Some(frame),
                Err(error) => {
                    debug(format!("GDI 截屏失败：{error}"));
                    None
                }
            });
        let display = lock_engine(&engine).process_event(FrameEvent {
            frame,
            mode: CaptureMode::Manual,
            generation,
        });

        self.capture_generation += 1;
        capture_control.configure_capture(CaptureMode::Automatic, self.capture_generation, false);
        if matches!(&display, DisplayState::Show { .. }) && self.follower.is_none() {
            self.follower = Some(start_overlay_follower(spec, self.store.clone()));
        }
        set_display(&self.store, display);
    }

    fn clear_manual_display(&mut self) {
        let state = self.store.snapshot();
        if state.mode == CaptureMode::Automatic && state.running {
            return;
        }
        self.capture_generation += 1;
        if let Some(runtime) = &self.runtime {
            runtime
                .capture_control
                .configure_capture(state.mode, self.capture_generation, true);
        }
        if let Some(source) = &self.source {
            source.set_capture_mode(state.mode, self.capture_generation);
        }
        set_display(&self.store, DisplayState::Hidden);
        if !state.running {
            if let Some(follower) = self.follower.take() {
                follower.stop();
            }
        }
    }

    fn select_display(&mut self, id: &str) {
        let selected = self
            .store
            .snapshot()
            .available_displays
            .into_iter()
            .find(|display| display.id == id);
        if let Some(selected) = selected {
            let current = self.store.snapshot().selected_display_id;
            if current != selected.id {
                debug(format!("识别显示器已切换为：{}", selected.label));
                self.store
                    .update(|state| state.selected_display_id = selected.id);
                if let Some(source) = &self.source {
                    source.set_display_bounds(selected_bounds(&self.store.snapshot()));
                }
            }
        }
    }

    fn close_child_windows(&self) {
        win32::close_window_by_title(OVERLAY_TITLE);
        win32::close_window_by_title(CAPTURE_ORB_TITLE);
    }
}

fn update_release_links() -> UpdateReleaseLinks {
    UpdateReleaseLinks {
        github: update::release_page_url().unwrap_or_default(),
    }
}

fn failed_update_status(message: String) -> UpdateStatus {
    UpdateStatus::Failed {
        message,
        links: update_release_links(),
    }
}

fn set_update_check_failure(
    store: &AppStore,
    generation_counter: &AtomicU64,
    generation: u64,
    message: String,
) {
    eprintln!("[CookLens] 更新检查失败：{message}");
    store_update_status_if_current(store, generation_counter, generation, UpdateStatus::Idle);
}

fn store_update_status_if_current(
    store: &AppStore,
    generation_counter: &AtomicU64,
    generation: u64,
    status: UpdateStatus,
) {
    store.update(|snapshot| {
        if generation_counter.load(Ordering::Acquire) == generation {
            snapshot.update_status = status;
        }
    });
}

trait InstallerLauncher {
    fn launch(&self, path: &Path, kind: InstallerKind) -> Result<(), String>;
}

struct WindowsInstallerLauncher;

impl InstallerLauncher for WindowsInstallerLauncher {
    fn launch(&self, path: &Path, kind: InstallerKind) -> Result<(), String> {
        let mut command = match kind {
            InstallerKind::Msi => {
                let mut command = Command::new("msiexec.exe");
                command.arg("/i").arg(path);
                command
            }
            InstallerKind::Nsis => Command::new(path),
        };
        let mut installer = command
            .spawn()
            .map_err(|error| format!("无法启动安装程序：{error}"))?;
        let cleanup_path = path.to_path_buf();
        if let Err(error) = thread::Builder::new()
            .name("cooklens-installer-waiter".to_owned())
            .spawn(move || {
                let _ = installer.wait();
                if let Err(error) = std::fs::remove_file(cleanup_path) {
                    eprintln!("[CookLens] 无法删除临时安装程序：{error}");
                }
            })
        {
            eprintln!("[CookLens] 无法启动安装程序清理线程，暂时保留安装文件：{error}");
        }
        Ok(())
    }
}

fn launch_installer_after_confirmation(
    path: PathBuf,
    kind: InstallerKind,
    launcher: &dyn InstallerLauncher,
    close_application: impl FnOnce(),
) -> Result<(), String> {
    if let Err(error) = launcher.launch(&path, kind) {
        let _ = std::fs::remove_file(path);
        return Err(error);
    }
    close_application();
    Ok(())
}

const UNINSTALL_REGISTRY_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall";

fn detect_install_channel() -> Option<InstallerKind> {
    let executable = std::env::current_exe().ok()?;
    let mut detected = None;
    let mut ambiguous = false;
    for hive in [HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE] {
        let root = RegKey::predef(hive);
        for view in [KEY_WOW64_64KEY, KEY_WOW64_32KEY] {
            let Ok(entries) = root.open_subkey_with_flags(UNINSTALL_REGISTRY_KEY, KEY_READ | view)
            else {
                continue;
            };
            for entry_name in entries.enum_keys().flatten() {
                let Ok(entry) = entries.open_subkey_with_flags(entry_name, KEY_READ) else {
                    continue;
                };
                let display_name = entry
                    .get_value::<String, _>("DisplayName")
                    .unwrap_or_default();
                if !display_name.to_ascii_lowercase().contains("cooklens") {
                    continue;
                }
                let install_location = entry.get_value::<String, _>("InstallLocation").ok();
                let display_icon = entry.get_value::<String, _>("DisplayIcon").ok();
                let windows_installer =
                    entry.get_value::<u32, _>("WindowsInstaller").ok() == Some(1);
                let publisher = entry.get_value::<String, _>("Publisher").ok();
                let msi_identity_matches = windows_installer
                    && display_name.trim().eq_ignore_ascii_case("CookLens")
                    && publisher
                        .as_deref()
                        .is_some_and(|value| value.trim().eq_ignore_ascii_case("CookLens"));
                if !registry_entry_matches(
                    &executable,
                    install_location.as_deref(),
                    display_icon.as_deref(),
                ) && !msi_identity_matches
                {
                    continue;
                }

                let uninstall_string = entry.get_value::<String, _>("UninstallString").ok();
                let Some(kind) = classify_install_channel(
                    &executable,
                    install_location.as_deref(),
                    display_icon.as_deref(),
                    windows_installer,
                    uninstall_string.as_deref(),
                    msi_identity_matches,
                ) else {
                    ambiguous = true;
                    continue;
                };
                if detected.is_some_and(|existing| existing != kind) {
                    ambiguous = true;
                } else {
                    detected = Some(kind);
                }
            }
        }
    }
    (!ambiguous).then_some(detected).flatten()
}

fn classify_install_channel(
    executable: &Path,
    install_location: Option<&str>,
    display_icon: Option<&str>,
    windows_installer: bool,
    uninstall_string: Option<&str>,
    msi_identity_matches: bool,
) -> Option<InstallerKind> {
    if windows_installer {
        return (registry_entry_matches(executable, install_location, display_icon)
            || msi_identity_matches)
            .then_some(InstallerKind::Msi);
    }
    if !registry_entry_matches(executable, install_location, display_icon) {
        return None;
    }

    let uninstall_path = uninstall_string
        .and_then(command_executable)
        .map(Path::new)?;
    let executable_directory = executable.parent()?;
    let uninstall_name = uninstall_path
        .file_name()?
        .to_string_lossy()
        .to_ascii_lowercase();
    (same_windows_path(uninstall_path.parent()?, executable_directory)
        && (uninstall_name.starts_with("unins") || uninstall_name.contains("uninstall")))
    .then_some(InstallerKind::Nsis)
}

fn registry_entry_matches(
    executable: &Path,
    install_location: Option<&str>,
    display_icon: Option<&str>,
) -> bool {
    let same_install_directory = install_location
        .map(|location| Path::new(location.trim_matches('"')))
        .zip(executable.parent())
        .is_some_and(|(location, parent)| same_windows_path(location, parent));
    let same_display_icon = display_icon
        .and_then(display_icon_executable)
        .map(Path::new)
        .is_some_and(|icon| same_windows_path(icon, executable));
    same_install_directory || same_display_icon
}

fn display_icon_executable(value: &str) -> Option<&str> {
    let value = value.trim();
    if let Some(quoted) = value.strip_prefix('"') {
        return quoted.split_once('"').map(|(path, _)| path);
    }
    Some(value.split(',').next()?.trim())
}

fn command_executable(command: &str) -> Option<&str> {
    let command = command.trim();
    if let Some(quoted) = command.strip_prefix('"') {
        quoted.split_once('"').map(|(path, _)| path)
    } else {
        command.split_whitespace().next()
    }
}

fn same_windows_path(left: &Path, right: &Path) -> bool {
    let left = left
        .to_string_lossy()
        .replace('/', "\\")
        .trim_end_matches('\\')
        .to_owned();
    let right = right
        .to_string_lossy()
        .replace('/', "\\")
        .trim_end_matches('\\')
        .to_owned();
    left.eq_ignore_ascii_case(&right)
}

fn start_overlay_follower(spec: OverlaySpec, store: AppStore) -> FollowTask {
    let stopped = Arc::new(AtomicBool::new(false));
    let should_stop = Arc::clone(&stopped);
    let thread = thread::Builder::new()
        .name("cooklens-overlay-follower".to_owned())
        .spawn(move || {
            let mapper = RoiMapper::new(&spec);
            let mut styled_overlay = None;
            let mut styled_orb = None;
            while !should_stop.load(Ordering::Acquire) {
                let state = store.snapshot();
                let display_bounds = selected_bounds(&state);
                let overlay = win32::find_visible_window(OVERLAY_TITLE, None, false);
                let orb = win32::find_visible_window(CAPTURE_ORB_TITLE, None, false);
                if let Some(orb) = orb {
                    if styled_orb != Some(orb.hwnd) {
                        win32::style_interactive_tool_window(orb.hwnd);
                        if let Err(error) = win32::set_rounded_corners(orb.hwnd) {
                            debug(format!("无法为悬浮球启用原生圆角：0x{:08X}", error as u32));
                        }
                        styled_orb = Some(orb.hwnd);
                    }
                }
                let game = display_bounds
                    .and_then(|bounds| {
                        win32::find_visible_window(
                            spec.game_window_title.as_str(),
                            Some(bounds),
                            true,
                        )
                    })
                    .and_then(|window| win32::client_rect_on_screen(window.hwnd));
                if let (Some(overlay), Some(game)) = (overlay, game) {
                    if styled_overlay != Some(overlay.hwnd) {
                        win32::style_overlay(overlay.hwnd);
                        if let Err(error) = win32::set_rounded_corners(overlay.hwnd) {
                            debug(format!("无法为覆盖层启用原生圆角：0x{:08X}", error as u32));
                        }
                        styled_overlay = Some(overlay.hwnd);
                    }
                    let anchor = mapper.map(
                        game.width as usize,
                        game.height as usize,
                        spec.overlay_anchor,
                    );
                    win32::move_topmost(overlay.hwnd, game.x + anchor.x, game.y + anchor.y);
                }
                thread::sleep(Duration::from_millis(200));
            }
        })
        .expect("failed to create CookLens overlay follower thread");
    FollowTask { stopped, thread }
}

fn selected_bounds(state: &cooklens_ui::UiSnapshot) -> Option<ScreenRect> {
    state.selected_display().map(|display| ScreenRect {
        x: display.x,
        y: display.y,
        width: display.width,
        height: display.height,
    })
}

fn should_capture_manual_frame_while_idle(
    mode: CaptureMode,
    running: bool,
    starting: bool,
) -> bool {
    mode == CaptureMode::Automatic && !running && !starting
}

fn lock_engine(engine: &Arc<Mutex<OverlayEngine>>) -> std::sync::MutexGuard<'_, OverlayEngine> {
    engine
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

fn debug(message: String) {
    println!("[CookLens] {message}");
}

fn set_display(store: &AppStore, display: DisplayState) {
    let mut changed = false;
    let next = display.clone();
    store.update(|state| {
        changed = state.display != next;
        state.display = next;
    });
    if changed {
        let description = match display {
            DisplayState::Hidden => "隐藏".to_owned(),
            DisplayState::Show {
                dish_name, status, ..
            } => format!(
                "显示菜名：{dish_name}（{}）",
                match status {
                    ButtonStatus::Explore => "EXPLORE",
                    ButtonStatus::Cook => "COOK",
                    ButtonStatus::Insufficient => "INSUFFICIENT",
                },
            ),
        };
        debug(format!("覆盖层状态：{description}"));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct TestInstallerLauncher {
        fail: bool,
    }

    impl InstallerLauncher for TestInstallerLauncher {
        fn launch(&self, _path: &Path, _kind: InstallerKind) -> Result<(), String> {
            if self.fail {
                Err("test launch failure".to_owned())
            } else {
                Ok(())
            }
        }
    }

    fn persisted_test_file() -> PathBuf {
        let file = tempfile::NamedTempFile::new().unwrap();
        let (file, path) = file.keep().unwrap();
        drop(file);
        path
    }

    #[test]
    fn orb_mode_transitions_preserve_running_state_and_clear_old_display() {
        let (store, receiver) = cooklens_ui::AppStore::channel(Vec::new());
        store.update(|state| {
            state.running = true;
            state.display = DisplayState::Show {
                dish_name: "测试菜谱".to_owned(),
                status: ButtonStatus::Explore,
                dish_matched: true,
                ocr_recognized: true,
                recipes: Vec::new(),
            };
        });
        let mut controller = DesktopController::new(receiver, store.clone());
        controller.running = true;

        controller.handle_action(UiAction::StartAutomaticFromOrb);

        let automatic = store.snapshot();
        assert_eq!(automatic.mode, CaptureMode::Automatic);
        assert!(automatic.running);
        assert_eq!(automatic.display, DisplayState::Hidden);
        assert_eq!(controller.capture_generation, 1);

        controller.handle_action(UiAction::ReturnToManualFromOrb);

        let manual = store.snapshot();
        assert_eq!(manual.mode, CaptureMode::Manual);
        assert!(manual.running);
        assert_eq!(manual.display, DisplayState::Hidden);
        assert_eq!(controller.capture_generation, 2);

        controller.handle_action(UiAction::ReturnToManualFromOrb);
        assert_eq!(controller.capture_generation, 2);
    }

    #[test]
    fn manual_capture_is_available_in_automatic_standby_only() {
        assert!(should_capture_manual_frame_while_idle(
            CaptureMode::Automatic,
            false,
            false,
        ));
        assert!(!should_capture_manual_frame_while_idle(
            CaptureMode::Automatic,
            true,
            false,
        ));
        assert!(!should_capture_manual_frame_while_idle(
            CaptureMode::Automatic,
            false,
            true,
        ));
        assert!(!should_capture_manual_frame_while_idle(
            CaptureMode::Manual,
            false,
            false,
        ));
    }

    #[test]
    fn orb_manual_capture_switches_automatic_standby_to_manual() {
        let (store, receiver) = cooklens_ui::AppStore::channel(Vec::new());
        store.update(|state| {
            state.mode = CaptureMode::Automatic;
            state.display = DisplayState::Show {
                dish_name: "测试菜谱".to_owned(),
                status: ButtonStatus::Explore,
                dish_matched: true,
                ocr_recognized: true,
                recipes: Vec::new(),
            };
        });
        let mut controller = DesktopController::new(receiver, store.clone());

        assert!(controller.switch_to_manual_from_orb());

        let state = store.snapshot();
        assert_eq!(state.mode, CaptureMode::Manual);
        assert!(!state.running);
        assert_eq!(state.display, DisplayState::Hidden);
        assert_eq!(controller.capture_generation, 1);
        assert!(!controller.switch_to_manual_from_orb());
        assert_eq!(controller.capture_generation, 1);
    }

    #[test]
    fn orb_manual_capture_starts_manual_capture_after_switching_modes() {
        let (store, receiver) = cooklens_ui::AppStore::channel(Vec::new());
        store.update(|state| state.mode = CaptureMode::Automatic);
        let mut controller = DesktopController::new(receiver, store.clone());

        controller.handle_action(UiAction::TriggerManualCaptureFromOrb);

        let state = store.snapshot();
        assert_eq!(state.mode, CaptureMode::Manual);
        assert!(state.running);
        assert_eq!(controller.capture_generation, 3);

        controller.stop();
    }

    #[test]
    fn installer_channel_detection_requires_matching_install_metadata_or_msi_identity() {
        let executable = Path::new(r"C:\Program Files\CookLens\CookLens.exe");
        assert_eq!(
            classify_install_channel(
                executable,
                Some(r"C:\Program Files\CookLens"),
                None,
                true,
                None,
                false,
            ),
            Some(InstallerKind::Msi)
        );
        assert_eq!(
            classify_install_channel(
                executable,
                Some(r"C:\Program Files\CookLens"),
                None,
                false,
                Some(r#""C:\Program Files\CookLens\unins000.exe" /S"#),
                false,
            ),
            Some(InstallerKind::Nsis)
        );
        assert_eq!(
            classify_install_channel(
                executable,
                None,
                None,
                true,
                Some(r"MsiExec.exe /X{EA05FDCC-157C-4937-9974-4A4D7AFB7D35}"),
                true,
            ),
            Some(InstallerKind::Msi)
        );
        assert_eq!(
            classify_install_channel(
                executable,
                None,
                None,
                true,
                Some(r"MsiExec.exe /X{EA05FDCC-157C-4937-9974-4A4D7AFB7D35}"),
                false,
            ),
            None
        );
        assert_eq!(
            classify_install_channel(executable, None, None, false, None, false),
            None
        );
        assert_eq!(
            classify_install_channel(
                executable,
                Some(r"C:\Program Files\OtherApp"),
                None,
                true,
                None,
                false,
            ),
            None
        );
    }

    #[test]
    fn application_closes_only_after_installer_process_starts() {
        let path = persisted_test_file();
        let mut closed = false;
        assert!(launch_installer_after_confirmation(
            path.clone(),
            InstallerKind::Msi,
            &TestInstallerLauncher { fail: false },
            || closed = true,
        )
        .is_ok());
        assert!(closed);
        assert!(path.exists());
        std::fs::remove_file(path).unwrap();

        let path = persisted_test_file();
        let mut closed = false;
        assert!(launch_installer_after_confirmation(
            path.clone(),
            InstallerKind::Nsis,
            &TestInstallerLauncher { fail: true },
            || closed = true,
        )
        .is_err());
        assert!(!closed);
        assert!(!path.exists());
    }

    #[test]
    fn stale_update_worker_cannot_overwrite_a_dismissed_status() {
        let (store, _) = cooklens_ui::AppStore::channel(Vec::new());
        let generation = AtomicU64::new(2);

        store_update_status_if_current(
            &store,
            &generation,
            1,
            UpdateStatus::Available {
                version: "0.2.0".to_owned(),
                source: "GitHub".to_owned(),
                release_url: "https://github.com/releases".to_owned(),
                notice: None,
            },
        );

        assert_eq!(store.snapshot().update_status, UpdateStatus::Idle);
        store_update_status_if_current(&store, &generation, 2, UpdateStatus::UpToDate);
        assert_eq!(store.snapshot().update_status, UpdateStatus::UpToDate);
    }

    #[test]
    fn update_check_failure_is_logged_without_showing_an_update_window() {
        let mut initial_state = cooklens_ui::UiSnapshot::new(Vec::new());
        initial_state.update_status = UpdateStatus::Checking;
        let (store, _) = AppStore::channel_with_snapshot(initial_state);
        let generation = AtomicU64::new(1);

        set_update_check_failure(&store, &generation, 1, "invalid update source".to_owned());

        let status = store.snapshot().update_status;
        assert_eq!(status, UpdateStatus::Idle);
        assert!(!status.should_show_update_window());
    }

    #[test]
    fn opening_update_preview_does_not_change_real_update_status() {
        let mut initial_state = cooklens_ui::UiSnapshot::new(Vec::new());
        initial_state.update_status = UpdateStatus::Available {
            version: "0.2.0".to_owned(),
            source: "GitHub".to_owned(),
            release_url: "https://github.com/releases".to_owned(),
            notice: Some("real release".to_owned()),
        };
        let expected_update_status = initial_state.update_status.clone();
        let (store, receiver) = AppStore::channel_with_snapshot(initial_state);
        let mut controller = DesktopController::new(receiver, store.clone());

        controller.handle_action(UiAction::OpenUpdatePreview);
        let opened = store.snapshot();
        assert!(opened.update_preview_open);
        assert_eq!(opened.update_preview_request_id, 1);
        assert_eq!(opened.update_status, expected_update_status);

        controller.handle_action(UiAction::DismissUpdatePreview);
        let dismissed = store.snapshot();
        assert!(!dismissed.update_preview_open);
        assert_eq!(dismissed.update_preview_request_id, 1);
        assert_eq!(dismissed.update_status, expected_update_status);
    }

    #[test]
    fn install_action_is_ignored_before_the_update_is_ready() {
        let (store, receiver) = cooklens_ui::AppStore::channel(Vec::new());
        let mut controller = DesktopController::new(receiver, store.clone());

        controller.handle_action(UiAction::InstallUpdate);

        assert_eq!(store.snapshot().update_status, UpdateStatus::Idle);
    }

    #[test]
    fn controller_shutdown_cancels_download_and_invalidates_its_result() {
        let (store, receiver) = cooklens_ui::AppStore::channel(Vec::new());
        let mut controller = DesktopController::new(receiver, store);
        let cancelled = Arc::new(AtomicBool::new(false));
        controller.download_cancel = Some(Arc::clone(&cancelled));

        controller.cancel_update_work();

        assert!(cancelled.load(Ordering::Acquire));
        assert_eq!(controller.update_generation.load(Ordering::Acquire), 1);
        assert!(controller.download_cancel.is_none());
    }
}
