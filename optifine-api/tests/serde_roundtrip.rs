//! Optional `serde` support: cache a version list as JSON and read it back.
#![cfg(feature = "serde")]

use optifine_api::{Date, ModLoader, Version};

#[test]
fn version_round_trips_through_json() {
    let version = Version {
        minecraft: "1.21.4".to_string(),
        edition: "HD U J3".to_string(),
        file: "OptiFine_1.21.4_HD_U_J3.jar".to_string(),
        is_preview: false,
        modloader: Some(ModLoader::Forge),
        modloader_version: Some("54.0.34".to_string()),
        date: Date {
            year: 2025,
            month: 2,
            day: 9,
        },
    };

    let json = serde_json::to_string(&version).expect("serialize");
    assert!(json.contains("\"modloader\":\"forge\""));

    let parsed: Version = serde_json::from_str(&json).expect("deserialize");
    assert_eq!(parsed, version);
}
