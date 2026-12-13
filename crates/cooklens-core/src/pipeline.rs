use std::sync::Arc;

use crate::{
    ButtonStatus, Observation, OverlaySpec, PageLayout, PanelGate, RecipeProvider, RgbaFrame,
    RoiMapper, StatusClassifier, TextMarkerDetector, TitleReader,
};

pub struct RecognitionPipeline {
    spec: OverlaySpec,
    mapper: RoiMapper,
    gate: PanelGate,
    status_classifier: StatusClassifier,
    title_reader: TitleReader,
    recipe_provider: Arc<dyn RecipeProvider + Send + Sync>,
    on_debug: Option<Arc<dyn Fn(String) + Send + Sync>>,
    layout_marker_detector: Option<TextMarkerDetector>,
    last_debug_message: Option<String>,
}

impl RecognitionPipeline {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        spec: OverlaySpec,
        gate: PanelGate,
        status_classifier: StatusClassifier,
        title_reader: TitleReader,
        recipe_provider: Arc<dyn RecipeProvider + Send + Sync>,
        on_debug: Option<Arc<dyn Fn(String) + Send + Sync>>,
        layout_marker_detector: Option<TextMarkerDetector>,
    ) -> Self {
        let mapper = RoiMapper::new(&spec);
        Self {
            spec,
            mapper,
            gate,
            status_classifier,
            title_reader,
            recipe_provider,
            on_debug,
            layout_marker_detector,
            last_debug_message: None,
        }
    }

    pub fn observe(
        &mut self,
        frame: &RgbaFrame,
        force_title_ocr: bool,
    ) -> Result<Observation, String> {
        let gate_gray = frame
            .crop(
                self.mapper
                    .map(frame.width, frame.height, self.spec.gate_roi),
            )
            .to_gray();
        let status_gray = frame
            .crop(
                self.mapper
                    .map(frame.width, frame.height, self.spec.status_roi),
            )
            .to_gray();
        let status = self.status_classifier.classify(&status_gray);
        let standard_layout = self.gate.is_open(&gate_gray);
        let layout = if standard_layout {
            PageLayout::Standard
        } else {
            let marker_visible = if let Some(roi) = self.spec.cooking_ability_roi {
                match &mut self.layout_marker_detector {
                    Some(detector) => Some(
                        detector.contains(
                            &frame
                                .crop(self.mapper.map(frame.width, frame.height, roi))
                                .to_gray(),
                        )?,
                    ),
                    None => None,
                }
            } else {
                None
            };
            if status.is_none()
                || marker_visible != Some(false)
                || self.spec.dish_exploration_title_roi.is_none()
            {
                return Ok(self.report(Observation::new(false, None, None)));
            }
            PageLayout::DishExploration
        };

        let title_roi = match layout {
            PageLayout::DishExploration => self.spec.dish_exploration_title_roi.unwrap(),
            PageLayout::Standard => self.spec.title_roi,
        };
        let title =
            if layout == PageLayout::DishExploration || status == Some(ButtonStatus::Explore) {
                Some(
                    self.title_reader.read(
                        &frame
                            .crop(self.mapper.map(frame.width, frame.height, title_roi))
                            .to_gray(),
                        force_title_ocr,
                    )?,
                )
            } else {
                None
            };
        let dish_name = title
            .as_ref()
            .and_then(|reading| reading.matched_name.clone());
        let recipes = dish_name
            .as_deref()
            .map(|name| self.recipe_provider.lookup(name))
            .unwrap_or_default();
        let observation = Observation {
            panel_open: true,
            status,
            dish_name,
            ocr_dish_name: title.map(|reading| reading.raw_text),
            recipes,
            layout,
        };
        Ok(self.report(observation))
    }

    fn report(&mut self, observation: Observation) -> Observation {
        let message = match (
            observation.panel_open,
            observation.status,
            observation.layout,
            observation.dish_name.as_deref(),
        ) {
            (false, _, _, _) => "未检测到详情面板（门控模板未通过）".to_owned(),
            (true, None, _, _) => "详情面板已打开，但按钮状态未匹配".to_owned(),
            (true, Some(status), PageLayout::DishExploration, _) => {
                format!("新布局按钮状态：{}", status.as_spec_name())
            }
            (true, Some(status @ (ButtonStatus::Cook | ButtonStatus::Insufficient)), _, _) => {
                format!("按钮状态：{}（跳过菜名 OCR）", status.as_spec_name())
            }
            (true, Some(ButtonStatus::Explore), _, None) => format!(
                "按钮状态：EXPLORE；OCR 原文：{}；菜名未匹配",
                observation.ocr_dish_name.as_deref().unwrap_or(""),
            ),
            (true, Some(ButtonStatus::Explore), _, Some(name)) => {
                format!("识别到菜名：{name}（EXPLORE）")
            }
        };
        if self.last_debug_message.as_deref() != Some(&message) {
            if let Some(on_debug) = &self.on_debug {
                on_debug(format!("识别状态：{message}"));
            }
            self.last_debug_message = Some(message);
        }
        observation
    }
}
