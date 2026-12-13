use cooklens_core::{GrayImage, OverlaySpec, RecipeDataset, RgbaFrame};

pub struct BundledAssets;

impl BundledAssets {
    pub fn bytes(path: &str) -> Result<&'static [u8], String> {
        match path.trim_start_matches('/') {
            "overlay-spec.json" => Ok(include_bytes!("../../../assets/overlay-spec.json")),
            "recipes.json" => Ok(include_bytes!("../../../assets/recipes.json")),
            "models/rec.onnx" => Ok(include_bytes!("../../../assets/models/rec.onnx")),
            "models/ppocrv6_tiny_dict.txt" => Ok(include_bytes!(
                "../../../assets/models/ppocrv6_tiny_dict.txt"
            )),
            "templates/gate.png" => Ok(include_bytes!("../../../assets/templates/gate.png")),
            "templates/status_explore.png" => Ok(include_bytes!(
                "../../../assets/templates/status_explore.png"
            )),
            "templates/status_cook.png" => {
                Ok(include_bytes!("../../../assets/templates/status_cook.png"))
            }
            "templates/status_insufficient.png" => Ok(include_bytes!(
                "../../../assets/templates/status_insufficient.png"
            )),
            path => Err(format!("未打包的 CookLens 资源：{path}")),
        }
    }

    pub fn text(path: &str) -> Result<&'static str, String> {
        std::str::from_utf8(Self::bytes(path)?).map_err(|error| error.to_string())
    }

    pub fn image(path: &str) -> Result<RgbaFrame, String> {
        Self::frame_from_bytes(Self::bytes(path)?, path)
    }

    pub fn frame_from_bytes(bytes: &[u8], name: &str) -> Result<RgbaFrame, String> {
        let image = image::load_from_memory(bytes)
            .map_err(|error| format!("无法解码图像 {name}：{error}"))?
            .to_rgba8();
        let (width, height) = image.dimensions();
        let argb = image
            .pixels()
            .map(|pixel| u32::from_be_bytes([pixel[3], pixel[0], pixel[1], pixel[2]]))
            .collect();
        Ok(RgbaFrame::new(width as usize, height as usize, argb))
    }

    pub fn gray_image(path: &str) -> Result<GrayImage, String> {
        Ok(Self::image(path)?.to_gray())
    }

    pub fn load_spec() -> Result<OverlaySpec, String> {
        OverlaySpec::from_json(Self::text("overlay-spec.json")?).map_err(|error| error.to_string())
    }

    pub fn load_dataset(path: &str) -> Result<RecipeDataset, String> {
        RecipeDataset::from_json(Self::text(path)?)
    }

    pub fn dictionary(path: &str) -> Result<Vec<String>, String> {
        Ok(Self::text(path)?
            .split('\n')
            .map(|line| line.trim_end_matches('\r'))
            .filter(|line| !line.is_empty())
            .map(str::to_owned)
            .collect())
    }
}
