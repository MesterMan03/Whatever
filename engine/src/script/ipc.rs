fn default_true() -> bool {
    true
}

use crate::mods::ModManifest;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TouchPhase {
    Began,
    Moved,
    Stationary,
    Ended,
    Cancelled,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TouchInput {
    pub id: i32,
    pub phase: TouchPhase,
    pub position: [f32; 2],
    pub delta: [f32; 2],
    pub pressure: f32,
    pub pen: bool,
}

/// Dimensions and safe insets are in the same logical space as PointerInput.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Viewport {
    pub width: f32,
    pub pixel_ratio: f32,
    pub refresh_rate: Option<f32>,
    pub insets: [f32; 4],
    pub os: String,
    pub web: bool,
    pub touch: bool,
    pub mouse: bool,
    pub keyboard: bool,
    pub gamepad: bool,
    pub haptics: bool,
    pub microphone: bool,
}

impl Viewport {
    pub fn native(width: u32, height: u32, pixel_ratio: f32, refresh_rate: Option<f32>) -> Self {
        let xbox = cfg!(target_vendor = "uwp");
        Self {
            width: width as f32 * 720. / height.max(1) as f32,
            pixel_ratio,
            refresh_rate,
            insets: [0.; 4],
            os: if xbox { "xbox" } else { std::env::consts::OS }.to_owned(),
            web: false,
            touch: false,
            mouse: !xbox,
            keyboard: true,
            gamepad: true,
            haptics: true,
            microphone: true,
        }
    }
}

/// Optional viewport-relative pointer and text input. Kept separate from
/// captured mouse motion so legacy scripts never see menu clicks as gameplay.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct PointerInput {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub pixel_height: u32,
    pub secondary: bool,
    pub middle: bool,
    pub inside: bool,
    pub down: bool,
    pub pressed: bool,
    pub released: bool,
    pub scroll: f32,
    pub text: String,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum InputMode {
    #[default]
    Default,
    Pointer,
    Text,
    Game,
}

// --- Mod manifest DTO (flat shape matching the TypeScript ModManifest type) ---

#[derive(Debug, Clone, Serialize)]
pub struct ModManifestDto {
    pub id: String,
    pub sides: Vec<crate::runtime::RuntimeMode>,
    pub name: String,
    pub version: String,
    pub description: String,
    pub authors: Vec<String>,
    pub license: String,
    pub dependencies: HashMap<String, String>,
    pub load_order: LoadOrderDto,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub script: Option<ScriptConfigDto>,
}

#[derive(Debug, Clone, Serialize)]
pub struct LoadOrderDto {
    pub after: Vec<String>,
    pub before: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ScriptConfigDto {
    pub entry: Option<String>,
    pub client: Option<String>,
    pub server: Option<String>,
    pub sdk: Option<String>,
    pub runtime: String,
}

impl From<&ModManifest> for ModManifestDto {
    fn from(m: &ModManifest) -> Self {
        ModManifestDto {
            id: m.meta.id.clone(),
            sides: m.meta.sides.clone(),
            name: m.meta.name.clone(),
            version: m.meta.version.clone(),
            description: m.meta.description.clone(),
            authors: m.meta.authors.clone(),
            license: m.meta.license.clone(),
            dependencies: m.dependencies.clone(),
            load_order: LoadOrderDto {
                after: m.load_order.after.clone(),
                before: m.load_order.before.clone(),
            },
            script: m.script.as_ref().map(|s| ScriptConfigDto {
                entry: s.entry.clone(),
                client: s.client.clone(),
                server: s.server.clone(),
                sdk: s.sdk.clone(),
                runtime: s.runtime.clone(),
            }),
        }
    }
}

// --- Engine → Script messages ---

#[derive(Debug, Clone, Serialize)]
#[serde(tag = "type")]
#[allow(dead_code)]
pub enum EngineMessage {
    Suspending,
    Resumed,
    Performance {
        sample: Box<crate::runtime::TickTimings>,
    },
    SceneLoaded {
        request_id: String,
        scene: Option<crate::scene::LoadedScene>,
        error: Option<String>,
    },
    PhysicsResponse {
        request_id: String,
        result: Option<serde_json::Value>,
        error: Option<String>,
    },
    PhysicsEvent {
        event: serde_json::Value,
    },
    NetworkEvent {
        #[serde(flatten)]
        payload: serde_json::Value,
    },
    NetworkResponse {
        request_id: String,
        result: Option<serde_json::Value>,
        error: Option<String>,
    },
    Init {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        viewport: Option<Viewport>,
        initial_scene: Option<crate::scene::LoadedScene>,
        mod_id: String,
        engine_version: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        game_version: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        build_number: Option<u32>,
        mode: crate::runtime::RuntimeMode,
    },
    Frame {
        delta_seconds: f32,
        frame_number: u64,
    },
    Input {
        keys_pressed: Vec<String>,
        mouse_delta: [f32; 2],
    },
    Tick {
        tick_number: u64,
        delta_seconds: f64,
        keys_pressed: Vec<String>,
        mouse_delta: [f32; 2],
        mouse_captured: bool,
        #[serde(default = "default_true")]
        focused: bool,
        #[serde(default)]
        console_open: bool,
        mouse_buttons: Box<[String]>,
        mouse_buttons_pressed: Box<[String]>,
        #[serde(default)]
        mouse_buttons_released: Box<[String]>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pointer: Option<PointerInput>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        touches: Vec<TouchInput>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        viewport: Option<Viewport>,
        controllers: crate::gamepad::ControllerInput,
    },
    AssetResponse {
        request_id: String,
        path: String,
        data_base64: Option<String>,
        error: Option<String>,
    },
    TextResponse {
        request_id: String,
        text: Option<String>,
        error: Option<String>,
    },
    FileResponse {
        request_id: String,
        data_base64: Option<String>,
        error: Option<String>,
    },
    ModListResponse {
        request_id: String,
        mods: Vec<ModManifestDto>,
    },
    ModGetResponse {
        request_id: String,
        manifest: Option<Box<ModManifestDto>>,
        error: Option<String>,
    },
    ModMessageReceived {
        source_mod_id: String,
        request_id: Option<String>,
        payload: serde_json::Value,
    },
    ModMessageReplyDelivered {
        request_id: String,
        error: Option<String>,
        payload: serde_json::Value,
    },
    EntityCreateFailed {
        request_id: String,
        error: String,
    },
    EntityCreated {
        request_id: String,
        entity_id: String,
    },
    Shutdown {
        exit_code: i32,
    },
    AudioLoaded {
        request_id: String,
        audio_id: String,
        duration_ms: Option<u64>,
        sample_rate: u32,
        channels: u16,
        error: Option<String>,
    },
    AudioState {
        request_id: String,
        audio_id: String,
        position_ms: u64,
        volume: f32,
        speed: f32,
        is_playing: bool,
        is_looping: bool,
        error: Option<String>,
    },
    AudioClose {
        audio_id: String,
    },
    CommandInvoke {
        request_id: String,
        command_path: Vec<String>,
        args: Vec<serde_json::Value>,
    },
    ArgSuggestRequest {
        request_id: String,
        command_path: Vec<String>,
        arg_index: usize,
        current: String,
    },
}

// --- Script → Engine messages ---

#[derive(Debug, Clone, Deserialize)]
#[serde(tag = "type")]
pub enum ScriptMessage {
    PrefabSpawn {
        request_id: String,
        path: String,
    },
    SceneLoad {
        request_id: String,
        path: String,
    },
    PhysicsRequest {
        request_id: String,
        request: serde_json::Value,
    },
    NetworkRequest {
        request_id: String,
        request: serde_json::Value,
    },
    Subscribe {
        events: Vec<String>,
    },
    AssetRequest {
        request_id: String,
        path: String,
    },
    Log {
        level: String,
        message: String,
    },
    Rumble {
        id: String,
        low: f32,
        high: f32,
        duration_ms: u32,
    },
    SetInputMode {
        mode: InputMode,
    },
    EditText {
        #[serde(skip)]
        owner: String,
        request_id: String,
        text: String,
        max_length: u32,
    },
    CloseWindow,
    SetWindowTitle {
        title: String,
    },
    FileWrite {
        #[serde(default)]
        atomic: bool,
        request_id: String,
        path: String,
        data_base64: String,
    },
    FileWriteText {
        atomic: bool,
        request_id: String,
        path: String,
        data: String,
    },
    FileRead {
        request_id: String,
        path: String,
    },
    FileList {
        #[serde(default)]
        directories: bool,
        request_id: String,
        path: String,
    },
    FileDelete {
        request_id: String,
        path: String,
    },
    ModListRequest {
        request_id: String,
    },
    ModGetRequest {
        request_id: String,
        mod_id: String,
    },
    ModMessageSend {
        target_mod_id: String,
        request_id: Option<String>,
        payload: serde_json::Value,
    },
    ModMessageCancel {
        request_id: String,
    },
    ModMessageReply {
        request_id: String,
        payload: serde_json::Value,
    },
    RegisterCommand {
        name: String,
        description: String,
        subcommands: Vec<CommandNodeSpec>,
        args: Vec<ArgSpecDto>,
        #[serde(default)]
        has_handler: bool,
    },
    CommandResponse {
        request_id: String,
        output: Vec<String>,
        error: Option<String>,
    },
    ArgSuggestResponse {
        request_id: String,
        suggestions: Vec<String>,
    },
    EntityClone {
        request_id: String,
        entity_id: String,
        #[serde(default = "default_true")]
        recursive: bool,
        enabled: Option<bool>,
    },
    EntitySetInterpolation {
        entity_id: String,
        enabled: bool,
    },
    EntitySetEnabled {
        entity_id: String,
        enabled: bool,
    },
    EntityCreate {
        request_id: String,
    },
    EntityDestroy {
        entity_id: String,
    },
    EntityMove {
        entity_id: String,
        position: [f32; 3],
    },
    /// Attach or detach a parent. `parent_id = None` detaches the entity from its current parent.
    EntitySetParent {
        entity_id: String,
        parent_id: Option<String>,
    },
    EntityTagAdd {
        entity_id: String,
        tag: String,
    },
    EntityTagRemove {
        entity_id: String,
        tag: String,
    },
    ComponentPatch {
        entity_id: String,
        component_type: String,
        data: serde_json::Value,
    },
    ComponentSet {
        entity_id: String,
        component_type: String,
        data: serde_json::Value,
    },
    /// Fire-and-forget: removes a component from an entity.
    ComponentRemove {
        entity_id: String,
        component_type: String,
    },
    SetPresentation {
        #[serde(default)]
        upscaler: crate::renderer::Upscaler,
        render_scale: f32,
        sharpness: f32,
        frame_generation: bool,
    },
    ResetPresentation,
    SetWindowSize {
        width: u32,
        height: u32,
    },
    SetWindowMode {
        mode: String,
    },
    AudioSequence {
        request_id: String,
        audio_id: String,
        program: serde_json::Value,
        play: bool,
        volume: f32,
        speed: f32,
        loop_: bool,
        close_strategy: String,
    },
    AudioLoad {
        #[serde(default)]
        seek_ms: u64,
        request_id: String,
        audio_id: String,
        path: String,
        play: bool,
        volume: f32,
        speed: f32,
        loop_: bool,
        close_strategy: String,
    },
    AudioPlay {
        request_id: String,
        audio_id: String,
        volume: Option<f32>,
        speed: Option<f32>,
    },
    AudioPause {
        request_id: String,
        audio_id: String,
    },
    AudioStop {
        audio_id: String,
    },
    AudioSeekTo {
        request_id: String,
        audio_id: String,
        position_ms: u64,
    },
    AudioSeek {
        request_id: String,
        audio_id: String,
        offset_ms: i64,
    },
    AudioSetLoop {
        audio_id: String,
        loop_: bool,
    },
    AudioQuery {
        request_id: String,
        audio_id: String,
    },
    SetTickRate {
        ticks_per_second: f64,
    },
    SetFpsCap {
        fps: Option<f64>,
    },
    SetVsync {
        enabled: bool,
    },
    /// Set the main camera entity.  The entity must have a `core:camera`
    /// component and a `core:transform` component to be used as a camera.
    /// Pass an empty string to clear the camera (black screen).
    SetMainCamera {
        entity_id: String,
    },
}

#[derive(Debug, Clone, Deserialize)]
pub struct CommandNodeSpec {
    pub name: String,
    pub description: String,
    pub subcommands: Vec<CommandNodeSpec>,
    pub args: Vec<ArgSpecDto>,
    #[serde(default)]
    pub has_handler: bool,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ArgSpecDto {
    pub name: String,
    #[serde(rename = "type")]
    pub arg_type: String,
    #[serde(default)]
    pub required: bool,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub has_suggest: bool,
}
