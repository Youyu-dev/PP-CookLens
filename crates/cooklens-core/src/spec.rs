use serde::{Deserialize, Serialize};

use crate::Rect;

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct RoiSpec {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OverlaySpec {
    #[serde(default = "default_reference_width")]
    pub reference_width: u32,
    #[serde(default = "default_reference_height")]
    pub reference_height: u32,
    #[serde(default = "default_game_window_title")]
    pub game_window_title: String,
    pub gate_roi: RoiSpec,
    pub title_roi: RoiSpec,
    #[serde(default)]
    pub cooking_ability_roi: Option<RoiSpec>,
    #[serde(default)]
    pub dish_exploration_title_roi: Option<RoiSpec>,
    pub status_roi: RoiSpec,
    pub overlay_anchor: RoiSpec,
    pub gate_template: String,
    pub status_templates: indexmap::IndexMap<String, String>,
    #[serde(default = "default_gate_threshold")]
    pub gate_threshold: f32,
    #[serde(default = "default_status_threshold")]
    pub status_threshold: f32,
    #[serde(default = "default_status_margin")]
    pub status_margin: f32,
    #[serde(default = "default_recipe_catalog")]
    pub recipe_catalog: String,
    #[serde(default = "default_ocr_model")]
    pub ocr_model: String,
    #[serde(default = "default_ocr_dictionary")]
    pub ocr_dictionary: String,
    #[serde(default = "default_sample_interval_ms")]
    pub sample_interval_ms: u64,
    #[serde(default = "default_confirm_frames")]
    pub confirm_frames: usize,
    #[serde(default = "default_hide_frames")]
    pub hide_frames: usize,
}

impl OverlaySpec {
    pub fn from_json(text: &str) -> Result<Self, serde_json::Error> {
        serde_json::from_str(text)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RoiMapper {
    reference_width: u32,
    reference_height: u32,
}

impl RoiMapper {
    pub fn new(spec: &OverlaySpec) -> Self {
        Self {
            reference_width: spec.reference_width,
            reference_height: spec.reference_height,
        }
    }

    pub fn map(&self, frame_width: usize, frame_height: usize, roi: RoiSpec) -> Rect {
        let scale = (frame_width as f32 / self.reference_width as f32)
            .min(frame_height as f32 / self.reference_height as f32);
        let offset_x = (frame_width as f32 - self.reference_width as f32 * scale) / 2.0;
        let offset_y = (frame_height as f32 - self.reference_height as f32 * scale) / 2.0;
        Rect {
            x: kotlin_round_to_int(offset_x + roi.x as f32 * scale),
            y: kotlin_round_to_int(offset_y + roi.y as f32 * scale),
            w: kotlin_round_to_int(roi.w as f32 * scale).max(1),
            h: kotlin_round_to_int(roi.h as f32 * scale).max(1),
        }
    }
}

fn kotlin_round_to_int(value: f32) -> i32 {
    (value + 0.5).floor() as i32
}

fn default_reference_width() -> u32 {
    1920
}

fn default_reference_height() -> u32 {
    1080
}

fn default_game_window_title() -> String {
    "星布谷地".to_owned()
}

fn default_gate_threshold() -> f32 {
    0.75
}

fn default_status_threshold() -> f32 {
    0.80
}

fn default_status_margin() -> f32 {
    0.05
}

fn default_recipe_catalog() -> String {
    "recipes.json".to_owned()
}

fn default_ocr_model() -> String {
    "models/rec.onnx".to_owned()
}

fn default_ocr_dictionary() -> String {
    "models/ppocrv6_tiny_dict.txt".to_owned()
}

fn default_sample_interval_ms() -> u64 {
    333
}

fn default_confirm_frames() -> usize {
    2
}

fn default_hide_frames() -> usize {
    5
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_reference_roi_with_letterboxing() {
        let spec =
            OverlaySpec::from_json(include_str!("../../../assets/overlay-spec.json")).unwrap();
        assert_eq!(
            spec.status_templates.keys().cloned().collect::<Vec<_>>(),
            ["EXPLORE", "COOK", "INSUFFICIENT"],
        );
        assert_eq!(
            RoiMapper::new(&spec).map(
                2560,
                1440,
                RoiSpec {
                    x: 960,
                    y: 540,
                    w: 192,
                    h: 108
                }
            ),
            Rect {
                x: 1280,
                y: 720,
                w: 256,
                h: 144
            },
        );
        assert_eq!(
            RoiMapper::new(&spec).map(2560, 1440, spec.overlay_anchor),
            Rect {
                x: 1387,
                y: 200,
                w: 1,
                h: 1
            },
        );
    }

    #[test]
    fn omitted_optional_fields_use_kotlin_defaults() {
        let spec = OverlaySpec::from_json(
            r#"{"gateRoi":{"x":0,"y":0,"w":1,"h":1},"titleRoi":{"x":0,"y":0,"w":1,"h":1},"statusRoi":{"x":0,"y":0,"w":1,"h":1},"overlayAnchor":{"x":0,"y":0,"w":0,"h":0},"gateTemplate":"gate.png","statusTemplates":{},"unused":true}"#,
        )
        .unwrap();
        assert_eq!(spec.reference_width, 1920);
        assert_eq!(spec.game_window_title, "星布谷地");
        assert_eq!(spec.gate_threshold, 0.75);
        assert_eq!(spec.sample_interval_ms, 333);
        assert_eq!(spec.confirm_frames, 2);
        assert_eq!(spec.hide_frames, 5);
        assert!(spec.cooking_ability_roi.is_none());
    }
}
