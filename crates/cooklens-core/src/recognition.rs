use std::sync::Arc;

use crate::{FixedRecipe, GrayImage};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ButtonStatus {
    Explore,
    Cook,
    Insufficient,
}

impl ButtonStatus {
    pub fn from_spec_name(name: &str) -> Option<Self> {
        match name {
            "EXPLORE" => Some(Self::Explore),
            "COOK" => Some(Self::Cook),
            "INSUFFICIENT" => Some(Self::Insufficient),
            _ => None,
        }
    }

    pub fn as_spec_name(self) -> &'static str {
        match self {
            Self::Explore => "EXPLORE",
            Self::Cook => "COOK",
            Self::Insufficient => "INSUFFICIENT",
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PageLayout {
    Standard,
    DishExploration,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Observation {
    pub panel_open: bool,
    pub status: Option<ButtonStatus>,
    pub dish_name: Option<String>,
    pub ocr_dish_name: Option<String>,
    pub recipes: Vec<FixedRecipe>,
    pub layout: PageLayout,
}

impl Observation {
    pub fn new(panel_open: bool, status: Option<ButtonStatus>, dish_name: Option<String>) -> Self {
        let ocr_dish_name = dish_name.clone();
        Self {
            panel_open,
            status,
            dish_name,
            ocr_dish_name,
            recipes: Vec::new(),
            layout: PageLayout::Standard,
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TitleReading {
    pub raw_text: String,
    pub matched_name: Option<String>,
}

pub trait RecognitionBackend: Send + Sync {
    /// Input is CHW data for [1, 3, height, width]; output is [time step][class] probabilities.
    fn infer(&self, chw: &[f32], height: usize, width: usize) -> Result<Vec<Vec<f32>>, String>;
}

impl<F> RecognitionBackend for F
where
    F: Fn(&[f32], usize, usize) -> Result<Vec<Vec<f32>>, String> + Send + Sync,
{
    fn infer(&self, chw: &[f32], height: usize, width: usize) -> Result<Vec<Vec<f32>>, String> {
        self(chw, height, width)
    }
}

#[derive(Clone)]
pub struct PaddleTextRecognizer {
    backend: Arc<dyn RecognitionBackend>,
    dictionary: Arc<Vec<String>>,
}

impl PaddleTextRecognizer {
    pub fn new(backend: Arc<dyn RecognitionBackend>, dictionary: Vec<String>) -> Self {
        Self {
            backend,
            dictionary: Arc::new(dictionary),
        }
    }

    pub fn recognize(&self, gray: &GrayImage) -> Result<String, String> {
        let height = 48;
        let width = (((gray.width as f32 * height as f32 / gray.height as f32) + 0.5).floor()
            as usize)
            .clamp(32, 320);
        let resized = gray.resize_bilinear(width, height);
        let plane_size = height * width;
        let mut chw = vec![0.0; 3 * plane_size];
        for (index, pixel) in resized.data.iter().enumerate() {
            let value = (pixel / 255.0 - 0.5) / 0.5;
            chw[index] = value;
            chw[plane_size + index] = value;
            chw[2 * plane_size + index] = value;
        }
        let probabilities = self.backend.infer(&chw, height, width)?;
        Ok(self.decode(&probabilities))
    }

    pub fn decode(&self, probabilities: &[Vec<f32>]) -> String {
        let mut output = String::new();
        let mut previous_class = None;
        for step in probabilities {
            let mut best_class = 0;
            if let Some(first) = step.first() {
                let mut best_score = *first;
                for (index, score) in step.iter().enumerate().skip(1) {
                    if *score > best_score {
                        best_class = index;
                        best_score = *score;
                    }
                }
            }
            if best_class != 0 && Some(best_class) != previous_class {
                let dictionary_index = best_class - 1;
                if dictionary_index < self.dictionary.len() {
                    output.push_str(&self.dictionary[dictionary_index]);
                } else if dictionary_index == self.dictionary.len()
                    && step.len() == self.dictionary.len() + 2
                {
                    output.push(' ');
                }
            }
            previous_class = Some(best_class);
        }
        output
    }
}

pub struct PanelGate {
    template: GrayImage,
    threshold: f32,
}

impl PanelGate {
    pub fn new(template: GrayImage, threshold: f32) -> Self {
        Self {
            template,
            threshold,
        }
    }

    pub fn is_open(&self, region: &GrayImage) -> bool {
        let resized = region.resize_bilinear(self.template.width, self.template.height);
        crate::ncc(&resized.data, &self.template.data) >= self.threshold
    }
}

pub struct TextMarkerDetector {
    recognizer: PaddleTextRecognizer,
    marker: String,
    cached_key: Option<String>,
    cached_result: bool,
}

impl TextMarkerDetector {
    pub fn new(recognizer: PaddleTextRecognizer, marker: impl Into<String>) -> Self {
        Self {
            recognizer,
            marker: marker.into(),
            cached_key: None,
            cached_result: false,
        }
    }

    pub fn contains(&mut self, region: &GrayImage) -> Result<bool, String> {
        let key = region.binary_key();
        if self.cached_key.as_deref() != Some(&key) {
            let text = self.recognizer.recognize(region)?;
            let text = DishResolver::normalize(&text);
            let marker = DishResolver::normalize(&self.marker);
            self.cached_result = text.contains(&marker);
            self.cached_key = Some(key);
        }
        Ok(self.cached_result)
    }
}

pub struct StatusClassifier {
    templates: Vec<(ButtonStatus, GrayImage)>,
    threshold: f32,
    margin: f32,
}

impl StatusClassifier {
    pub fn new(templates: Vec<(ButtonStatus, GrayImage)>, threshold: f32, margin: f32) -> Self {
        Self {
            templates: templates
                .into_iter()
                .map(|(status, image)| (status, image.otsu_binarized()))
                .collect(),
            threshold,
            margin,
        }
    }

    pub fn classify(&self, region: &GrayImage) -> Option<ButtonStatus> {
        let mut scores: Vec<_> = self
            .templates
            .iter()
            .map(|(status, template)| {
                let candidate = region
                    .resize_bilinear(template.width, template.height)
                    .otsu_binarized();
                (*status, crate::ncc(&candidate.data, &template.data))
            })
            .collect();
        scores.sort_by(|left, right| right.1.total_cmp(&left.1));
        let (best_status, best_score) = *scores.first()?;
        let second_score = scores.get(1).map(|score| score.1).unwrap_or(-1.0);
        (best_score >= self.threshold && best_score - second_score >= self.margin)
            .then_some(best_status)
    }
}

pub struct DishResolver {
    entries: Vec<(String, Vec<u16>)>,
}

impl DishResolver {
    pub fn new(names: impl IntoIterator<Item = String>) -> Self {
        let mut seen = std::collections::HashSet::new();
        let entries = names
            .into_iter()
            .filter_map(|name| {
                let normalized = Self::normalize(&name);
                if normalized.is_empty() || !seen.insert(normalized.clone()) {
                    None
                } else {
                    Some((name, normalized.encode_utf16().collect()))
                }
            })
            .collect();
        Self { entries }
    }

    pub fn resolve(&self, raw: &str) -> Option<String> {
        let query = Self::normalize(raw);
        if query.chars().count() < 2 || self.entries.is_empty() {
            return None;
        }
        let query: Vec<u16> = query.encode_utf16().collect();
        let mut ranked: Vec<_> = self
            .entries
            .iter()
            .map(|(name, key)| (name, levenshtein(&query, key), key.len()))
            .collect();
        ranked.sort_by_key(|entry| entry.1);
        let (best_name, best_distance, best_length) = ranked[0];
        if ranked
            .get(1)
            .is_some_and(|second| second.1 == best_distance)
        {
            return None;
        }
        let allowed_distance = if best_length <= 3 { 1 } else { 2 };
        (best_distance <= allowed_distance).then(|| best_name.clone())
    }

    pub fn normalize(value: &str) -> String {
        value
            .chars()
            .filter(|character| !character.is_whitespace())
            .collect()
    }
}

pub struct TitleReader {
    recognizer: PaddleTextRecognizer,
    resolver: DishResolver,
    max_cache: usize,
    cache: Vec<(String, TitleReading)>,
    on_debug: Option<Arc<dyn Fn(String) + Send + Sync>>,
}

impl TitleReader {
    pub fn new(
        recognizer: PaddleTextRecognizer,
        resolver: DishResolver,
        on_debug: Option<Arc<dyn Fn(String) + Send + Sync>>,
    ) -> Self {
        Self::with_capacity(recognizer, resolver, 256, on_debug)
    }

    pub fn with_capacity(
        recognizer: PaddleTextRecognizer,
        resolver: DishResolver,
        max_cache: usize,
        on_debug: Option<Arc<dyn Fn(String) + Send + Sync>>,
    ) -> Self {
        Self {
            recognizer,
            resolver,
            max_cache,
            cache: Vec::new(),
            on_debug,
        }
    }

    pub fn read(&mut self, title: &GrayImage, force: bool) -> Result<TitleReading, String> {
        let key = title.binary_key();
        if !force {
            if let Some((_, reading)) = self.cache.iter().find(|(cached_key, _)| cached_key == &key)
            {
                return Ok(reading.clone());
            }
        }
        let raw_text = self.recognizer.recognize(title)?;
        let reading = TitleReading {
            matched_name: self.resolver.resolve(&raw_text),
            raw_text,
        };
        if let Some(on_debug) = &self.on_debug {
            on_debug(format!(
                "OCR 原文：\"{}\"；菜名匹配：{}",
                reading.raw_text,
                reading.matched_name.as_deref().unwrap_or("未匹配"),
            ));
        }
        if self.cache.len() >= self.max_cache && !self.cache.is_empty() {
            self.cache.remove(0);
        }
        if let Some((_, cached)) = self
            .cache
            .iter_mut()
            .find(|(cached_key, _)| cached_key == &key)
        {
            *cached = reading.clone();
        } else if self.max_cache > 0 {
            self.cache.push((key, reading.clone()));
        }
        Ok(reading)
    }
}

fn levenshtein(a: &[u16], b: &[u16]) -> usize {
    if a == b {
        return 0;
    }
    let mut previous: Vec<usize> = (0..=b.len()).collect();
    for (i, a_char) in a.iter().enumerate() {
        let mut current = vec![0; b.len() + 1];
        current[0] = i + 1;
        for (j, b_char) in b.iter().enumerate() {
            let cost = usize::from(a_char != b_char);
            current[j + 1] = (previous[j + 1] + 1)
                .min(current[j] + 1)
                .min(previous[j] + cost);
        }
        previous = current;
    }
    previous[b.len()]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn recognizer_with_steps(steps: Vec<usize>, dictionary: &[&str]) -> PaddleTextRecognizer {
        let classes = dictionary.len() + 2;
        let output = steps
            .into_iter()
            .map(|best| {
                (0..classes)
                    .map(|class| if class == best { 1.0 } else { 0.0 })
                    .collect()
            })
            .collect::<Vec<Vec<f32>>>();
        let backend = Arc::new(move |_: &[f32], _: usize, _: usize| Ok(output.clone()));
        PaddleTextRecognizer::new(
            backend,
            dictionary.iter().map(|value| (*value).to_owned()).collect(),
        )
    }

    #[test]
    fn resolver_ignores_whitespace_and_rejects_ambiguous_near_matches() {
        let resolver = DishResolver::new(["时鱼汤".to_owned(), "握鱼大手卷".to_owned()]);
        assert_eq!(resolver.resolve("时 鱼汤"), Some("时鱼汤".to_owned()));
        let ambiguous = DishResolver::new(["甲乙".to_owned(), "甲丙".to_owned()]);
        assert_eq!(ambiguous.resolve("甲丁"), None);
        let supplementary_character = DishResolver::new(["😀AB".to_owned()]);
        assert_eq!(
            supplementary_character.resolve("😀CD"),
            Some("😀AB".to_owned())
        );
    }

    #[test]
    fn ctc_collapses_repeats_and_emits_the_dictionary_space_class() {
        let recognizer = recognizer_with_steps(vec![1, 1, 0, 3, 3, 0, 2, 2], &["甲", "乙"]);
        assert_eq!(
            recognizer.decode(&[
                vec![0.0, 1.0, 0.0, 0.0],
                vec![0.0, 1.0, 0.0, 0.0],
                vec![1.0, 0.0, 0.0, 0.0],
                vec![0.0, 0.0, 0.0, 1.0],
                vec![0.0, 0.0, 0.0, 1.0],
                vec![1.0, 0.0, 0.0, 0.0],
                vec![0.0, 0.0, 1.0, 0.0],
                vec![0.0, 0.0, 1.0, 0.0]
            ]),
            "甲 乙"
        );
    }

    #[test]
    fn classifier_requires_both_score_and_margin() {
        let templates = vec![
            (
                ButtonStatus::Explore,
                GrayImage::new(4, 1, vec![0.0, 255.0, 0.0, 255.0]),
            ),
            (
                ButtonStatus::Cook,
                GrayImage::new(4, 1, vec![0.0, 0.0, 255.0, 255.0]),
            ),
        ];
        let classifier = StatusClassifier::new(templates, 0.8, 0.05);
        assert_eq!(
            classifier.classify(&GrayImage::new(4, 1, vec![0.0, 255.0, 0.0, 255.0])),
            Some(ButtonStatus::Explore)
        );
    }
}
