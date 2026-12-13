use std::sync::Arc;

use cooklens_core::{
    ButtonStatus, CatalogRecipeProvider, DishResolver, DisplayStateMachine, OverlayEngine,
    OverlaySpec, PaddleTextRecognizer, PanelGate, RecognitionPipeline, StatusClassifier,
    TextMarkerDetector, TitleReader,
};

use crate::{assets::BundledAssets, onnx::OnnxRecognitionBackend};

pub struct RuntimeBundle {
    pub spec: OverlaySpec,
    pub engine: OverlayEngine,
}

pub fn create_runtime(
    on_debug: Option<Arc<dyn Fn(String) + Send + Sync>>,
) -> Result<RuntimeBundle, String> {
    let spec = BundledAssets::load_spec()?;
    let dataset = BundledAssets::load_dataset(&spec.recipe_catalog)?;
    let backend = Arc::new(OnnxRecognitionBackend::from_bytes(BundledAssets::bytes(
        &spec.ocr_model,
    )?)?);
    let text_recognizer =
        PaddleTextRecognizer::new(backend, BundledAssets::dictionary(&spec.ocr_dictionary)?);
    let gate_template = BundledAssets::gray_image(&spec.gate_template)?;
    let status_templates = spec
        .status_templates
        .iter()
        .map(|(name, path)| {
            let status = ButtonStatus::from_spec_name(name)
                .ok_or_else(|| format!("未知的按钮状态模板：{name}"))?;
            Ok((status, BundledAssets::gray_image(path)?))
        })
        .collect::<Result<Vec<_>, String>>()?;
    let title_reader = TitleReader::new(
        text_recognizer.clone(),
        DishResolver::new(dataset.ocr_names()),
        on_debug.clone(),
    );
    let layout_marker_detector = spec
        .cooking_ability_roi
        .map(|_| TextMarkerDetector::new(text_recognizer, "烹饪能力"));
    let pipeline = RecognitionPipeline::new(
        spec.clone(),
        PanelGate::new(gate_template, spec.gate_threshold),
        StatusClassifier::new(status_templates, spec.status_threshold, spec.status_margin),
        title_reader,
        Arc::new(CatalogRecipeProvider(dataset.clone())),
        on_debug.clone(),
        layout_marker_detector,
    );
    let engine = OverlayEngine::new(
        pipeline,
        DisplayStateMachine::new(spec.confirm_frames, spec.hide_frames),
        on_debug,
    );
    Ok(RuntimeBundle { spec, engine })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bundled_assets_build_the_recognition_runtime() {
        let runtime = create_runtime(None).unwrap();
        assert_eq!(runtime.spec.game_window_title, "星布谷地");
        assert_eq!(runtime.spec.gate_threshold, 0.75);
        assert_eq!(runtime.spec.status_threshold, 0.80);
        assert_eq!(runtime.spec.status_margin, 0.05);
        assert_eq!(runtime.spec.sample_interval_ms, 333);
        assert_eq!(runtime.spec.confirm_frames, 2);
        assert_eq!(runtime.spec.hide_frames, 5);
    }
}
