use cooklens_core::ButtonStatus;

use crate::{assets::BundledAssets, bootstrap::create_runtime};

#[test]
fn bundled_screenshots_match_the_golden_observations() {
    let expected: serde_json::Value =
        serde_json::from_str(include_str!("../../../fixtures/expected.json")).unwrap();
    let fixtures: [(&str, &[u8]); 3] = [
        (
            "explore.png",
            include_bytes!("../../../fixtures/screenshots/explore.png"),
        ),
        (
            "cook.png",
            include_bytes!("../../../fixtures/screenshots/cook.png"),
        ),
        (
            "insufficient.png",
            include_bytes!("../../../fixtures/screenshots/insufficient.png"),
        ),
    ];
    let mut runtime = create_runtime(None).unwrap();

    for (name, bytes) in fixtures {
        let frame = BundledAssets::frame_from_bytes(bytes, name).unwrap();
        let observation = runtime.engine.observe_frame(&frame, true).unwrap();
        let expected = &expected[name];
        let expected_status = expected["status"].as_str();
        let actual_status = observation.status.map(ButtonStatus::as_spec_name);

        assert_eq!(
            observation.panel_open,
            expected["panelOpen"].as_bool().unwrap(),
            "fixture: {name}",
        );
        assert_eq!(
            actual_status, expected_status,
            "fixture: {name}; {observation:?}"
        );
        assert_eq!(
            observation.dish_name.as_deref(),
            expected["dishName"].as_str(),
            "fixture: {name}; {observation:?}",
        );
    }
}
