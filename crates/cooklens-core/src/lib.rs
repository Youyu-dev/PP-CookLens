#![forbid(unsafe_code)]

//! Platform-independent recognition, recipe data, and display-state logic.

mod display;
mod engine;
mod image;
mod pipeline;
mod recipe;
mod recognition;
mod spec;

pub use display::{DisplayState, DisplayStateMachine};
pub use engine::{CaptureControl, CaptureMode, FrameEvent, OverlayEngine};
pub use image::{ncc, GrayImage, Rect, RgbaFrame};
pub use pipeline::RecognitionPipeline;
pub use recipe::{
    CatalogRecipeProvider, FixedRecipe, IngredientIcon, RecipeDataset, RecipeFilters,
    RecipeProvider, RequiredIngredient,
};
pub use recognition::{
    ButtonStatus, DishResolver, Observation, PaddleTextRecognizer, PageLayout, PanelGate,
    RecognitionBackend, StatusClassifier, TextMarkerDetector, TitleReader, TitleReading,
};
pub use spec::{OverlaySpec, RoiMapper, RoiSpec};
