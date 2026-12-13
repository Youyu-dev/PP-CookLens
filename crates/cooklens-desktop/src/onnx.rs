use std::sync::{Mutex, OnceLock};

use ort::{Session, Tensor};

use cooklens_core::RecognitionBackend;

static ORT_INITIALIZATION: OnceLock<Result<(), String>> = OnceLock::new();

pub struct OnnxRecognitionBackend {
    session: Mutex<Session>,
    input_name: String,
    output_name: String,
}

impl OnnxRecognitionBackend {
    pub fn from_bytes(model: &[u8]) -> Result<Self, String> {
        ORT_INITIALIZATION
            .get_or_init(|| {
                ort::init()
                    .with_telemetry(false)
                    .commit()
                    .map(|_| ())
                    .map_err(|error| format!("ONNX Runtime 初始化失败：{error}"))
            })
            .clone()?;
        let builder = Session::builder().map_err(|error| error.to_string())?;
        let session = builder
            .commit_from_memory(model)
            .map_err(|error| format!("无法加载 OCR ONNX 模型：{error}"))?;
        let input_name = session
            .inputs
            .first()
            .ok_or_else(|| "OCR ONNX 模型没有输入".to_owned())?
            .name
            .clone();
        if session.outputs.is_empty() {
            return Err("OCR ONNX 模型没有输出".to_owned());
        }
        let output_name = session.outputs[0].name.clone();
        Ok(Self {
            session: Mutex::new(session),
            input_name,
            output_name,
        })
    }
}

impl RecognitionBackend for OnnxRecognitionBackend {
    fn infer(&self, chw: &[f32], height: usize, width: usize) -> Result<Vec<Vec<f32>>, String> {
        let input = Tensor::from_array(([1usize, 3, height, width], chw.to_vec()))
            .map_err(|error| format!("无法创建 OCR 输入张量：{error}"))?;
        let session = self
            .session
            .lock()
            .map_err(|_| "OCR ONNX session 锁已中毒".to_owned())?;
        let outputs = session
            .run(
                ort::inputs! { self.input_name.as_str() => input }
                    .map_err(|error| format!("无法组装 OCR 输入：{error}"))?,
            )
            .map_err(|error| format!("OCR ONNX 推理失败：{error}"))?;
        let output = outputs
            .get(self.output_name.as_str())
            .ok_or_else(|| "OCR ONNX 模型未返回输出".to_owned())?
            .try_extract_raw_tensor::<f32>()
            .map_err(|error| format!("无法读取 OCR 输出张量：{error}"))?;
        let (shape, flat) = output;
        if shape.len() != 3 || shape[0] != 1 || shape[2] <= 0 {
            return Err(format!("OCR 输出张量形状无效：{shape:?}"));
        }
        let classes = shape[2] as usize;
        Ok(flat.chunks_exact(classes).map(<[f32]>::to_vec).collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bundled_ppocrv6_tiny_model_loads_with_matching_dictionary() {
        let backend =
            OnnxRecognitionBackend::from_bytes(include_bytes!("../../../assets/models/rec.onnx"))
                .unwrap();
        let output = backend.infer(&vec![0.0; 3 * 48 * 32], 48, 32).unwrap();
        let dictionary = std::str::from_utf8(include_bytes!(
            "../../../assets/models/ppocrv6_tiny_dict.txt"
        ))
        .unwrap()
        .lines()
        .filter(|line| !line.is_empty())
        .count();

        assert_eq!(dictionary, 6904);
        assert!(!output.is_empty());
        assert!(output.iter().all(|step| step.len() == dictionary + 2));
    }
}
