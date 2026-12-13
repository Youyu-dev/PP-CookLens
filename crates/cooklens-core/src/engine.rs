use std::sync::{Arc, RwLock};

use crate::{DisplayState, DisplayStateMachine, Observation, RecognitionPipeline, RgbaFrame};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CaptureMode {
    Automatic,
    Manual,
}

#[derive(Clone, Debug)]
pub struct FrameEvent {
    pub frame: Option<RgbaFrame>,
    pub mode: CaptureMode,
    pub generation: u64,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct CaptureConfiguration {
    mode: CaptureMode,
    generation: u64,
    display_clear_generation: u64,
}

pub struct OverlayEngine {
    pipeline: RecognitionPipeline,
    machine: DisplayStateMachine,
    capture_control: CaptureControl,
    applied_configuration: CaptureConfiguration,
    on_debug: Option<Arc<dyn Fn(String) + Send + Sync>>,
}

#[derive(Clone)]
pub struct CaptureControl {
    state: Arc<RwLock<CaptureState>>,
}

struct CaptureState {
    configuration: CaptureConfiguration,
    display: DisplayState,
}

impl CaptureControl {
    fn new() -> Self {
        Self {
            state: Arc::new(RwLock::new(CaptureState {
                configuration: CaptureConfiguration {
                    mode: CaptureMode::Automatic,
                    generation: 0,
                    display_clear_generation: 0,
                },
                display: DisplayState::Hidden,
            })),
        }
    }

    pub fn configure_capture(&self, mode: CaptureMode, generation: u64, clear_display: bool) {
        let mut state = self
            .state
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        state.configuration = CaptureConfiguration {
            mode,
            generation,
            display_clear_generation: state.configuration.display_clear_generation
                + u64::from(clear_display),
        };
        if clear_display {
            state.display = DisplayState::Hidden;
        }
    }

    pub fn display(&self) -> DisplayState {
        self.state
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .display
            .clone()
    }

    fn configuration(&self) -> CaptureConfiguration {
        self.state
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .configuration
    }

    fn publish_if_current(
        &self,
        processed_configuration: CaptureConfiguration,
        previous_display: DisplayState,
        next_display: DisplayState,
    ) -> DisplayState {
        let mut state = self
            .state
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if state.configuration != processed_configuration {
            state.display = if state.configuration.display_clear_generation
                != processed_configuration.display_clear_generation
            {
                DisplayState::Hidden
            } else {
                previous_display
            };
        } else {
            state.display = next_display;
        }
        state.display.clone()
    }

    fn set_hidden(&self) {
        self.state
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .display = DisplayState::Hidden;
    }
}

impl OverlayEngine {
    pub fn new(
        pipeline: RecognitionPipeline,
        machine: DisplayStateMachine,
        on_debug: Option<Arc<dyn Fn(String) + Send + Sync>>,
    ) -> Self {
        let capture_control = CaptureControl::new();
        let configuration = capture_control.configuration();
        Self {
            pipeline,
            machine,
            capture_control,
            applied_configuration: configuration,
            on_debug,
        }
    }

    pub fn configure_capture(&mut self, mode: CaptureMode, generation: u64, clear_display: bool) {
        self.capture_control
            .configure_capture(mode, generation, clear_display);
    }

    pub fn capture_control(&self) -> CaptureControl {
        self.capture_control.clone()
    }

    pub fn observe_frame(
        &mut self,
        frame: &RgbaFrame,
        force_title_ocr: bool,
    ) -> Result<Observation, String> {
        self.pipeline.observe(frame, force_title_ocr)
    }

    pub fn display(&self) -> DisplayState {
        self.capture_control.display()
    }

    pub fn process_event(&mut self, event: FrameEvent) -> DisplayState {
        let configuration = self.capture_control.configuration();
        if event.mode != configuration.mode || event.generation != configuration.generation {
            return self.capture_control.display();
        }
        if self.applied_configuration != configuration {
            self.machine.reset();
            self.applied_configuration = configuration;
        }
        let previous_display = self.capture_control.display();
        let next = match event.frame {
            None => {
                self.machine.reset();
                Some(DisplayState::Hidden)
            }
            Some(frame) => match self
                .pipeline
                .observe(&frame, event.mode == CaptureMode::Manual)
            {
                Ok(observation) => Some(match event.mode {
                    CaptureMode::Manual => self.machine.on_manual_observation(observation),
                    CaptureMode::Automatic => self.machine.on_observation(observation),
                }),
                Err(error) => {
                    if let Some(on_debug) = &self.on_debug {
                        on_debug(format!("识别帧处理异常：{error}"));
                    }
                    if event.mode == CaptureMode::Manual {
                        self.machine.reset();
                        Some(DisplayState::Hidden)
                    } else {
                        None
                    }
                }
            },
        };
        if let Some(next) = next {
            self.capture_control
                .publish_if_current(configuration, previous_display, next)
        } else {
            self.capture_control.display()
        }
    }

    pub fn stop(&mut self) {
        self.machine.reset();
        self.capture_control.set_hidden();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shown(dish_name: &str) -> DisplayState {
        DisplayState::Show {
            dish_name: dish_name.to_owned(),
            status: crate::ButtonStatus::Explore,
            dish_matched: true,
            ocr_recognized: true,
            recipes: Vec::new(),
        }
    }

    #[test]
    fn stale_frame_keeps_previous_display_when_only_configuration_changed() {
        let control = CaptureControl::new();
        let previous = shown("旧菜名");
        control.state.write().unwrap().display = previous.clone();
        let processed = control.configuration();
        control.configure_capture(CaptureMode::Manual, 1, false);

        assert_eq!(
            control.publish_if_current(processed, previous.clone(), shown("过期菜名")),
            previous,
        );
    }

    #[test]
    fn stale_frame_cannot_restore_display_after_clear_generation_changes() {
        let control = CaptureControl::new();
        let previous = shown("旧菜名");
        control.state.write().unwrap().display = previous.clone();
        let processed = control.configuration();
        control.configure_capture(CaptureMode::Manual, 1, true);

        assert_eq!(
            control.publish_if_current(processed, previous, shown("过期菜名")),
            DisplayState::Hidden,
        );
    }
}
