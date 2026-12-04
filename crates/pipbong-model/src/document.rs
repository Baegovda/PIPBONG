use serde_json::{Map, Value};

use pipbong_policy::FeatureRunMode;

use crate::feature::{capture_scope_from_str, user_input_from_str};
use crate::workflow::{
    trigger_from_value, trigger_to_value, workflow_from_value, workflow_to_value, TargetFrame,
};
use crate::{Feature, FeatureGroup, FeatureGroupMutation, Project};

#[derive(Debug, Clone, Copy, Default)]
pub struct LoadOptions {
    /// Window frame used only for legacy pixel ROI migration. Absent matches a machine with no target.
    pub roi_frame: Option<TargetFrame>,
}

pub fn project_to_string(project: &Project) -> Result<String, String> {
    serde_json::to_string_pretty(&project_to_value(project)).map_err(|error| error.to_string())
}

pub fn project_from_str(text: &str, options: LoadOptions) -> Result<Project, String> {
    let value = serde_json::from_str(text).map_err(|error| error.to_string())?;
    project_from_value(&value, options)
}

pub fn project_to_value(project: &Project) -> Value {
    let mut root = Map::new();
    root.insert("version".into(), Value::from(project.version()));
    root.insert(
        "targetWindowTitle".into(),
        Value::String(project.target_window_title().to_string()),
    );
    root.insert(
        "projectDirectory".into(),
        Value::String(project.project_directory().to_string()),
    );
    root.insert(
        "features".into(),
        Value::Array(
            (0..project.feature_count())
                .filter_map(|index| project.feature_at(index))
                .map(feature_to_value)
                .collect(),
        ),
    );
    if !project.feature_groups().is_empty() {
        root.insert(
            "featureGroups".into(),
            Value::Array(
                project
                    .feature_groups()
                    .iter()
                    .map(|group| {
                        object([
                            ("id", Value::String(group.id().to_string())),
                            ("name", Value::String(group.name().to_string())),
                        ])
                    })
                    .collect(),
            ),
        );
    }
    Value::Object(root)
}

pub fn project_from_value(value: &Value, options: LoadOptions) -> Result<Project, String> {
    let root = value
        .as_object()
        .ok_or_else(|| "project is not an object".to_string())?;
    if root
        .get("features")
        .is_some_and(|features| !features.is_array())
        || root
            .get("featureGroups")
            .is_some_and(|groups| !groups.is_array())
        || i64_or(root, "version", 1) != 1
    {
        return Err("unsupported project".into());
    }
    let mut project = Project::new();
    project.set_target_window_title(string_or(root, "targetWindowTitle", ""));
    project.set_project_directory(string_or(root, "projectDirectory", ""));
    if let Some(groups) = root.get("featureGroups").and_then(Value::as_array) {
        for group_json in groups {
            let group_object = group_json
                .as_object()
                .ok_or_else(|| "feature group is not an object".to_string())?;
            let mut group = FeatureGroup::new(string_or(group_object, "name", "그룹"));
            if group_object.contains_key("id") {
                group.set_id(string_or(group_object, "id", group.id()));
            }
            project.push_group(group);
        }
    }
    if let Some(features) = root.get("features").and_then(Value::as_array) {
        for feature_json in features {
            project.push_feature(feature_from_value(feature_json, options.roi_frame)?);
        }
    }
    FeatureGroupMutation::repair_on_load(&mut project);
    Ok(project)
}

fn feature_to_value(feature: &Feature) -> Value {
    let mut json = Map::new();
    json.insert("id".into(), Value::String(feature.id().to_string()));
    json.insert("name".into(), Value::String(feature.name().to_string()));
    json.insert("enabled".into(), Value::Bool(feature.enabled()));
    json.insert(
        "runMode".into(),
        Value::String(feature.run_mode().as_str().to_string()),
    );
    json.insert("repeatCount".into(), Value::from(feature.repeat_count()));
    json.insert("workflow".into(), workflow_to_value(feature.workflow()));
    if feature.infinite_exit_after_consecutive_misses() > 0 {
        json.insert(
            "infiniteExitAfterConsecutiveMisses".into(),
            Value::from(feature.infinite_exit_after_consecutive_misses()),
        );
    }
    if feature.user_input_interrupt() != "Stop" {
        json.insert(
            "userInputInterrupt".into(),
            Value::String(feature.user_input_interrupt().to_string()),
        );
    }
    if !feature.pointer_visual_feedback() {
        json.insert("pointerVisualFeedback".into(), Value::Bool(false));
    }
    if feature.restore_mouse_position_on_end() {
        json.insert("restoreMousePositionOnEnd".into(), Value::Bool(true));
    }
    if feature.lock_mouse_to_screen_center_during_run() {
        json.insert("lockMouseToScreenCenterDuringRun".into(), Value::Bool(true));
    }
    if feature.lock_mouse_to_current_position_during_run() {
        json.insert(
            "lockMouseToCurrentPositionDuringRun".into(),
            Value::Bool(true),
        );
    }
    if feature.lock_mouse_during_first_loop_count() > 0 {
        json.insert(
            "lockMouseDuringFirstLoopCount".into(),
            Value::from(feature.lock_mouse_during_first_loop_count()),
        );
        if feature.unlock_mouse_on_block_failure_count() != 1 {
            json.insert(
                "unlockMouseOnBlockFailureCount".into(),
                Value::from(feature.unlock_mouse_on_block_failure_count()),
            );
        }
    }
    if feature.roi_correction() {
        json.insert("roiCorrection".into(), Value::Bool(true));
    }
    if feature.roi_correction_expand_percent() != 110 {
        json.insert(
            "roiCorrectionExpandPercent".into(),
            Value::from(feature.roi_correction_expand_percent()),
        );
    }
    if feature.edit_first_template_roi_on_start() {
        json.insert("editFirstTemplateRoiOnStart".into(), Value::Bool(true));
    }
    if feature.trigger_cooldown_ms() != 1000 {
        json.insert(
            "triggerCooldownMs".into(),
            Value::from(feature.trigger_cooldown_ms()),
        );
    }
    if feature.loop_interval_random_range() {
        json.insert("loopIntervalRandomRange".into(), Value::Bool(true));
        json.insert(
            "loopIntervalMinMs".into(),
            Value::from(feature.loop_interval_min_ms()),
        );
        json.insert(
            "loopIntervalMaxMs".into(),
            Value::from(feature.loop_interval_max_ms()),
        );
    } else if feature.loop_interval_ms() > 0 {
        json.insert(
            "loopIntervalMs".into(),
            Value::from(feature.loop_interval_ms()),
        );
    }
    if feature.hotkey_virtual_key() != 0 {
        json.insert(
            "hotkey".into(),
            object([
                ("virtualKey", Value::from(feature.hotkey_virtual_key())),
                ("ctrl", Value::Bool(feature.hotkey_ctrl())),
                ("alt", Value::Bool(feature.hotkey_alt())),
                ("shift", Value::Bool(feature.hotkey_shift())),
            ]),
        );
    }
    if feature.hotkey_allow_extra_modifiers() {
        json.insert("hotkeyAllowExtraModifiers".into(), Value::Bool(true));
    }
    if feature.capture_target_scope() != "Auto" {
        json.insert(
            "captureTargetScope".into(),
            Value::String(feature.capture_target_scope().to_string()),
        );
    }
    if feature.require_scoped_target_foreground() {
        json.insert("requireScopedTargetForeground".into(), Value::Bool(true));
    }
    if feature.trigger_run_without_target_foreground() {
        json.insert(
            "triggerRunWithoutTargetForeground".into(),
            Value::Bool(true),
        );
    }
    if !feature.group_id().is_empty() {
        json.insert(
            "groupId".into(),
            Value::String(feature.group_id().to_string()),
        );
    }
    if let Some(animations) = trigger_to_value(feature.trigger_list_animations()) {
        json.insert("triggerListAnimations".into(), animations);
    }
    Value::Object(json)
}

fn feature_from_value(value: &Value, frame: Option<TargetFrame>) -> Result<Feature, String> {
    let json = value
        .as_object()
        .ok_or_else(|| "feature is not an object".to_string())?;
    let mut feature = Feature::new(string_or(json, "name", "새 기능"));
    if json.contains_key("id") {
        feature.set_id(string_or(json, "id", feature.id()));
    }
    feature.set_enabled(bool_or(json, "enabled", true));
    feature.set_run_mode(FeatureRunMode::from_str_lossy(str_or(
        json,
        "runMode",
        "RepeatCount",
    )));
    feature.set_repeat_count(number_or(json, "repeatCount", 1)?);
    feature.set_infinite_exit_after_consecutive_misses(i64_or(
        json,
        "infiniteExitAfterConsecutiveMisses",
        0,
    ));
    feature.set_user_input_interrupt(user_input_from_str(str_or(
        json,
        "userInputInterrupt",
        "Stop",
    )));
    feature.set_pointer_visual_feedback(bool_or(json, "pointerVisualFeedback", true));
    feature.set_restore_mouse_position_on_end(bool_or(json, "restoreMousePositionOnEnd", false));
    feature.set_lock_mouse_to_screen_center_during_run(bool_or(
        json,
        "lockMouseToScreenCenterDuringRun",
        false,
    ));
    feature.set_lock_mouse_to_current_position_during_run(bool_or(
        json,
        "lockMouseToCurrentPositionDuringRun",
        false,
    ));
    feature.set_lock_mouse_during_first_loop_count(i64_or(
        json,
        "lockMouseDuringFirstLoopCount",
        0,
    ));
    feature.set_unlock_mouse_on_block_failure_count(i64_or(
        json,
        "unlockMouseOnBlockFailureCount",
        1,
    ));
    feature.set_roi_correction(bool_or(json, "roiCorrection", false));
    feature.set_roi_correction_expand_percent(i64_or(json, "roiCorrectionExpandPercent", 110));
    feature.set_edit_first_template_roi_on_start(bool_or(
        json,
        "editFirstTemplateRoiOnStart",
        false,
    ));
    feature.set_trigger_cooldown_ms(i64_or(json, "triggerCooldownMs", 1000));
    feature.set_loop_interval_random_range(bool_or(json, "loopIntervalRandomRange", false));
    feature.set_loop_interval_ms(i64_or(json, "loopIntervalMs", 0));
    feature.set_loop_interval_min_ms(i64_or(json, "loopIntervalMinMs", 0));
    feature.set_loop_interval_max_ms(i64_or(json, "loopIntervalMaxMs", 0));
    if let Some(hotkey) = json.get("hotkey").and_then(Value::as_object) {
        feature.set_hotkey(
            i64_or(hotkey, "virtualKey", 0),
            bool_or(hotkey, "ctrl", false),
            bool_or(hotkey, "alt", false),
            bool_or(hotkey, "shift", false),
        );
    } else {
        feature.set_hotkey(0, false, false, false);
    }
    feature.set_hotkey_allow_extra_modifiers(bool_or(json, "hotkeyAllowExtraModifiers", false));
    feature.set_capture_target_scope(capture_scope_from_str(str_or(
        json,
        "captureTargetScope",
        "Auto",
    )));
    feature.set_require_scoped_target_foreground(bool_or(
        json,
        "requireScopedTargetForeground",
        false,
    ));
    feature.set_trigger_run_without_target_foreground(bool_or(
        json,
        "triggerRunWithoutTargetForeground",
        false,
    ));
    if json.contains_key("groupId") {
        feature.set_group_id(string_or(json, "groupId", ""));
    } else {
        feature.set_group_id("");
    }
    if let Some(animations) = json.get("triggerListAnimations") {
        feature.set_trigger_list_animations(trigger_from_value(animations));
    }
    if let Some(workflow) = json.get("workflow") {
        *feature.workflow_mut() = workflow_from_value(workflow, frame)?;
    } else {
        feature.workflow_mut().blocks.clear();
        feature.workflow_mut().loop_regions.clear();
    }
    Ok(feature)
}

fn object<const N: usize>(fields: [(&str, Value); N]) -> Value {
    Value::Object(
        fields
            .into_iter()
            .map(|(key, value)| (key.to_string(), value))
            .collect(),
    )
}

fn number_or(object: &Map<String, Value>, key: &str, default: i64) -> Result<i64, String> {
    match object.get(key) {
        None => Ok(default),
        Some(value) => value
            .as_i64()
            .or_else(|| value.as_f64().map(|number| number as i64))
            .ok_or_else(|| format!("{key} is not a number")),
    }
}

fn i64_or(object: &Map<String, Value>, key: &str, default: i64) -> i64 {
    object
        .get(key)
        .and_then(|value| {
            value
                .as_i64()
                .or_else(|| value.as_f64().map(|number| number as i64))
        })
        .unwrap_or(default)
}

fn bool_or(object: &Map<String, Value>, key: &str, default: bool) -> bool {
    object.get(key).and_then(Value::as_bool).unwrap_or(default)
}

fn str_or<'a>(object: &'a Map<String, Value>, key: &str, default: &'a str) -> &'a str {
    object.get(key).and_then(Value::as_str).unwrap_or(default)
}

fn string_or(object: &Map<String, Value>, key: &str, default: &str) -> String {
    str_or(object, key, default).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::workflow::{Block, ClickBlock, KeyPressBlock, TextBlock, WaitBlock};

    fn roundtrip(text: &str, frame: Option<TargetFrame>) -> (Project, Value) {
        let loaded = project_from_str(text, LoadOptions { roi_frame: frame }).unwrap();
        let saved = project_to_value(&loaded);
        let again = project_from_value(&saved, LoadOptions { roi_frame: None }).unwrap();
        assert_eq!(loaded, again);
        (loaded, saved)
    }

    #[test]
    fn defaults_are_omitted_and_legacy_aliases_load() {
        let (project, saved) = roundtrip(
            r#"{
                "version": 1,
                "targetWindowTitle": "Game",
                "features": [{
                    "id": "feature-1",
                    "name": "사냥",
                    "runMode": "Toggle",
                    "repeatCount": 0,
                    "workflow": [
                        {"type": "Comment", "message": "메모"},
                        {"type": "Wait", "ms": 7},
                        {"type": "Click", "button": "XButton2", "action": "MoveOnly", "ctrl": true},
                        {"type": "KeyPress", "useMainKey": false, "shiftAction": "Down"},
                        {"type": "Loop"},
                        {"type": "ImageFind", "templates": ["a.png", ""], "threshold": 0.85}
                    ]
                }]
            }"#,
            None,
        );
        let feature = project.feature_at(0).unwrap();
        assert_eq!(feature.run_mode(), FeatureRunMode::RepeatCount);
        assert_eq!(feature.repeat_count(), 1);
        assert_eq!(feature.workflow().blocks.len(), 5);
        assert!(
            matches!(&feature.workflow().blocks[0], Block::Text(TextBlock { text }) if text == "메모")
        );
        assert!(matches!(
            &feature.workflow().blocks[1],
            Block::Wait(WaitBlock { ms: 5, .. })
        ));
        assert!(matches!(
            &feature.workflow().blocks[2],
            Block::Click(ClickBlock { button, action, ctrl: true, .. }) if button == "Forward" && action == "MoveOnly"
        ));
        assert!(matches!(
            &feature.workflow().blocks[3],
            Block::KeyPress(KeyPressBlock { use_main_key: false, shift_action, .. }) if shift_action == "Down"
        ));
        let feature_json = &saved["features"][0];
        assert!(feature_json.get("hotkey").is_none());
        assert!(feature_json.get("userInputInterrupt").is_none());
        assert!(feature_json.get("triggerCooldownMs").is_none());
        assert!(feature_json["workflow"].is_array());
        assert!(feature_json["workflow"][2].get("action").is_some());
        assert!(feature_json["workflow"][3].get("virtualKey").is_none());
        assert!(feature_json["workflow"][4].get("multiScale").is_none());
        assert_eq!(
            feature_json["workflow"][4]["templates"],
            serde_json::json!(["a.png"])
        );
    }

    #[test]
    fn pixel_roi_migrates_with_the_target_frame_and_loop_regions_roundtrip() {
        let frame = TargetFrame {
            x: 100,
            y: 50,
            width: 1000,
            height: 500,
        };
        let (project, saved) = roundtrip(
            r#"{
                "version": 1,
                "featureGroups": [{"id": "group-1", "name": "그룹"}],
                "features": [
                    {"id": "b", "groupId": "group-1", "workflow": []},
                    {"id": "a", "groupId": "group-1", "workflow": {
                        "blocks": [{
                            "type": "ImageFind",
                            "customRegionsAnchoredToTargetWindow": true,
                            "customRegions": [{"x": 200, "y": 100, "width": 200, "height": 100}],
                            "searchArea": "CustomRegion"
                        }],
                        "loopRegions": [{
                            "id": "loop-1",
                            "startBlock": 1,
                            "endBlock": 1,
                            "exitCondition": "DetectionFailed",
                            "detectionMissLimit": 3
                        }]
                    }}
                ]
            }"#,
            Some(frame),
        );
        assert_eq!(project.feature_at(0).unwrap().id(), "b");
        assert_eq!(project.feature_at(1).unwrap().id(), "a");
        let Block::ImageFind(image) = &project.feature_at(1).unwrap().workflow().blocks[0] else {
            panic!("image")
        };
        assert_eq!(image.custom_regions[0].x, 20.0);
        assert_eq!(image.custom_regions[0].y, 20.0);
        assert_eq!(image.search_area, "CustomRegion");
        assert_eq!(
            project.feature_at(1).unwrap().workflow().loop_regions[0].detection_miss_limit,
            3
        );
        assert_eq!(
            saved["features"][1]["workflow"]["loopRegions"][0]["detectionMissLimit"],
            3
        );
        assert_eq!(
            saved["features"][1]["workflow"]["blocks"][0]["customRegions"][0]["x"].as_f64(),
            Some(20.0)
        );
    }

    #[test]
    fn optional_feature_fields_and_bad_version() {
        let (project, saved) = roundtrip(
            r##"{
                "version": 1,
                "features": [{
                    "id": "f",
                    "runMode": "Hold",
                    "userInputInterrupt": "Pause",
                    "triggerCooldownMs": 1500,
                    "loopIntervalMs": 12,
                    "roiCorrectionExpandPercent": 112,
                    "captureTargetScope": "SubOnly",
                    "hotkey": {"virtualKey": 81, "ctrl": false, "alt": true, "shift": false},
                    "triggerListAnimations": {"watch": {"style": "PulseRing", "accentColor": "#ABCDEF"}},
                    "workflow": []
                }]
            }"##,
            None,
        );
        let feature = project.feature_at(0).unwrap();
        assert_eq!(feature.user_input_interrupt(), "Pause");
        assert_eq!(feature.trigger_cooldown_ms(), 1000);
        assert_eq!(feature.loop_interval_ms(), 10);
        assert_eq!(feature.roi_correction_expand_percent(), 110);
        assert_eq!(feature.capture_target_scope(), "SubOnly");
        assert_eq!(feature.hotkey_virtual_key(), 81);
        assert!(feature.hotkey_alt());
        assert_eq!(feature.trigger_list_animations().watch.style, "PulseRing");
        assert_eq!(
            feature
                .trigger_list_animations()
                .watch
                .accent_color
                .as_deref(),
            Some("#abcdef")
        );
        assert!(saved["features"][0].get("triggerCooldownMs").is_none());
        assert_eq!(saved["features"][0]["loopIntervalMs"], 10);
        assert!(saved["features"][0]
            .get("roiCorrectionExpandPercent")
            .is_none());
        assert!(
            project_from_str(r#"{"version": 2, "features": []}"#, LoadOptions::default()).is_err()
        );
    }
}
