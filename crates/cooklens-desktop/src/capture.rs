use std::{
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Condvar, Mutex, RwLock,
    },
    thread::{self, JoinHandle},
    time::Duration,
};

use cooklens_core::{CaptureMode, FrameEvent};

use crate::win32::{self, ScreenRect};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct CaptureConfiguration {
    mode: CaptureMode,
    generation: u64,
    manual_request: bool,
}

struct SharedState {
    configuration: Mutex<CaptureConfiguration>,
    changed: Condvar,
    stopped: AtomicBool,
}

/// A GDI frame source whose worker emits automatic samples or explicitly requested manual frames.
pub struct GameWindowSource {
    game_title: String,
    interval: Duration,
    display_bounds: Arc<RwLock<Option<ScreenRect>>>,
    shared: Arc<SharedState>,
    worker: Option<JoinHandle<()>>,
}

impl GameWindowSource {
    pub fn new(game_title: impl Into<String>, interval_ms: u64) -> Self {
        Self {
            game_title: game_title.into(),
            interval: Duration::from_millis(interval_ms),
            display_bounds: Arc::new(RwLock::new(None)),
            shared: Arc::new(SharedState {
                configuration: Mutex::new(CaptureConfiguration {
                    mode: CaptureMode::Automatic,
                    generation: 0,
                    manual_request: false,
                }),
                changed: Condvar::new(),
                stopped: AtomicBool::new(false),
            }),
            worker: None,
        }
    }

    pub fn set_display_bounds(&self, bounds: Option<ScreenRect>) {
        *self
            .display_bounds
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = bounds;
        self.shared.changed.notify_all();
    }

    pub fn set_capture_mode(&self, mode: CaptureMode, generation: u64) {
        let mut configuration = self
            .shared
            .configuration
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        *configuration = CaptureConfiguration {
            mode,
            generation,
            manual_request: false,
        };
        self.shared.changed.notify_all();
    }

    pub fn request_capture(&self, generation: u64) {
        let mut configuration = self
            .shared
            .configuration
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if configuration.mode == CaptureMode::Manual && configuration.generation == generation {
            configuration.manual_request = true;
            self.shared.changed.notify_all();
        }
    }

    pub fn start(&mut self, on_frame: Arc<dyn Fn(FrameEvent) + Send + Sync>) -> Result<(), String> {
        if self.worker.is_some() {
            return Ok(());
        }
        self.shared.stopped.store(false, Ordering::Release);
        let game_title = self.game_title.clone();
        let interval = self.interval;
        let display_bounds = Arc::clone(&self.display_bounds);
        let shared = Arc::clone(&self.shared);
        self.worker = Some(
            thread::Builder::new()
                .name("cooklens-game-capture".to_owned())
                .spawn(move || capture_loop(game_title, interval, display_bounds, shared, on_frame))
                .map_err(|error| format!("无法启动游戏窗口采集线程：{error}"))?,
        );
        Ok(())
    }

    pub fn stop(&mut self) {
        self.shared.stopped.store(true, Ordering::Release);
        self.shared.changed.notify_all();
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

impl Drop for GameWindowSource {
    fn drop(&mut self) {
        self.stop();
    }
}

fn capture_loop(
    game_title: String,
    interval: Duration,
    display_bounds: Arc<RwLock<Option<ScreenRect>>>,
    shared: Arc<SharedState>,
    on_frame: Arc<dyn Fn(FrameEvent) + Send + Sync>,
) {
    let mut last_automatic_configuration = None;
    let mut last_window_found = None;
    while let Some(configuration) =
        wait_for_capture(&shared, interval, last_automatic_configuration)
    {
        let display = *display_bounds
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let window = win32::find_visible_window(&game_title, display, true);
        if Some(window.is_some()) != last_window_found {
            if let Some(window) = window {
                println!(
                    "[CookLens] 已找到游戏窗口，截取区域：{:?}",
                    window.client_rect
                );
            } else {
                println!("[CookLens] 所选显示器上未找到游戏窗口（标题包含：{game_title}）");
            }
            last_window_found = Some(window.is_some());
        }
        let frame = window
            .map(|window| win32::capture_rect(window.client_rect))
            .transpose();
        let frame = match frame {
            Ok(frame) => frame,
            Err(error) => {
                eprintln!("[CookLens] GDI 截屏失败：{error}");
                continue;
            }
        };
        let current = *shared
            .configuration
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if current.mode != configuration.mode || current.generation != configuration.generation {
            continue;
        }
        on_frame(FrameEvent {
            frame,
            mode: configuration.mode,
            generation: configuration.generation,
        });
        if configuration.mode == CaptureMode::Automatic {
            last_automatic_configuration = Some((configuration.mode, configuration.generation));
        }
    }
}

fn wait_for_capture(
    shared: &SharedState,
    interval: Duration,
    last_automatic: Option<(CaptureMode, u64)>,
) -> Option<CaptureConfiguration> {
    let mut configuration = shared
        .configuration
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    loop {
        if shared.stopped.load(Ordering::Acquire) {
            return None;
        }
        match configuration.mode {
            CaptureMode::Automatic => {
                let epoch = (configuration.mode, configuration.generation);
                if last_automatic != Some(epoch) {
                    return Some(*configuration);
                }
                let (next, timeout) = shared
                    .changed
                    .wait_timeout(configuration, interval)
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                configuration = next;
                if timeout.timed_out()
                    && configuration.mode == CaptureMode::Automatic
                    && (configuration.mode, configuration.generation) == epoch
                {
                    return Some(*configuration);
                }
            }
            CaptureMode::Manual => {
                if configuration.manual_request {
                    configuration.manual_request = false;
                    return Some(*configuration);
                }
                configuration = shared
                    .changed
                    .wait(configuration)
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
            }
        }
    }
}
