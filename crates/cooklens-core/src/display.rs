use crate::{ButtonStatus, FixedRecipe, Observation, PageLayout};

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum DisplayState {
    Hidden,
    Show {
        dish_name: String,
        status: ButtonStatus,
        dish_matched: bool,
        ocr_recognized: bool,
        recipes: Vec<FixedRecipe>,
    },
}

pub struct DisplayStateMachine {
    confirm_frames: usize,
    hide_frames: usize,
    candidate: Option<Observation>,
    candidate_count: usize,
    committed: Option<Observation>,
    misses: usize,
    shown: DisplayState,
}

impl DisplayStateMachine {
    pub fn new(confirm_frames: usize, hide_frames: usize) -> Self {
        Self {
            confirm_frames,
            hide_frames,
            candidate: None,
            candidate_count: 0,
            committed: None,
            misses: 0,
            shown: DisplayState::Hidden,
        }
    }

    pub fn current_state(&self) -> &DisplayState {
        &self.shown
    }

    pub fn on_observation(&mut self, observation: Observation) -> DisplayState {
        let key = if is_displayable(&observation) {
            let mut key = observation.clone();
            key.dish_name = None;
            key.ocr_dish_name = None;
            key.recipes.clear();
            key
        } else {
            observation.clone()
        };
        if self.candidate.as_ref() == Some(&key) {
            self.candidate_count += 1;
        } else {
            self.candidate = Some(key);
            self.candidate_count = 1;
        }
        if self.candidate_count >= self.confirm_frames {
            self.committed = Some(observation);
        }

        if let Some(committed) = self
            .committed
            .as_ref()
            .filter(|value| is_displayable(value))
        {
            self.misses = 0;
            self.shown = show_for(committed);
        } else if matches!(self.shown, DisplayState::Show { .. }) {
            self.misses += 1;
            if self.misses >= self.hide_frames {
                self.shown = DisplayState::Hidden;
                self.misses = 0;
            }
        }
        self.shown.clone()
    }

    pub fn on_manual_observation(&mut self, observation: Observation) -> DisplayState {
        self.candidate = None;
        self.candidate_count = 0;
        self.committed = is_displayable(&observation).then_some(observation);
        self.misses = 0;
        self.shown = self
            .committed
            .as_ref()
            .map(show_for)
            .unwrap_or(DisplayState::Hidden);
        self.shown.clone()
    }

    pub fn reset(&mut self) {
        self.candidate = None;
        self.candidate_count = 0;
        self.committed = None;
        self.misses = 0;
        self.shown = DisplayState::Hidden;
    }
}

fn is_displayable(observation: &Observation) -> bool {
    observation.panel_open
        && observation.status.is_some()
        && (observation.layout == PageLayout::DishExploration
            || observation.status == Some(ButtonStatus::Explore))
}

fn show_for(observation: &Observation) -> DisplayState {
    let ocr_name = observation
        .ocr_dish_name
        .as_ref()
        .filter(|value| !value.chars().all(char::is_whitespace));
    DisplayState::Show {
        dish_name: observation
            .dish_name
            .clone()
            .or_else(|| ocr_name.cloned())
            .unwrap_or_else(|| "未识别到菜名".to_owned()),
        status: observation
            .status
            .expect("displayable observations have a status"),
        dish_matched: observation.dish_name.is_some(),
        ocr_recognized: ocr_name.is_some(),
        recipes: observation.recipes.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn observation(status: Option<ButtonStatus>, name: Option<&str>) -> Observation {
        Observation::new(status.is_some(), status, name.map(str::to_owned))
    }

    #[test]
    fn automatic_mode_confirms_then_hides_after_consecutive_misses() {
        let open = observation(Some(ButtonStatus::Explore), Some("时鱼汤"));
        let closed = observation(None, None);
        let mut machine = DisplayStateMachine::new(2, 3);
        assert_eq!(machine.on_observation(open.clone()), DisplayState::Hidden);
        assert!(matches!(
            machine.on_observation(open),
            DisplayState::Show { .. }
        ));
        for _ in 0..3 {
            assert!(matches!(
                machine.on_observation(closed.clone()),
                DisplayState::Show { .. }
            ));
        }
        assert_eq!(machine.on_observation(closed), DisplayState::Hidden);
    }

    #[test]
    fn manual_mode_shows_immediately_and_does_not_show_mastered_items() {
        let mut machine = DisplayStateMachine::new(2, 1);
        assert!(matches!(
            machine.on_manual_observation(observation(Some(ButtonStatus::Explore), None)),
            DisplayState::Show { .. }
        ));
        assert_eq!(
            machine.on_manual_observation(observation(Some(ButtonStatus::Cook), None)),
            DisplayState::Hidden
        );
    }

    #[test]
    fn latest_name_is_used_once_status_and_layout_are_confirmed() {
        let mut machine = DisplayStateMachine::new(2, 2);
        let mut first = observation(Some(ButtonStatus::Explore), Some("甲菜"));
        let mut second = observation(Some(ButtonStatus::Explore), Some("乙菜"));
        first.layout = PageLayout::Standard;
        second.layout = PageLayout::Standard;
        assert_eq!(machine.on_observation(first), DisplayState::Hidden);
        assert!(
            matches!(machine.on_observation(second), DisplayState::Show { dish_name, .. } if dish_name == "乙菜")
        );
    }
}
