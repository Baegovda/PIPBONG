use std::collections::BTreeMap;

use serde_json::{Map, Value};

use crate::feature::{new_id, snap_poll_ms, snap_roi_expand, snap_wait_ms};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TargetFrame {
    pub x: i64,
    pub y: i64,
    pub width: i64,
    pub height: i64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Workflow {
    pub blocks: Vec<Block>,
    pub loop_regions: Vec<LoopRegion>,
}

impl Default for Workflow {
    fn default() -> Self {
        Self {
            blocks: Vec::new(),
            loop_regions: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct LoopRegion {
    pub id: String,
    pub start_index: i64,
    pub end_index: i64,
    pub exit_condition: String,
    pub detection_miss_limit: i64,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Block {
    Wait(WaitBlock),
    Text(TextBlock),
    KeyPress(KeyPressBlock),
    Click(ClickBlock),
    ImageFind(ImageFindBlock),
}

#[derive(Debug, Clone, PartialEq)]
pub struct WaitBlock {
    pub ms: i64,
    pub min_ms: i64,
    pub max_ms: i64,
    pub random_range: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TextBlock {
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeyPressBlock {
    pub virtual_key: i64,
    pub action: String,
    pub use_main_key: bool,
    pub ctrl_action: String,
    pub alt_action: String,
    pub shift_action: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClickBlock {
    pub target: String,
    pub x: i64,
    pub y: i64,
    pub last_match_relative_offset: bool,
    pub button: String,
    pub action: String,
    pub count: i64,
    pub use_client_coordinates: bool,
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Region {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

impl Region {
    fn zero() -> Self {
        Self {
            x: 0.0,
            y: 0.0,
            width: 0.0,
            height: 0.0,
        }
    }

    fn full() -> Self {
        Self {
            x: 0.0,
            y: 0.0,
            width: 100.0,
            height: 100.0,
        }
    }

    fn valid_percent(&self) -> bool {
        self.width > 0.0 && self.height > 0.0
    }

    fn valid_pixels(&self) -> bool {
        self.width >= 2.0 && self.height >= 2.0
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct ImageFindBlock {
    pub templates: Vec<String>,
    pub template_labels: BTreeMap<String, String>,
    pub template_match_mode: String,
    pub template_color_mode: String,
    pub threshold: f64,
    pub multi_scale: bool,
    pub min_scale: f64,
    pub max_scale: f64,
    pub poll_interval_ms: i64,
    pub search_area: String,
    pub custom_region: Region,
    pub custom_regions: Vec<Region>,
    pub percent_region: Region,
    pub roi_correction: bool,
    pub roi_correction_expand_percent: i64,
    pub return_to_previous: bool,
    pub return_to_previous_miss_limit: i64,
    pub retry_after_next: bool,
    pub remember_multi_match_positions: bool,
    pub match_pointer_feedback: Option<PointerFeedback>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct PointerFeedback {
    pub display_duration_ms: i64,
    pub animation_speed: f64,
    pub shape: i64,
    pub color: String,
    pub core_color: Option<String>,
    pub ring_color: Option<String>,
    pub success_core_color: String,
    pub success_ring_color: String,
    pub miss_core_color: String,
    pub miss_ring_color: String,
    pub core_size: i64,
    pub max_expand_radius: i64,
    pub ring_count: i64,
    pub ring_thickness: i64,
    pub max_alpha: i64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct TriggerState {
    pub style: String,
    pub accent_color: Option<String>,
    pub speed: f64,
    pub show_sonar_ripples: bool,
    pub show_radar_sweep: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct TriggerAnimations {
    pub watch: TriggerState,
    pub cooldown: TriggerState,
    pub action: TriggerState,
}

impl Default for TriggerAnimations {
    fn default() -> Self {
        Self {
            watch: TriggerState {
                style: "SonarRadar".into(),
                accent_color: None,
                speed: 1.0,
                show_sonar_ripples: true,
                show_radar_sweep: true,
            },
            cooldown: TriggerState {
                style: "CountdownText".into(),
                accent_color: None,
                speed: 1.0,
                show_sonar_ripples: true,
                show_radar_sweep: true,
            },
            action: TriggerState {
                style: "DefaultPrism".into(),
                accent_color: None,
                speed: 1.0,
                show_sonar_ripples: true,
                show_radar_sweep: true,
            },
        }
    }
}

impl TriggerAnimations {
    pub fn clamped(mut self) -> Self {
        clamp_trigger_state(&mut self.watch, "watch");
        clamp_trigger_state(&mut self.cooldown, "cooldown");
        clamp_trigger_state(&mut self.action, "action");
        self
    }
}

impl Default for ImageFindBlock {
    fn default() -> Self {
        Self {
            templates: Vec::new(),
            template_labels: BTreeMap::new(),
            template_match_mode: "Any".into(),
            template_color_mode: "Auto".into(),
            threshold: 0.85,
            multi_scale: false,
            min_scale: 0.9,
            max_scale: 1.1,
            poll_interval_ms: 200,
            search_area: "TargetWindow".into(),
            custom_region: Region::zero(),
            custom_regions: Vec::new(),
            percent_region: Region::full(),
            roi_correction: false,
            roi_correction_expand_percent: 110,
            return_to_previous: false,
            return_to_previous_miss_limit: 1,
            retry_after_next: false,
            remember_multi_match_positions: false,
            match_pointer_feedback: None,
        }
    }
}

pub fn block_to_value(block: &Block) -> Value {
    match block {
        Block::Wait(block) => object([
            ("type", Value::String("Wait".into())),
            ("ms", json_i64(block.ms)),
            ("minMs", json_i64(block.min_ms)),
            ("maxMs", json_i64(block.max_ms)),
            ("randomRange", Value::Bool(block.random_range)),
        ]),
        Block::Text(block) => {
            let mut map = Map::new();
            map.insert("type".into(), Value::String("Text".into()));
            if !block.text.is_empty() {
                map.insert("text".into(), Value::String(block.text.clone()));
            }
            Value::Object(map)
        }
        Block::KeyPress(block) => {
            let mut map = Map::new();
            map.insert("type".into(), Value::String("KeyPress".into()));
            if !block.use_main_key {
                map.insert("useMainKey".into(), Value::Bool(false));
            } else {
                map.insert("virtualKey".into(), json_i64(block.virtual_key));
                map.insert("action".into(), Value::String(block.action.clone()));
            }
            write_modifier(&mut map, "ctrlAction", &block.ctrl_action);
            write_modifier(&mut map, "altAction", &block.alt_action);
            write_modifier(&mut map, "shiftAction", &block.shift_action);
            Value::Object(map)
        }
        Block::Click(block) => {
            let mut map = Map::new();
            map.insert("type".into(), Value::String("Click".into()));
            map.insert("target".into(), Value::String(block.target.clone()));
            map.insert("x".into(), json_i64(block.x));
            map.insert("y".into(), json_i64(block.y));
            map.insert("button".into(), Value::String(block.button.clone()));
            map.insert("count".into(), json_i64(block.count));
            map.insert(
                "useClientCoordinates".into(),
                Value::Bool(block.use_client_coordinates),
            );
            if block.action != "Tap" {
                map.insert("action".into(), Value::String(block.action.clone()));
            }
            if block.last_match_relative_offset {
                map.insert("lastMatchRelativeOffset".into(), Value::Bool(true));
            }
            if block.ctrl {
                map.insert("ctrl".into(), Value::Bool(true));
            }
            if block.alt {
                map.insert("alt".into(), Value::Bool(true));
            }
            if block.shift {
                map.insert("shift".into(), Value::Bool(true));
            }
            Value::Object(map)
        }
        Block::ImageFind(block) => image_find_to_value(block),
    }
}

pub fn block_from_value(
    value: &Value,
    frame: Option<TargetFrame>,
) -> Result<Option<Block>, String> {
    let object = value
        .as_object()
        .ok_or_else(|| "block is not an object".to_string())?;
    let type_name = object.get("type").and_then(Value::as_str).unwrap_or("");
    match type_name {
        "Comment" | "Text" => Ok(Some(Block::Text(TextBlock {
            text: string_or(object, "text", str_or(object, "message", "")),
        }))),
        "Wait" => Ok(Some(Block::Wait(WaitBlock {
            ms: snap_wait_ms(i64_or(object, "ms", 500)),
            min_ms: snap_wait_ms(i64_or(object, "minMs", 0)),
            max_ms: snap_wait_ms(i64_or(object, "maxMs", 0)),
            random_range: bool_or(object, "randomRange", false),
        }))),
        "KeyPress" => Ok(Some(Block::KeyPress(KeyPressBlock {
            use_main_key: bool_or(object, "useMainKey", true),
            virtual_key: i64_or(object, "virtualKey", 0x20),
            action: key_action(str_or(object, "action", "Tap")),
            ctrl_action: modifier_action(object, "ctrlAction"),
            alt_action: modifier_action(object, "altAction"),
            shift_action: modifier_action(object, "shiftAction"),
        }))),
        "Click" => Ok(Some(Block::Click(ClickBlock {
            target: click_target(str_or(object, "target", "LastMatch")),
            x: i64_or(object, "x", 0),
            y: i64_or(object, "y", 0),
            last_match_relative_offset: bool_or(object, "lastMatchRelativeOffset", false),
            button: mouse_button(str_or(object, "button", "Left")),
            action: click_action(str_or(object, "action", "Tap")),
            count: i64_or(object, "count", 1),
            use_client_coordinates: bool_or(object, "useClientCoordinates", true),
            ctrl: bool_or(object, "ctrl", false),
            alt: bool_or(object, "alt", false),
            shift: bool_or(object, "shift", false),
        }))),
        "ImageFind" => Ok(Some(Block::ImageFind(image_find_from_value(
            object, frame,
        )?))),
        _ => Ok(None),
    }
}

pub fn workflow_to_value(workflow: &Workflow) -> Value {
    let blocks = Value::Array(workflow.blocks.iter().map(block_to_value).collect());
    if workflow.loop_regions.is_empty() {
        return blocks;
    }
    let mut map = Map::new();
    map.insert("blocks".into(), blocks);
    map.insert(
        "loopRegions".into(),
        Value::Array(
            workflow
                .loop_regions
                .iter()
                .map(loop_region_to_value)
                .collect(),
        ),
    );
    Value::Object(map)
}

pub fn workflow_from_value(value: &Value, frame: Option<TargetFrame>) -> Result<Workflow, String> {
    if let Some(blocks) = value.as_array() {
        return Ok(Workflow {
            blocks: read_blocks(blocks, frame)?,
            loop_regions: Vec::new(),
        });
    }
    let Some(object) = value.as_object() else {
        return Ok(Workflow::default());
    };
    let blocks = object
        .get("blocks")
        .and_then(Value::as_array)
        .map(|blocks| read_blocks(blocks, frame))
        .transpose()?
        .unwrap_or_default();
    let loop_regions = object
        .get("loopRegions")
        .map(read_loop_regions)
        .transpose()?
        .unwrap_or_default();
    let loop_regions = normalize_loop_regions(blocks.len() as i64, loop_regions);
    Ok(Workflow {
        blocks,
        loop_regions,
    })
}

impl Workflow {
    pub fn loop_region_starting_at(&self, block_index: i64) -> Option<&LoopRegion> {
        self.loop_regions
            .iter()
            .find(|region| region.start_index == block_index)
    }
}

/// Same rules as `Workflow::setLoopRegions`: clamp to the block list, drop
/// overlaps, and sort by start index. Empty workflows keep no regions.
pub fn normalize_loop_regions(block_count: i64, regions: Vec<LoopRegion>) -> Vec<LoopRegion> {
    if block_count <= 0 {
        return Vec::new();
    }
    let last = block_count - 1;
    let mut valid = Vec::new();
    for mut region in regions {
        region.start_index = region.start_index.clamp(0, last);
        region.end_index = region.end_index.clamp(region.start_index, last);
        if region.id.is_empty() {
            region.id = new_id();
        }
        let overlaps = valid.iter().any(|existing: &LoopRegion| {
            region.start_index <= existing.end_index && existing.start_index <= region.end_index
        });
        if !overlaps {
            valid.push(region);
        }
    }
    valid.sort_by_key(|region| region.start_index);
    valid
}

fn read_blocks(blocks: &[Value], frame: Option<TargetFrame>) -> Result<Vec<Block>, String> {
    let mut out = Vec::new();
    for block in blocks {
        if let Some(block) = block_from_value(block, frame)? {
            out.push(block);
        }
    }
    Ok(out)
}

fn loop_region_to_value(region: &LoopRegion) -> Value {
    let mut map = Map::new();
    map.insert("id".into(), Value::String(region.id.clone()));
    map.insert("startBlock".into(), json_i64(region.start_index + 1));
    map.insert("endBlock".into(), json_i64(region.end_index + 1));
    map.insert(
        "exitCondition".into(),
        Value::String(region.exit_condition.clone()),
    );
    if region.exit_condition == "DetectionFailed" && region.detection_miss_limit != 1 {
        map.insert(
            "detectionMissLimit".into(),
            json_i64(region.detection_miss_limit),
        );
    }
    Value::Object(map)
}

fn read_loop_regions(value: &Value) -> Result<Vec<LoopRegion>, String> {
    let Some(entries) = value.as_array() else {
        return Ok(Vec::new());
    };
    entries
        .iter()
        .map(|entry| {
            let object = entry
                .as_object()
                .ok_or_else(|| "loop region is not an object".to_string())?;
            let start_block = i64_or(object, "startBlock", 1);
            let end_block = i64_or(object, "endBlock", start_block);
            let start_index = (start_block - 1).max(0);
            let end_index = (end_block - 1).max(start_index);
            let mut id = string_or(object, "id", "");
            if id.is_empty() {
                id = new_id();
            }
            Ok(LoopRegion {
                id,
                start_index,
                end_index,
                exit_condition: exit_condition(str_or(object, "exitCondition", "DetectionFailed")),
                detection_miss_limit: i64_or(object, "detectionMissLimit", 1).max(1),
            })
        })
        .collect()
}

fn image_find_to_value(block: &ImageFindBlock) -> Value {
    let mut regions = block.custom_regions.clone();
    regions.retain(|region| region.valid_percent());
    let mut search_area = block.search_area.clone();
    if regions.iter().any(Region::valid_percent) {
        search_area = "CustomRegion".into();
    } else if search_area == "CustomRegion" {
        search_area = "TargetWindow".into();
    }
    let mut map = Map::new();
    map.insert("type".into(), Value::String("ImageFind".into()));
    map.insert(
        "templates".into(),
        Value::Array(
            block
                .templates
                .iter()
                .filter(|path| !path.is_empty())
                .cloned()
                .map(Value::String)
                .collect(),
        ),
    );
    map.insert(
        "templateMatchMode".into(),
        Value::String(
            if block.template_match_mode == "All" {
                "All"
            } else {
                "Any"
            }
            .into(),
        ),
    );
    map.insert("threshold".into(), json_f64(block.threshold));
    map.insert("pollIntervalMs".into(), json_i64(block.poll_interval_ms));
    map.insert("searchArea".into(), Value::String(search_area));
    map.insert("customRegion".into(), region_value(&block.custom_region));
    map.insert("percentRegion".into(), region_value(&block.percent_region));
    if !regions.is_empty() {
        map.insert(
            "customRegions".into(),
            Value::Array(regions.iter().map(region_value).collect()),
        );
        map.insert(
            "customRegionsAnchoredToTargetWindow".into(),
            Value::Bool(true),
        );
    }
    if block.multi_scale {
        map.insert("multiScale".into(), Value::Bool(true));
    }
    if (block.min_scale - 0.9).abs() > 1e-9 {
        map.insert("minScale".into(), json_f64(block.min_scale));
    }
    if (block.max_scale - 1.1).abs() > 1e-9 {
        map.insert("maxScale".into(), json_f64(block.max_scale));
    }
    if block.roi_correction {
        map.insert("roiCorrection".into(), Value::Bool(true));
    }
    if block.roi_correction_expand_percent != 110 {
        map.insert(
            "roiCorrectionExpandPercent".into(),
            json_i64(block.roi_correction_expand_percent),
        );
    }
    if block.return_to_previous {
        map.insert(
            "returnToPreviousImageFindOnFailure".into(),
            Value::Bool(true),
        );
        if block.return_to_previous_miss_limit != 1 {
            map.insert(
                "returnToPreviousMissLimit".into(),
                json_i64(block.return_to_previous_miss_limit),
            );
        }
    }
    if block.retry_after_next {
        map.insert("retryAfterNextActionOnFailure".into(), Value::Bool(true));
    }
    if block.remember_multi_match_positions {
        map.insert("rememberMultiMatchPositions".into(), Value::Bool(true));
    }
    if block.template_color_mode != "Auto" {
        map.insert(
            "templateColorMode".into(),
            Value::String(block.template_color_mode.clone()),
        );
    }
    if let Some(feedback) = &block.match_pointer_feedback {
        map.insert("matchPointerFeedback".into(), pointer_to_value(feedback));
    }
    if !block.template_labels.is_empty() {
        let labels = block
            .template_labels
            .iter()
            .filter(|(path, label)| {
                block.templates.iter().any(|item| item == *path) && !label.is_empty()
            })
            .map(|(path, label)| (path.clone(), Value::String(label.clone())))
            .collect::<Map<_, _>>();
        if !labels.is_empty() {
            map.insert("templateLabels".into(), Value::Object(labels));
        }
    }
    Value::Object(map)
}

fn image_find_from_value(
    object: &Map<String, Value>,
    frame: Option<TargetFrame>,
) -> Result<ImageFindBlock, String> {
    let mut block = ImageFindBlock::default();
    if let Some(templates) = object.get("templates").and_then(Value::as_array) {
        block.templates = templates
            .iter()
            .filter_map(Value::as_str)
            .filter(|path| !path.is_empty())
            .map(str::to_string)
            .collect();
    }
    block.template_match_mode = if str_or(object, "templateMatchMode", "Any") == "All" {
        "All"
    } else {
        "Any"
    }
    .into();
    block.threshold = f64_or(object, "threshold", 0.85);
    block.multi_scale = bool_or(object, "multiScale", false);
    block.min_scale = f64_or(object, "minScale", 0.9);
    block.max_scale = f64_or(object, "maxScale", 1.1);
    block.poll_interval_ms = snap_poll_ms(i64_or(object, "pollIntervalMs", 200));
    block.search_area = search_area(str_or(object, "searchArea", "TargetWindow"));
    let anchored = bool_or(object, "customRegionsAnchoredToTargetWindow", false);
    if let Some(regions) = object.get("customRegions").and_then(Value::as_array) {
        for region in regions {
            let Some(region_object) = region.as_object() else {
                continue;
            };
            block
                .custom_regions
                .push(import_region(region_object, anchored, frame));
        }
    }
    block.custom_regions.retain(Region::valid_percent);
    if block.custom_regions.is_empty() {
        if let Some(legacy) = object.get("customRegion").and_then(Value::as_object) {
            let legacy = read_region(legacy);
            if legacy.valid_pixels() {
                block
                    .custom_regions
                    .push(physical_to_percent(&legacy, frame));
            }
        }
    }
    block.custom_regions.retain(Region::valid_percent);
    if let Some(region) = object.get("percentRegion").and_then(Value::as_object) {
        block.percent_region = read_region(region);
    }
    if block.search_area == "ScreenPercent" && block.percent_region.valid_percent() {
        block.custom_regions.push(block.percent_region.clone());
        block.search_area = "CustomRegion".into();
    }
    if block.custom_regions.iter().any(Region::valid_percent) {
        block.search_area = "CustomRegion".into();
    } else if block.search_area == "CustomRegion" {
        block.search_area = "TargetWindow".into();
    }
    block.roi_correction = bool_or(object, "roiCorrection", false);
    block.roi_correction_expand_percent =
        snap_roi_expand(i64_or(object, "roiCorrectionExpandPercent", 110));
    block.return_to_previous = bool_or(object, "returnToPreviousImageFindOnFailure", false);
    block.return_to_previous_miss_limit = i64_or(object, "returnToPreviousMissLimit", 1).max(1);
    block.retry_after_next = bool_or(object, "retryAfterNextActionOnFailure", false);
    block.remember_multi_match_positions = bool_or(object, "rememberMultiMatchPositions", false);
    block.template_color_mode = match str_or(object, "templateColorMode", "Auto") {
        "Grayscale" => "Grayscale",
        "Color" => "Color",
        _ => "Auto",
    }
    .into();
    if let Some(feedback) = object
        .get("matchPointerFeedback")
        .and_then(Value::as_object)
    {
        block.match_pointer_feedback = Some(pointer_from_value(feedback));
    }
    if let Some(labels) = object.get("templateLabels").and_then(Value::as_object) {
        for (path, label) in labels {
            if let Some(label) = label.as_str() {
                if !label.is_empty() && block.templates.iter().any(|item| item == path) {
                    block
                        .template_labels
                        .insert(path.clone(), label.to_string());
                }
            }
        }
    }
    Ok(block)
}

fn import_region(
    region: &Map<String, Value>,
    anchored: bool,
    frame: Option<TargetFrame>,
) -> Region {
    let parsed = read_region(region);
    if anchored || looks_like_pixels(&parsed) {
        if looks_like_pixels(&parsed) {
            pixel_offset_to_percent(&parsed, frame)
        } else {
            parsed
        }
    } else {
        physical_to_percent(&parsed, frame)
    }
}

fn looks_like_pixels(region: &Region) -> bool {
    region.width > 100.0 || region.height > 100.0 || region.x > 100.0 || region.y > 100.0
}

fn pixel_offset_to_percent(offset: &Region, frame: Option<TargetFrame>) -> Region {
    let Some(frame) = frame else {
        return Region::zero();
    };
    if frame.width <= 0 || frame.height <= 0 || offset.width <= 0.0 || offset.height <= 0.0 {
        return Region::zero();
    }
    Region {
        x: offset.x * 100.0 / frame.width as f64,
        y: offset.y * 100.0 / frame.height as f64,
        width: offset.width * 100.0 / frame.width as f64,
        height: offset.height * 100.0 / frame.height as f64,
    }
}

fn physical_to_percent(physical: &Region, frame: Option<TargetFrame>) -> Region {
    let Some(frame) = frame else {
        return Region::zero();
    };
    if frame.width <= 0 || frame.height <= 0 || physical.width <= 0.0 || physical.height <= 0.0 {
        return Region::zero();
    }
    Region {
        x: (physical.x - frame.x as f64) * 100.0 / frame.width as f64,
        y: (physical.y - frame.y as f64) * 100.0 / frame.height as f64,
        width: physical.width * 100.0 / frame.width as f64,
        height: physical.height * 100.0 / frame.height as f64,
    }
}

fn pointer_to_value(feedback: &PointerFeedback) -> Value {
    let feedback = clamp_pointer(feedback.clone());
    let mut map = Map::new();
    map.insert(
        "displayDurationMs".into(),
        json_i64(feedback.display_duration_ms),
    );
    map.insert("animationSpeed".into(), json_f64(feedback.animation_speed));
    map.insert("shape".into(), json_i64(feedback.shape));
    map.insert("color".into(), Value::String(feedback.color));
    map.insert("coreSize".into(), json_i64(feedback.core_size));
    map.insert(
        "maxExpandRadius".into(),
        json_i64(feedback.max_expand_radius),
    );
    map.insert("ringCount".into(), json_i64(feedback.ring_count));
    map.insert("ringThickness".into(), json_i64(feedback.ring_thickness));
    map.insert("maxAlpha".into(), json_i64(feedback.max_alpha));
    map.insert(
        "successCoreColor".into(),
        Value::String(feedback.success_core_color),
    );
    map.insert(
        "successRingColor".into(),
        Value::String(feedback.success_ring_color),
    );
    map.insert(
        "missCoreColor".into(),
        Value::String(feedback.miss_core_color),
    );
    map.insert(
        "missRingColor".into(),
        Value::String(feedback.miss_ring_color),
    );
    if let Some(color) = feedback.core_color {
        map.insert("coreColor".into(), Value::String(color));
    }
    if let Some(color) = feedback.ring_color {
        map.insert("ringColor".into(), Value::String(color));
    }
    Value::Object(map)
}

fn pointer_from_value(object: &Map<String, Value>) -> PointerFeedback {
    let defaults = default_pointer();
    let mut feedback = defaults.clone();
    if object.contains_key("displayDurationMs") {
        feedback.display_duration_ms =
            i64_or(object, "displayDurationMs", defaults.display_duration_ms);
    }
    if object.contains_key("animationSpeed") {
        feedback.animation_speed = f64_or(object, "animationSpeed", defaults.animation_speed);
    }
    if object.contains_key("shape") {
        feedback.shape = i64_or(object, "shape", defaults.shape).clamp(0, 3);
    }
    if object.contains_key("color") {
        feedback.color = color_or(object, "color", &defaults.color);
    }
    if object.contains_key("coreColor") {
        feedback.core_color = optional_color(object, "coreColor");
    }
    if object.contains_key("ringColor") {
        feedback.ring_color = optional_color(object, "ringColor");
    }
    if object.contains_key("successCoreColor") {
        feedback.success_core_color =
            color_or(object, "successCoreColor", &defaults.success_core_color);
    }
    if object.contains_key("successRingColor") {
        feedback.success_ring_color =
            color_or(object, "successRingColor", &defaults.success_ring_color);
    }
    if object.contains_key("missCoreColor") {
        feedback.miss_core_color = color_or(object, "missCoreColor", &defaults.miss_core_color);
    }
    if object.contains_key("missRingColor") {
        feedback.miss_ring_color = color_or(object, "missRingColor", &defaults.miss_ring_color);
    }
    if object.contains_key("coreSize") {
        feedback.core_size = i64_or(object, "coreSize", defaults.core_size);
    }
    if object.contains_key("maxExpandRadius") {
        feedback.max_expand_radius = i64_or(object, "maxExpandRadius", defaults.max_expand_radius);
    }
    if object.contains_key("ringCount") {
        feedback.ring_count = i64_or(object, "ringCount", defaults.ring_count);
    }
    if object.contains_key("ringThickness") {
        feedback.ring_thickness = i64_or(object, "ringThickness", defaults.ring_thickness);
    }
    if object.contains_key("maxAlpha") {
        feedback.max_alpha = i64_or(object, "maxAlpha", defaults.max_alpha);
    }
    clamp_pointer(feedback)
}

fn default_pointer() -> PointerFeedback {
    PointerFeedback {
        display_duration_ms: 460,
        animation_speed: 1.0,
        shape: 0,
        color: "#4aa0ff".into(),
        core_color: None,
        ring_color: None,
        success_core_color: "#5af096".into(),
        success_ring_color: "#5af096".into(),
        miss_core_color: "#ff6e78".into(),
        miss_ring_color: "#ff6e78".into(),
        core_size: 4,
        max_expand_radius: 26,
        ring_count: 2,
        ring_thickness: 3,
        max_alpha: 220,
    }
}

fn clamp_pointer(mut feedback: PointerFeedback) -> PointerFeedback {
    feedback.display_duration_ms = feedback.display_duration_ms.clamp(100, 3000);
    feedback.animation_speed = feedback.animation_speed.clamp(0.25, 4.0);
    feedback.shape = feedback.shape.clamp(0, 3);
    if !is_hex(&feedback.color) {
        feedback.color = "#4aa0ff".into();
    }
    let defaults = default_pointer();
    feedback.core_color = feedback.core_color.filter(|color| is_hex(color));
    feedback.ring_color = feedback.ring_color.filter(|color| is_hex(color));
    if !is_hex(&feedback.success_core_color) {
        feedback.success_core_color = defaults.success_core_color;
    }
    if !is_hex(&feedback.success_ring_color) {
        feedback.success_ring_color = defaults.success_ring_color;
    }
    if !is_hex(&feedback.miss_core_color) {
        feedback.miss_core_color = defaults.miss_core_color;
    }
    if !is_hex(&feedback.miss_ring_color) {
        feedback.miss_ring_color = defaults.miss_ring_color;
    }
    feedback.core_size = feedback.core_size.clamp(2, 16);
    feedback.max_expand_radius = feedback.max_expand_radius.clamp(8, 80);
    feedback.ring_count = feedback.ring_count.clamp(0, 4);
    feedback.ring_thickness = feedback.ring_thickness.clamp(1, 8);
    feedback.max_alpha = feedback.max_alpha.clamp(40, 255);
    feedback
}

pub fn trigger_to_value(animations: &TriggerAnimations) -> Option<Value> {
    let defaults = TriggerAnimations::default();
    let mut map = Map::new();
    if let Some(value) = trigger_state_to_value(&animations.watch, &defaults.watch) {
        map.insert("watch".into(), value);
    }
    if let Some(value) = trigger_state_to_value(&animations.cooldown, &defaults.cooldown) {
        map.insert("cooldown".into(), value);
    }
    if let Some(value) = trigger_state_to_value(&animations.action, &defaults.action) {
        map.insert("action".into(), value);
    }
    if map.is_empty() {
        None
    } else {
        Some(Value::Object(map))
    }
}

pub fn trigger_from_value(value: &Value) -> TriggerAnimations {
    let mut animations = TriggerAnimations::default();
    let Some(object) = value.as_object() else {
        return animations;
    };
    if let Some(state) = object.get("watch").and_then(Value::as_object) {
        animations.watch = trigger_state_from_value(state, &animations.watch);
    }
    if let Some(state) = object.get("cooldown").and_then(Value::as_object) {
        animations.cooldown = trigger_state_from_value(state, &animations.cooldown);
    }
    if let Some(state) = object.get("action").and_then(Value::as_object) {
        animations.action = trigger_state_from_value(state, &animations.action);
    }
    animations.clamped()
}

fn trigger_state_to_value(state: &TriggerState, defaults: &TriggerState) -> Option<Value> {
    let mut map = Map::new();
    if state.style != defaults.style {
        map.insert("style".into(), Value::String(state.style.clone()));
    }
    if let Some(color) = &state.accent_color {
        map.insert("accentColor".into(), Value::String(color.clone()));
    }
    if (state.speed - defaults.speed).abs() > 0.001 {
        map.insert("speed".into(), json_f64(state.speed));
    }
    if state.show_sonar_ripples != defaults.show_sonar_ripples {
        map.insert(
            "showSonarRipples".into(),
            Value::Bool(state.show_sonar_ripples),
        );
    }
    if state.show_radar_sweep != defaults.show_radar_sweep {
        map.insert("showRadarSweep".into(), Value::Bool(state.show_radar_sweep));
    }
    if map.is_empty() {
        None
    } else {
        Some(Value::Object(map))
    }
}

fn trigger_state_from_value(object: &Map<String, Value>, defaults: &TriggerState) -> TriggerState {
    let mut state = defaults.clone();
    if let Some(style) = object.get("style").and_then(Value::as_str) {
        state.style = trigger_style(style, &defaults.style);
    }
    state.accent_color = optional_color(object, "accentColor");
    if object.contains_key("speed") {
        state.speed = f64_or(object, "speed", defaults.speed).clamp(0.25, 3.0);
    }
    if object.contains_key("showSonarRipples") {
        state.show_sonar_ripples = bool_or(object, "showSonarRipples", defaults.show_sonar_ripples);
    }
    if object.contains_key("showRadarSweep") {
        state.show_radar_sweep = bool_or(object, "showRadarSweep", defaults.show_radar_sweep);
    }
    state
}

fn clamp_trigger_state(state: &mut TriggerState, phase: &str) {
    state.speed = state.speed.clamp(0.25, 3.0);
    match phase {
        "watch" if state.style == "CountdownText" || state.style == "DefaultPrism" => {
            state.style = "SonarRadar".into()
        }
        "cooldown" if state.style == "DefaultPrism" => state.style = "CountdownText".into(),
        "action" if state.style == "CountdownText" => state.style = "DefaultPrism".into(),
        _ => {}
    }
}

fn trigger_style(value: &str, fallback: &str) -> String {
    match value {
        "SonarRadar" | "StaticBullseye" | "SpinningArc" | "PulseRing" | "CountdownText"
        | "DefaultPrism" => value.to_string(),
        _ => fallback.to_string(),
    }
}

fn write_modifier(map: &mut Map<String, Value>, key: &str, action: &str) {
    if action != "None" {
        map.insert(key.into(), Value::String(action.to_string()));
    }
}

fn modifier_action(object: &Map<String, Value>, key: &str) -> String {
    if !object.contains_key(key) {
        return "None".into();
    }
    match str_or(object, key, "None") {
        "Tap" => "Tap",
        "Down" => "Down",
        "Up" => "Up",
        _ => "None",
    }
    .into()
}

fn key_action(value: &str) -> String {
    match value {
        "Down" => "Down",
        "Up" => "Up",
        _ => "Tap",
    }
    .into()
}

fn click_action(value: &str) -> String {
    match value {
        "MoveOnly" => "MoveOnly",
        "Down" => "Down",
        "Up" => "Up",
        _ => "Tap",
    }
    .into()
}

fn click_target(value: &str) -> String {
    match value {
        "Fixed" => "Fixed",
        "CurrentPosition" => "CurrentPosition",
        _ => "LastMatch",
    }
    .into()
}

fn mouse_button(value: &str) -> String {
    match value {
        "Right" => "Right",
        "Middle" => "Middle",
        "Back" | "XButton1" => "Back",
        "Forward" | "XButton2" => "Forward",
        "WheelUp" => "WheelUp",
        "WheelDown" => "WheelDown",
        _ => "Left",
    }
    .into()
}

fn search_area(value: &str) -> String {
    match value {
        "FullScreen" => "FullScreen",
        "CustomRegion" => "CustomRegion",
        "ScreenPercent" => "ScreenPercent",
        _ => "TargetWindow",
    }
    .into()
}

fn exit_condition(value: &str) -> String {
    match value {
        "DetectionSucceeded" => "DetectionSucceeded",
        "LastMatchSuccess" => "LastMatchSuccess",
        "LastMatchFailed" => "LastMatchFailed",
        _ => "DetectionFailed",
    }
    .into()
}

fn region_value(region: &Region) -> Value {
    object([
        ("x", json_number(region.x)),
        ("y", json_number(region.y)),
        ("width", json_number(region.width)),
        ("height", json_number(region.height)),
    ])
}

fn read_region(object: &Map<String, Value>) -> Region {
    Region {
        x: f64_or(object, "x", 0.0),
        y: f64_or(object, "y", 0.0),
        width: f64_or(object, "width", 0.0),
        height: f64_or(object, "height", 0.0),
    }
}

fn json_number(value: f64) -> Value {
    if value.fract() == 0.0 && value.abs() < (i64::MAX as f64) {
        json_i64(value as i64)
    } else {
        json_f64(value)
    }
}

fn object<const N: usize>(fields: [(&str, Value); N]) -> Value {
    Value::Object(
        fields
            .into_iter()
            .map(|(key, value)| (key.to_string(), value))
            .collect(),
    )
}

fn json_i64(value: i64) -> Value {
    Value::Number(value.into())
}

fn json_f64(value: f64) -> Value {
    Value::Number(serde_json::Number::from_f64(value).unwrap_or_else(|| 0.into()))
}

fn i64_or(object: &Map<String, Value>, key: &str, default: i64) -> i64 {
    object.get(key).and_then(as_i64).unwrap_or(default)
}

fn f64_or(object: &Map<String, Value>, key: &str, default: f64) -> f64 {
    object.get(key).and_then(Value::as_f64).unwrap_or(default)
}

fn bool_or(object: &Map<String, Value>, key: &str, default: bool) -> bool {
    object.get(key).and_then(Value::as_bool).unwrap_or(default)
}

fn str_or<'a>(object: &'a Map<String, Value>, key: &str, default: &'a str) -> &'a str {
    object.get(key).and_then(Value::as_str).unwrap_or(default)
}

fn string_or(object: &Map<String, Value>, key: &str, default: &str) -> String {
    object
        .get(key)
        .and_then(Value::as_str)
        .unwrap_or(default)
        .to_string()
}

fn as_i64(value: &Value) -> Option<i64> {
    value
        .as_i64()
        .or_else(|| value.as_u64().and_then(|number| i64::try_from(number).ok()))
        .or_else(|| value.as_f64().map(|number| number as i64))
}

fn optional_color(object: &Map<String, Value>, key: &str) -> Option<String> {
    object
        .get(key)
        .and_then(Value::as_str)
        .and_then(normalize_color)
}

fn color_or(object: &Map<String, Value>, key: &str, fallback: &str) -> String {
    optional_color(object, key).unwrap_or_else(|| fallback.to_string())
}

fn normalize_color(value: &str) -> Option<String> {
    let hex = value.strip_prefix('#').unwrap_or(value);
    if hex.len() == 6 && hex.chars().all(|ch| ch.is_ascii_hexdigit()) {
        Some(format!("#{}", hex.to_ascii_lowercase()))
    } else {
        None
    }
}

fn is_hex(value: &str) -> bool {
    normalize_color(value).as_deref() == Some(value)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn overlapping_loop_regions_follow_set_loop_regions() {
        let workflow = workflow_from_value(
            &json!({
                "blocks": [{"type": "Wait"}, {"type": "Wait"}, {"type": "Wait"}],
                "loopRegions": [
                    {"id": "a", "startBlock": 1, "endBlock": 2, "exitCondition": "DetectionFailed"},
                    {"id": "b", "startBlock": 2, "endBlock": 3, "exitCondition": "DetectionFailed"},
                    {"id": "c", "startBlock": 5, "endBlock": 9, "exitCondition": "LastMatchSuccess"}
                ]
            }),
            None,
        )
        .unwrap();
        assert_eq!(workflow.loop_regions.len(), 2);
        assert_eq!(workflow.loop_regions[0].id, "a");
        assert_eq!(workflow.loop_regions[0].start_index, 0);
        assert_eq!(workflow.loop_regions[0].end_index, 1);
        assert_eq!(workflow.loop_regions[1].id, "c");
        assert_eq!(workflow.loop_regions[1].start_index, 2);
        assert_eq!(workflow.loop_regions[1].end_index, 2);
    }
}
