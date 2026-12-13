use cooklens_ui::UiDisplay;

use crate::win32::{self, ScreenRect};

pub fn enumerate_displays() -> Vec<UiDisplay> {
    win32::enumerate_monitors()
        .into_iter()
        .enumerate()
        .map(|(index, monitor)| {
            let bounds = monitor.bounds;
            let primary_label = if monitor.is_primary {
                "，主显示器"
            } else {
                ""
            };
            UiDisplay {
                id: format!("{index}:{},{}", bounds.x, bounds.y),
                label: format!(
                    "显示器 {}{}（{}×{}）",
                    index + 1,
                    primary_label,
                    bounds.width,
                    bounds.height,
                ),
                x: bounds.x,
                y: bounds.y,
                width: bounds.width,
                height: bounds.height,
                is_primary: monitor.is_primary,
            }
        })
        .collect()
}

pub fn top_center_window_position(display: ScreenRect, window_width: i32) -> (i32, i32) {
    let max_x = display
        .x
        .saturating_add((display.width - window_width).max(0));
    let x = display.x + (display.width - window_width) / 2;
    (x.clamp(display.x, max_x), display.y)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(x: i32, y: i32, width: i32, height: i32) -> ScreenRect {
        ScreenRect {
            x,
            y,
            width,
            height,
        }
    }

    #[test]
    fn top_centers_the_orb_even_on_negative_and_narrow_display_bounds() {
        assert_eq!(
            top_center_window_position(rect(-1920, 0, 1920, 1080), 52),
            (-986, 0)
        );
        assert_eq!(
            top_center_window_position(rect(1920, 0, 40, 40), 80),
            (1920, 0)
        );
    }
}
