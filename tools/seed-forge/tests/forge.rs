//! M7 acceptance without network: recorded Messages API responses go through the forge.

use seed_forge::*;
use serde_json::{json, Value};

const WATCHTOWER: &str = r#"{"format":"seed/0","name":"Torchlit Watchtower","rng_seed":4242,"laws":"laws/0","generator":"gen/twin-rooms/0","params":{"room_width_mm":6000,"room_depth_mm":6000,"room_height_mm":5000,"wall_thickness_mm":500,"wall_grid":[3,4],"style_hint":"torchlit stone watchtower, cracked wall, wooden crates","beams_per_room":2,"crates_per_room":5},"materials":["stone","concrete","wood"],"anchors":[{"id":"room_a_spawn","cell":0,"pos_mm":[-2500,1000,0]},{"id":"room_b_spawn","cell":1,"pos_mm":[2500,1000,0]}]}"#;

fn response(text: &str, stop: &str) -> Value {
    json!({"type": "message", "model": MODEL, "stop_reason": stop, "content": [{"type": "text", "text": text}]})
}

#[test]
fn valid_output_becomes_a_seed_that_grows_and_runs() {
    let seed = seed_from_response(&response(WATCHTOWER, "end_turn")).unwrap();
    assert_eq!(seed.params.wall_grid, [3, 4]);
    let grown = seed_gen::grow(&seed).unwrap();
    assert!(
        grown.anchors.contains_key("room_a_spawn") && grown.anchors.contains_key("room_b_spawn")
    );
    assert_eq!(
        grown.universe.walls.values().next().unwrap().panels.len(),
        12
    );
}

#[test]
fn invalid_outputs_are_rejected_with_reasons_never_fixed() {
    let cases = [
        (
            WATCHTOWER.replace("\"room_width_mm\":6000", "\"room_width_mm\":6000.5"),
            "parse",
        ),
        (
            WATCHTOWER.replace("\"wood\"", "\"adamantium\""),
            "unknown material",
        ),
        (
            WATCHTOWER.replace("[-2500,1000,0]", "[2500,1000,0]"),
            "outside cell 0",
        ),
        (
            WATCHTOWER.replace("\"wall_thickness_mm\":500", "\"wall_thickness_mm\":100"),
            "wall_thickness_mm",
        ),
        (
            WATCHTOWER.replace("\"rng_seed\"", "\"teleport\":true,\"rng_seed\""),
            "unknown field",
        ),
        ("Sure! Here is your world: ...".to_string(), "parse"),
    ];
    for (text, why) in cases {
        let err = seed_from_response(&response(&text, "end_turn"))
            .unwrap_err()
            .to_string();
        assert!(err.contains(why), "expected `{why}` in: {err}");
    }
}

#[test]
fn refusals_and_truncation_are_reported() {
    let refused = json!({"stop_reason": "refusal", "stop_details": {"type": "refusal", "category": "cyber", "explanation": "declined"}, "content": []});
    assert!(matches!(
        seed_from_response(&refused),
        Err(ForgeError::Refused(_))
    ));
    assert!(matches!(
        seed_from_response(&response("{\"format\":", "max_tokens")),
        Err(ForgeError::Truncated)
    ));
    assert!(matches!(
        seed_from_response(&json!({"stop_reason": "end_turn", "content": []})),
        Err(ForgeError::NoText)
    ));
}

#[test]
fn request_asks_for_integer_only_structured_output_with_fallback() {
    let body = request_body("a cracked wall", true);
    assert_eq!(body["model"], MODEL);
    assert_eq!(body["fallbacks"], "default");
    assert_eq!(body["output_config"]["format"]["type"], "json_schema");
    let params = &body["output_config"]["format"]["schema"]["properties"]["params"]["properties"];
    assert_eq!(params["room_width_mm"]["type"], "integer");
    assert!(request_body("x", false).get("fallbacks").is_none());
    assert!(body.get("thinking").is_none() && body.get("temperature").is_none());
}
