mod composition;
mod hostile;
mod jcy_inventory;
mod navigation;
pub(crate) use jcy_inventory::configured_preset as configured_inventory_preset;
#[cfg(target_os = "windows")]
pub(crate) use jcy_inventory::preset_available as inventory_preset_available;
mod party_loot;
mod scene_shortcuts;
use crate::audio::{decode_flac, encode_flac, resample_interleaved_i32};
use d2r_audio_protocol::catalog::{
    is_timed_scene, marker_sort_key, AreaCatalogEntry, AreaCatalogFile, LocationKind,
    TelemetryMarker, AREA_CATALOG_FILE_NAME, MAX_AREA_ID, RUNE_COUNT, TRAVINCAL_AREA_ID,
};
use d2r_audio_protocol::item_catalog::{
    catalog_file as build_item_catalog_file, default_tracked_categories,
    normalize_tracked_categories, selected_item_definitions, ItemCatalogEntry,
    SupportedItemDefinition, CATEGORY_RUNES, ITEM_CATALOG_FILE_NAME,
};
use d2r_audio_protocol::protocol::{
    detect_markers, embed_marker, interleaved_i32_to_mono, MarkerConfig, MIN_SAMPLE_RATE,
    PROTOCOL_VERSION,
};
use d2r_audio_protocol::rune_data;
use encoding_rs::{Encoding, GB18030, UTF_16BE, UTF_16LE, WINDOWS_1252};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

const MINIMAL_MOD_NAME: &str = "D2RAudioTelemetry";
const AUDIO_MOD_SUFFIX: &str = "AudioTelemetry";
pub const AUDIO_MOD_RECIPE_VERSION: u32 = 27;
// Hub accepts r26 as an additive source for compatible feature groups.
const MIN_SOURCE_RECIPE_VERSION: u32 = 26;
pub const AUDIO_TELEMETRY_FEATURE_ID: &str = "audio_telemetry";
pub const IN_GAME_ROOM_TOOLS_FEATURE_ID: &str = "in_game_room_tools";
pub const AUTO_EXIT_ON_DEATH_FEATURE_ID: &str = "auto_exit_on_death";
const AUDIO_TELEMETRY_FEATURE_RECIPE_VERSION: u32 = 10;
const TRAVINCAL_PRESET: &str = "data/hd/env/preset/act3/travincal/travn.json";
const IN_GAME_ROOM_TOOLS_FEATURE_RECIPE_VERSION: u32 = 33;
pub const ESC_NEXT_GAME_FEATURE_ID: &str = "esc_next_game";
const ESC_NEXT_GAME_CAPABILITY: &str = "esc_next_game_v1";
const AUTO_EXIT_ON_DEATH_FEATURE_RECIPE_VERSION: u32 = 1;
const MOD_MANIFEST_FILE_NAME: &str = "d2rhub-mod-manifest.json";
const LEGACY_MANIFEST_FILE_NAME: &str = "audio-telemetry-manifest.json";
const TERROR_IMMEDIATE_ENTRY_CAPABILITY: &str = "terror_zone_immediate_entry_marker_v1";
const AREA_ENTRY_PROBE_CAPABILITY: &str = "area_entry_probe_burst_v1";
const TERROR_ZONE_STATE_CAPABILITY: &str = "terror_zone_state_marker_v1";
const IN_GAME_ROOM_TOOLS_CAPABILITY: &str = "in_game_room_tools_v28";
const AUTO_EXIT_ON_DEATH_CAPABILITY: &str = "auto_exit_on_death_v1";
const UI_LAYOUTS_DIRECTORY: &str = "data/global/ui/layouts";
const HUD_WARNINGS_LAYOUT: &str = "data/global/ui/layouts/HudWarningshd.json";
const LOBBY_BACKGROUND_LAYOUT: &str = "data/global/ui/layouts/lobbybackgroundpanelhd.json";
const LOBBY_RETURN_HINT: &str = "D2RHubLobbyReturnHint";
const PAUSE_LAYOUTS: [&str; 2] = [
    "data/global/ui/layouts/pauselayouthd.json",
    "data/global/ui/layouts/pauselayoutgardenhd.json",
];
const ROOM_TOOLBAR_PANEL: &str = "D2RHubRoomToolbar";
const ROOM_FORM_FOCUS_SINK: &str = "D2RHubRoomFormFocusSink";
const KEYBOARD_GATEWAY_HUB: &str = "D2RHubKeyboardGatewayHub";
const KEYBOARD_CREATE_GATEWAY: &str = "D2RHubKeyboardCreateGateway";
const KEYBOARD_JOIN_GATEWAY: &str = "D2RHubKeyboardJoinGateway";
const ROOM_TOOL_BUTTON_SCALE: f64 = 0.30;
const ROOM_TOOL_BUTTON_Y: i64 = 12;
const ROOM_TOOL_NEXT_X: i64 = -1_040;
const ROOM_TOOL_CREATE_X: i64 = -760;
const ROOM_TOOL_JOIN_X: i64 = -480;
const ROOM_TOOL_TOOLTIP_OFFSET_Y: i64 = 267;
const QUICK_RECREATE_ARM_PANEL: &str = "D2RHubQuickRecreateArm";
const QUICK_RECREATE_ESC_ARM_PANEL: &str = "D2RHubQuickRecreateEscArm";
const QUICK_RECREATE_PANEL: &str = "D2RHubQuickRecreate";
const COMMIT_CREATE_GAME_PANEL: &str = "D2RHubCommitCreateGame";
const COMMIT_JOIN_GAME_PANEL: &str = "D2RHubCommitJoinGame";
const IN_GAME_CREATE_FORM: &str = "D2RHubInGameCreateGame";
const IN_GAME_JOIN_FORM: &str = "D2RHubInGameJoinGame";
const QUICK_RECREATE_DOUBLE_CLICK_WINDOW_SECONDS: f64 = 0.5;
const ROOM_TRANSITION_OPEN_PAUSE_DELAY_SECONDS: f64 = 0.01;
const ROOM_TRANSITION_EXIT_DELAY_SECONDS: f64 = 0.05;
// Quick recreate and room forms queue exit, action and cleanup at the same
// deadline in child order; this is not a server exit acknowledgement.
const ROOM_TRANSITION_COMMIT_DELAY_SECONDS: f64 = ROOM_TRANSITION_EXIT_DELAY_SECONDS;
const ROOM_TRANSITION_CLOSE_DELAY_SECONDS: f64 = ROOM_TRANSITION_EXIT_DELAY_SECONDS;
const YOU_DIED_LAYOUT: &str = "data/global/ui/layouts/youdiedmodalhd.json";
const AUTO_EXIT_ON_DEATH_PANEL: &str = "D2RHubAutoExitOnDeath";
const AUTO_EXIT_ON_DEATH_LAUNCHER: &str = "D2RHubAutoExitOnDeathLauncher";
const AUTO_EXIT_ON_DEATH_TRIGGER_DELAY: f64 = 0.01;
const AUTO_EXIT_ON_DEATH_COMMIT_DELAY: f64 = 0.1;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AudioModBuildMode {
    Minimal,
    #[default]
    Augment,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AudioAreaCoverage {
    None,
    #[default]
    CountessRoute,
    AllAreas,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BuildAudioModRequest {
    #[serde(default)]
    pub build_mode: AudioModBuildMode,
    #[serde(default)]
    pub source_directory: Option<String>,
    #[serde(default)]
    pub game_directory: Option<String>,
    #[serde(default)]
    pub area_coverage: AudioAreaCoverage,
    /// Marker categories included in the generated Mod.
    #[serde(default = "default_tracked_categories")]
    pub tracked_categories: Vec<String>,
    pub output_directory: Option<String>,
    /// Optional output Mod name. It becomes both the outer directory and `.mpq` directory name.
    #[serde(default)]
    pub mod_name: Option<String>,
    pub sound_environment_file: Option<String>,
    pub gain_db: Option<f32>,
    /// Add or update the audio telemetry feature group. Existing groups in an augmented Mod are
    /// preserved even when they are not selected.
    #[serde(default = "default_enabled")]
    pub include_audio_telemetry: bool,
    /// Add or update the in-game room tools feature group.
    #[serde(default = "default_enabled")]
    pub include_room_tools: bool,
    /// Leave the current game shortly after the death modal is shown. This is intentionally
    /// opt-in because it changes gameplay flow and cannot prevent a death that already occurred.
    #[serde(default)]
    pub include_auto_exit_on_death: bool,
    /// Independently opt into double-Esc next Hell game.
    #[serde(default)]
    pub include_esc_next_game: bool,
    #[serde(default)]
    pub include_scene_shortcuts: bool,
    #[serde(default)]
    pub include_party_loot: bool,
    #[serde(default)]
    pub include_jcy_inventory: bool,
    #[serde(default)]
    pub nav_dir: Option<PathBuf>,
    #[serde(default)]
    pub inventory_preset: Option<PathBuf>,
    #[serde(default)]
    pub include_hostile_auto_restart: bool,
}

fn default_enabled() -> bool {
    true
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AudioModAsset {
    pub marker: TelemetryMarker,
    pub label: String,
    pub sound: String,
    pub relative_path: String,
    /// Digest of the generated, self-tested FLAC. Older releases omit it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sha256: Option<String>,
    pub source_audio: Option<String>,
    pub preserved_source_audio: bool,
    pub confidence: f32,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ModFeatureGroup {
    pub id: String,
    pub recipe_version: u32,
    /// Stable digest of the installed capability recipe. Runtime activation controls are excluded
    /// and are read from the concrete Mod configuration instead.
    pub fingerprint: String,
    /// True when this build copied the already verified group byte-for-byte from its source Mod.
    #[serde(default)]
    pub reused_from_source: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BuildAudioModReport {
    /// Stable machine-readable manifest identity. Receivers should validate this before trusting
    /// the generated catalogs.
    pub manifest_format: String,
    pub producer: String,
    pub producer_version: String,
    /// Incremented only when an existing generated Mod must be rebuilt to gain required assets.
    pub recipe_version: u32,
    /// Additive feature identifiers help newer consumers explain why a rebuild is recommended.
    pub capabilities: Vec<String>,
    /// Independently versioned feature groups. New groups can be added without forcing unrelated
    /// groups to be rebuilt.
    #[serde(default)]
    pub feature_groups: Vec<ModFeatureGroup>,
    pub generated_at_unix: u64,
    pub protocol_version: u8,
    pub build_mode: AudioModBuildMode,
    pub area_coverage: AudioAreaCoverage,
    pub mod_name: String,
    pub mod_directory: String,
    pub mpq_directory: String,
    pub source_excel_directory: String,
    pub source_mod_copied: bool,
    /// Best-effort source Mod hint for future guided rebuilds. Older manifests omit this field.
    pub source_mod_name: Option<String>,
    pub sound_environment_source: String,
    pub launch_arguments: String,
    pub rune_assets: Vec<AudioModAsset>,
    pub item_assets: Vec<AudioModAsset>,
    pub area_assets: Vec<AudioModAsset>,
    pub terror_assets: Vec<AudioModAsset>,
    pub frontend_assets: Vec<AudioModAsset>,
    pub area_catalog: Vec<AreaCatalogEntry>,
    pub compatibility: Vec<AudioModCompatibility>,
    pub notes: Vec<String>,
}

fn inferred_source_mod_name(source_directory: Option<&str>) -> Option<String> {
    let path = Path::new(source_directory?.trim());
    let leaf = path.file_name()?.to_string_lossy();
    if leaf.to_ascii_lowercase().ends_with(".mpq") {
        path.file_stem()
            .map(|value| value.to_string_lossy().into_owned())
    } else {
        Some(leaf.into_owned())
    }
    .filter(|value| !value.trim().is_empty())
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BuildProgress {
    pub phase: String,
    pub percent: u8,
    pub message: String,
}

impl BuildProgress {
    fn new(phase: &str, percent: u8, message: impl Into<String>) -> Self {
        Self {
            phase: phase.to_string(),
            percent: percent.min(100),
            message: message.into(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AudioModCompatibility {
    pub target: String,
    pub action: String,
    pub detail: String,
}

#[derive(Debug, Clone)]
struct TsvTable {
    headers: Vec<String>,
    rows: Vec<Vec<String>>,
}

impl TsvTable {
    fn parse(name: &str, text: &str) -> Result<Self, String> {
        let normalized = text.strip_prefix('\u{feff}').unwrap_or(text);
        let mut lines = normalized.lines();
        let header = lines
            .next()
            .ok_or_else(|| format!("{name} 是空文件"))?
            .trim_end_matches('\r');
        let headers = header.split('\t').map(str::to_string).collect::<Vec<_>>();
        if headers.is_empty() {
            return Err(format!("{name} 缺少表头"));
        }
        let rows = lines
            .filter_map(|line| {
                let line = line.trim_end_matches('\r');
                (!line.is_empty()).then(|| {
                    let mut row = line.split('\t').map(str::to_string).collect::<Vec<_>>();
                    row.resize(headers.len(), String::new());
                    row.truncate(headers.len());
                    row
                })
            })
            .collect();
        Ok(Self { headers, rows })
    }

    fn column(&self, name: &str) -> Result<usize, String> {
        self.headers
            .iter()
            .position(|header| header.eq_ignore_ascii_case(name))
            .ok_or_else(|| format!("数据表缺少列“{name}”"))
    }

    fn set(&self, row: &mut [String], name: &str, value: impl Into<String>) -> Result<(), String> {
        row[self.column(name)?] = value.into();
        Ok(())
    }

    #[cfg(test)]
    fn get<'a>(&self, row: &'a [String], name: &str) -> Option<&'a str> {
        self.column(name)
            .ok()
            .and_then(|index| row.get(index))
            .map(String::as_str)
    }

    fn row_by(&self, column: &str, value: &str) -> Result<Vec<String>, String> {
        let index = self.column(column)?;
        self.rows
            .iter()
            .find(|row| row[index].eq_ignore_ascii_case(value))
            .cloned()
            .ok_or_else(|| format!("数据表中找不到 {column}={value} 的模板行"))
    }

    fn max_number(&self, column: &str) -> Result<u32, String> {
        let index = self.column(column)?;
        self.rows
            .iter()
            .filter_map(|row| row[index].trim().parse::<u32>().ok())
            .max()
            .ok_or_else(|| format!("列“{column}”中没有有效数字"))
    }

    fn to_text(&self) -> String {
        let mut output = String::new();
        output.push_str(&self.headers.join("\t"));
        output.push_str("\r\n");
        for row in &self.rows {
            output.push_str(&row.join("\t"));
            output.push_str("\r\n");
        }
        output
    }
}

#[derive(Debug)]
struct SourceLayout {
    excel: PathBuf,
    mpq: Option<PathBuf>,
}

#[derive(Debug)]
struct ResolvedTextFile {
    text: String,
    source: String,
    from_source_mod: bool,
}

#[derive(Debug, Clone)]
struct SoundDefinition {
    marker: TelemetryMarker,
    group: SoundAssetGroup,
    sound: String,
    relative_path: String,
    source_filename: Option<String>,
    source_gain: f32,
    output_root: &'static str,
}

#[derive(Debug, Clone)]
struct AreaAmbienceSource {
    filename: String,
    source_gain: f32,
}

fn inherit_travincal_area_ambience(
    mpq_directory: &Path,
    storage: Option<&crate::game_storage::Storage>,
) -> Result<(), String> {
    let local = mpq_directory.join(TRAVINCAL_PRESET);
    let text = if local.is_file() {
        read_utf8(&local)?
    } else {
        let Some(game) = storage else {
            return Ok(());
        };
        match game.read(&casc_path(TRAVINCAL_PRESET)) {
            Ok(bytes) => {
                String::from_utf8(bytes).map_err(|e| format!("{TRAVINCAL_PRESET}: {e}"))?
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            Err(e) => return Err(format!("{TRAVINCAL_PRESET}: {e}")),
        }
    };
    // Lightweight presets can be intentionally empty and already inherit area audio.
    if text.trim_start_matches('\u{feff}').trim().is_empty() {
        return Ok(());
    }
    let mut preset = parse_json_value(&text).map_err(|e| format!("{TRAVINCAL_PRESET}: {e}"))?;
    if preset.get("type").and_then(|v| v.as_str()) == Some("Preset")
        && preset.get("entities").is_none()
    {
        // Lightweight HubMods omit the optional entity list entirely.
        return Ok(());
    }
    let entities = preset["entities"]
        .as_array_mut()
        .ok_or_else(|| format!("{TRAVINCAL_PRESET} 的 entities 必须为数组"))?;
    let mut changed = false;
    for entity in entities {
        if let Some(components) = entity.get_mut("components").and_then(|v| v.as_array_mut()) {
            let before = components.len();
            components.retain(|component| {
                !(component["type"] == "AudioEnvironmentOverrideComponent"
                    && component["overrideEnvironment"] == "ESOUNDENVIRON_KURAST_INDOOR_TEMPLE")
            });
            changed |= before != components.len();
        }
    }
    if changed {
        write_file(
            &local,
            serde_json::to_vec(&preset).map_err(|e| e.to_string())?,
        )?;
    }
    Ok(())
}

fn patch_sound_environ_and_levels(
    mut environments: TsvTable,
    mut levels: TsvTable,
    areas: &[AreaCatalogEntry],
) -> Result<(TsvTable, TsvTable), String> {
    let level_id = levels.column("Id")?;
    let level_environment = levels.column("SoundEnv")?;
    let environment_index = environments.column("Index")?;
    let mut next_index = environments.max_number("Index")? + 1;
    let area_lookup = areas
        .iter()
        .map(|area| (area.area_id, area))
        .collect::<HashMap<_, _>>();

    for level_row in &mut levels.rows {
        let Some(area_id) = level_row[level_id].trim().parse::<u32>().ok() else {
            continue;
        };
        if !area_lookup.contains_key(&area_id) {
            continue;
        }
        let original_id = level_row[level_environment].trim();
        let mut row = environments
            .rows
            .iter()
            .find(|row| row[environment_index].trim() == original_id)
            .cloned()
            .ok_or_else(|| {
                format!(
                    "soundenviron.txt 缺少 levels.txt Area {area_id} 使用的 Index={original_id}"
                )
            })?;
        environments.set(
            &mut row,
            "Handle",
            format!("ESOUNDENVIRON_AUDIO_TELEMETRY_A{area_id}"),
        )?;
        environments.set(&mut row, "Index", next_index.to_string())?;
        let sound = format!("audio_telemetry_a{area_id}");
        for column in [
            "Day Ambience",
            "HD Day Ambience",
            "Night Ambience",
            "HD Night Ambience",
        ] {
            environments.set(&mut row, column, &sound)?;
        }
        environments.rows.push(row);
        level_row[level_environment] = next_index.to_string();
        next_index += 1;
    }

    Ok((environments, levels))
}
fn resolve_area_ambience_source(
    sounds: &TsvTable,
    sound_name: &str,
) -> Result<AreaAmbienceSource, String> {
    let sound_column = sounds.column("Sound")?;
    let filename_column = sounds.column("FileName")?;
    let volume_max_column = sounds.column("Volume Max")?;
    let redirect_column = sounds.column("Redirect").ok();
    let mut current = sound_name.to_string();
    for _ in 0..8 {
        let row = sounds
            .rows
            .iter()
            .find(|row| row[sound_column].eq_ignore_ascii_case(&current))
            .ok_or_else(|| format!("sounds.txt 缺少持续环境音 {current}"))?;
        if let Some(redirect) = redirect_column
            .and_then(|index| row.get(index))
            .map(String::as_str)
            .filter(|value| !value.trim().is_empty())
        {
            current = redirect.to_string();
            continue;
        }
        let volume_max = row[volume_max_column]
            .trim()
            .parse::<f32>()
            .map_err(|error| {
                format!(
                    "持续环境音 {current} 的 Volume Max 不是有效数字 {:?}: {error}",
                    row[volume_max_column]
                )
            })?;
        if !volume_max.is_finite() || !(0.0..=255.0).contains(&volume_max) {
            return Err(format!(
                "持续环境音 {current} 的 Volume Max 必须位于 0-255，收到 {volume_max}"
            ));
        }
        return Ok(AreaAmbienceSource {
            filename: row[filename_column].clone(),
            source_gain: volume_max / 255.0,
        });
    }
    Err(format!("持续环境音 {sound_name} 的 Redirect 链超过 8 层"))
}
fn collect_area_ambience_sources(
    levels: &TsvTable,
    environments: &TsvTable,
    sounds: &TsvTable,
    areas: &[AreaCatalogEntry],
) -> Result<HashMap<u32, AreaAmbienceSource>, String> {
    let level_id = levels.column("Id")?;
    let level_environment = levels.column("SoundEnv")?;
    let environment_index = environments.column("Index")?;
    let hd_day = environments.column("HD Day Ambience")?;
    let day = environments.column("Day Ambience")?;
    let hd_night = environments.column("HD Night Ambience")?;
    let night = environments.column("Night Ambience")?;
    let mut output = HashMap::new();
    for area in areas {
        let level = levels
            .rows
            .iter()
            .find(|row| row[level_id].trim() == area.area_id.to_string())
            .ok_or_else(|| format!("levels.txt 缺少 Area {}", area.area_id))?;
        let environment = environments
            .rows
            .iter()
            .find(|row| row[environment_index].trim() == level[level_environment].trim())
            .ok_or_else(|| format!("找不到 Area {} 的 SoundEnv", area.area_id))?;
        let sound_name = [hd_day, day, hd_night, night]
            .into_iter()
            .map(|column| environment[column].trim())
            .find(|value| !value.is_empty())
            .ok_or_else(|| format!("Area {} 没有持续环境音定义", area.area_id))?;
        let source = resolve_area_ambience_source(sounds, sound_name).map_err(|error| {
            format!(
                "无法从 sounds.txt 解析 Area {} 的持续环境音 {sound_name}: {error}",
                area.area_id
            )
        })?;
        output.insert(area.area_id, source);
    }
    Ok(output)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SoundAssetGroup {
    Area,
    Rune,
    Item,
    Frontend,
}

#[derive(Debug, Clone)]
struct RuneStatePlan {
    rune_number: u32,
    original_audio_id: Option<String>,
}

#[derive(Debug, Clone)]
struct ItemStatePlan {
    entry: ItemCatalogEntry,
    original_audio_id: Option<String>,
}

#[derive(Debug)]
struct ResolvedItemEntityAsset {
    document: serde_json::Value,
    source: String,
    asset: String,
    used_baseline_mapping: bool,
    preferred_error: Option<String>,
}

#[derive(Debug)]
struct ResolvedAudioSource {
    // Some Mods intentionally override a game sound with an empty FLAC file.
    // Keep that as silence instead of falling back to the game's original audio.
    path: Option<PathBuf>,
    label: String,
}

struct StagingDirectory {
    path: PathBuf,
    parent: PathBuf,
    prefix: String,
    committed: bool,
}

impl StagingDirectory {
    fn create(output_parent: &Path, mod_name: &str) -> Result<Self, String> {
        std::fs::create_dir_all(output_parent).map_err(|error| {
            format!("创建 Mod 输出目录失败 {}: {error}", output_parent.display())
        })?;
        let parent = std::fs::canonicalize(output_parent).map_err(|error| {
            format!("解析 Mod 输出目录失败 {}: {error}", output_parent.display())
        })?;
        let prefix = format!(".{mod_name}.building-");
        let path = parent.join(format!("{prefix}{}", uuid::Uuid::new_v4()));
        std::fs::create_dir(&path)
            .map_err(|error| format!("创建临时 Mod 目录失败 {}: {error}", path.display()))?;
        Ok(Self {
            path,
            parent,
            prefix,
            committed: false,
        })
    }

    fn commit(mut self, target: &Path) -> Result<(), String> {
        if target.exists() {
            return Err(format!("输出 Mod 已存在，拒绝覆盖: {}", target.display()));
        }
        std::fs::rename(&self.path, target).map_err(|error| {
            format!(
                "提交生成的 Mod 失败 {} -> {}: {error}",
                self.path.display(),
                target.display()
            )
        })?;
        self.committed = true;
        Ok(())
    }
}

impl Drop for StagingDirectory {
    fn drop(&mut self) {
        if self.committed || self.path.parent() != Some(self.parent.as_path()) {
            return;
        }
        if !self
            .path
            .file_name()
            .and_then(|value| value.to_str())
            .is_some_and(|value| value.starts_with(&self.prefix))
        {
            return;
        }
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

fn has_any_excel_file(path: &Path) -> bool {
    ["misc.txt", "sounds.txt", "levels.txt", "soundenviron.txt"]
        .iter()
        .any(|name| path.join(name).is_file())
}

fn is_mpq_directory(path: &Path) -> bool {
    path.is_dir()
        && path
            .extension()
            .and_then(|value| value.to_str())
            .is_some_and(|value| value.eq_ignore_ascii_case("mpq"))
}

fn layout_from_mpq(mpq: PathBuf) -> SourceLayout {
    SourceLayout {
        excel: mpq.join("data/global/excel"),
        mpq: Some(mpq),
    }
}

fn find_source_layout(source: &Path) -> Result<SourceLayout, String> {
    if !source.is_dir() {
        return Err(format!(
            "源 Mod 目录不存在或不是文件夹: {}",
            source.display()
        ));
    }
    if is_mpq_directory(source) {
        return Ok(layout_from_mpq(source.to_path_buf()));
    }

    // A Mod can be called Excel and may ship loose tables beside its MPQ.
    // Backups keep the original inner MPQ name even when the outer name changes.
    let mut mpq_directories = Vec::new();
    for entry in std::fs::read_dir(source)
        .map_err(|error| format!("读取源目录失败 {}: {error}", source.display()))?
    {
        let path = entry
            .map_err(|error| format!("读取源目录项失败 {}: {error}", source.display()))?
            .path();
        if is_mpq_directory(&path) {
            mpq_directories.push(path);
        }
    }
    if let Some(source_name) = source.file_name().and_then(|value| value.to_str()) {
        let original = source_name.rsplit_once("_backup_").and_then(|(name, id)| {
            (id.len() == 32 && id.bytes().all(|c| c.is_ascii_hexdigit())).then_some(name)
        });
        for name in std::iter::once(source_name).chain(original) {
            if let Some(matching) = mpq_directories.iter().find(|path| {
                path.file_stem()
                    .and_then(|value| value.to_str())
                    .is_some_and(|value| value.eq_ignore_ascii_case(name))
            }) {
                return Ok(layout_from_mpq(matching.clone()));
            }
        }
    }
    if let [only] = mpq_directories.as_slice() {
        return Ok(layout_from_mpq(only.clone()));
    }
    if mpq_directories.len() > 1 {
        return Err(format!(
            "{} 中存在多个 .mpq 文件夹，请直接选择需要加工的 .mpq 文件夹",
            source.display()
        ));
    }
    if source.join("data/global/excel").is_dir() {
        return Ok(layout_from_mpq(source.to_path_buf()));
    }
    if has_any_excel_file(source)
        || source
            .file_name()
            .and_then(|value| value.to_str())
            .is_some_and(|value| value.eq_ignore_ascii_case("excel"))
    {
        return Ok(SourceLayout {
            excel: source.to_path_buf(),
            mpq: source
                .ancestors()
                .find(|p| is_mpq_directory(p))
                .map(Path::to_path_buf),
        });
    }
    Err(format!(
        "在 {} 中找不到可加工的 .mpq 文件夹",
        source.display()
    ))
}

fn non_empty_path(value: Option<&str>) -> Option<PathBuf> {
    value
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
}

fn is_game_storage_root(path: &Path) -> bool {
    (path.join("data/.build.config").is_file() || path.join(".build.info").is_file())
        && path.join("Data").is_dir()
}

fn find_game_storage_root(
    explicit_game_directory: Option<&Path>,
    source: Option<&Path>,
    output_parent: &Path,
) -> Option<PathBuf> {
    explicit_game_directory
        .into_iter()
        .chain(source)
        .chain(std::iter::once(output_parent))
        .flat_map(Path::ancestors)
        .find(|candidate| is_game_storage_root(candidate))
        .map(Path::to_path_buf)
}

fn sanitize_mod_name(value: &str) -> String {
    let sanitized = value
        .chars()
        .map(|character| {
            if character.is_ascii_alphanumeric() || matches!(character, '-' | '_') {
                character
            } else {
                '-'
            }
        })
        .collect::<String>()
        .trim_matches('-')
        .to_string();
    if sanitized.is_empty() {
        MINIMAL_MOD_NAME.to_string()
    } else {
        sanitized
    }
}

fn default_mod_name(mode: AudioModBuildMode, layout: Option<&SourceLayout>) -> String {
    match mode {
        AudioModBuildMode::Minimal => MINIMAL_MOD_NAME.to_string(),
        AudioModBuildMode::Augment => layout
            .and_then(|layout| layout.mpq.as_deref())
            .and_then(Path::file_stem)
            .and_then(|value| value.to_str())
            .map(|value| sanitize_mod_name(&format!("{value}-{AUDIO_MOD_SUFFIX}")))
            .unwrap_or_else(|| format!("Mod-{AUDIO_MOD_SUFFIX}")),
    }
}

fn requested_mod_name(
    value: Option<&str>,
    mode: AudioModBuildMode,
    layout: Option<&SourceLayout>,
) -> Result<String, String> {
    let Some(value) = value else {
        return Ok(default_mod_name(mode, layout));
    };
    let value = value.trim();
    if value.is_empty() {
        return Err("--name 不能为空".to_string());
    }
    if value.len() > 128 {
        return Err("--name 不能超过 128 个 ASCII 字符".to_string());
    }
    if !value
        .chars()
        .all(|character| character.is_ascii_alphanumeric() || matches!(character, '-' | '_'))
    {
        return Err("--name 仅允许 ASCII 字母、数字、连字符 (-) 和下划线 (_)".to_string());
    }
    let uppercase = value.to_ascii_uppercase();
    let reserved = matches!(uppercase.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || (uppercase.len() == 4
            && (uppercase.starts_with("COM") || uppercase.starts_with("LPT"))
            && matches!(uppercase.as_bytes()[3], b'1'..=b'9'));
    if reserved {
        return Err(format!("--name 不能使用 Windows 保留名称: {value}"));
    }
    Ok(value.to_string())
}

fn available_mod_name(output_parent: &Path, base_name: &str) -> String {
    if !output_parent.join(base_name).exists() {
        return base_name.to_string();
    }
    (2..10_000)
        .map(|suffix| format!("{base_name}-{suffix}"))
        .find(|candidate| !output_parent.join(candidate).exists())
        .unwrap_or_else(|| format!("{base_name}-{}", uuid::Uuid::new_v4().simple()))
}

fn casc_path(internal_path: &str) -> String {
    let normalized = internal_path.replace('/', "\\");
    if normalized.starts_with("data:") {
        normalized
    } else {
        format!("data:{normalized}")
    }
}

fn read_casc_utf8(
    storage: &crate::game_storage::Storage,
    internal_path: &str,
) -> Result<String, String> {
    let path = casc_path(internal_path);
    let bytes = storage
        .read(&path)
        .map_err(|error| format!("从 D2R CASC 读取失败 {path}: {error}"))?;
    String::from_utf8(bytes).map_err(|error| format!("D2R CASC 文件不是 UTF-8 {path}: {error}"))
}

fn extract_casc_file(
    storage: &crate::game_storage::Storage,
    internal_path: &str,
    target: &Path,
) -> Result<(), String> {
    let path = casc_path(internal_path);
    let bytes = storage
        .read(&path)
        .map_err(|error| format!("从 D2R CASC 提取失败 {path}: {error}"))?;
    write_file(target, bytes)
}

fn extract_minimal_baseline(
    storage: &crate::game_storage::Storage,
    mpq_directory: &Path,
) -> Result<SourceLayout, String> {
    for name in ["misc.txt", "sounds.txt", "levels.txt", "soundenviron.txt"] {
        let internal = format!("data/global/excel/{name}");
        extract_casc_file(
            storage,
            &internal,
            &mpq_directory.join(format!("data/global/excel/{name}")),
        )?;
    }
    extract_casc_file(
        storage,
        "data/hd/items/items.json",
        &mpq_directory.join("data/hd/items/items.json"),
    )?;
    for rune_number in 1..=RUNE_COUNT {
        let rune_name = rune_data::RUNE_NAMES_EN[(rune_number - 1) as usize].to_ascii_lowercase();
        let relative = format!("data/hd/items/misc/rune/{rune_name}_rune.json");
        extract_casc_file(storage, &relative, &mpq_directory.join(&relative))?;
    }
    Ok(SourceLayout {
        excel: mpq_directory.join("data/global/excel"),
        mpq: None,
    })
}

fn read_utf8(path: &Path) -> Result<String, String> {
    std::fs::read_to_string(path).map_err(|error| format!("读取失败 {}: {error}", path.display()))
}

fn decode_without_replacement(encoding: &'static Encoding, bytes: &[u8]) -> Option<String> {
    encoding
        .decode_without_bom_handling_and_without_replacement(bytes)
        .map(|text| text.into_owned())
}

fn likely_utf16_encoding(bytes: &[u8]) -> Option<&'static Encoding> {
    let sample_len = bytes.len().min(1024) & !1;
    if sample_len < 8 {
        return None;
    }
    let pairs = sample_len / 2;
    let even_zeroes = bytes[..sample_len]
        .iter()
        .step_by(2)
        .filter(|&&byte| byte == 0)
        .count();
    let odd_zeroes = bytes[1..sample_len]
        .iter()
        .step_by(2)
        .filter(|&&byte| byte == 0)
        .count();
    if odd_zeroes * 3 >= pairs && even_zeroes * 20 <= pairs {
        Some(UTF_16LE)
    } else if even_zeroes * 3 >= pairs && odd_zeroes * 20 <= pairs {
        Some(UTF_16BE)
    } else {
        None
    }
}

fn contains_cjk(text: &str) -> bool {
    text.chars().any(|character| {
        matches!(
            character as u32,
            0x3400..=0x9fff | 0x20000..=0x2fa1f
        )
    })
}

fn decode_gb18030_source_mod(bytes: &[u8]) -> Option<String> {
    // Legacy Diablo tables may mix GBK text with the raw 0xFF byte used by
    // the game's `ÿc` color controls. 0xFF is not a valid GBK/GB18030 byte,
    // so decode the valid spans and restore that established control byte.
    let mut decoded = String::new();
    let mut start = 0;
    for (index, &byte) in bytes.iter().enumerate() {
        if byte != 0xff {
            continue;
        }
        decoded.push_str(&decode_without_replacement(GB18030, &bytes[start..index])?);
        decoded.push('\u{00ff}');
        start = index + 1;
    }
    decoded.push_str(&decode_without_replacement(GB18030, &bytes[start..])?);
    contains_cjk(&decoded).then_some(decoded)
}

/// Source Mods are commonly saved by spreadsheet editors as UTF-8, UTF-16,
/// GBK/GB18030, or the current Western "ANSI" encoding. Decode those inputs
/// without modifying the source; generated tables are always written as UTF-8.
fn decode_excel_text(bytes: &[u8]) -> Result<String, String> {
    let decoded = if let Some(bytes) = bytes.strip_prefix(&[0xef, 0xbb, 0xbf]) {
        std::str::from_utf8(bytes)
            .map(str::to_owned)
            .map_err(|error| format!("UTF-8 BOM 后的数据无效: {error}"))?
    } else if let Some(bytes) = bytes.strip_prefix(&[0xff, 0xfe]) {
        decode_without_replacement(UTF_16LE, bytes)
            .ok_or_else(|| "UTF-16 LE 文本包含无效字符".to_string())?
    } else if let Some(bytes) = bytes.strip_prefix(&[0xfe, 0xff]) {
        decode_without_replacement(UTF_16BE, bytes)
            .ok_or_else(|| "UTF-16 BE 文本包含无效字符".to_string())?
    } else if let Some(encoding) = likely_utf16_encoding(bytes) {
        decode_without_replacement(encoding, bytes)
            .ok_or_else(|| format!("疑似 {} 文本，但内容无效", encoding.name()))?
    } else if let Ok(text) = std::str::from_utf8(bytes) {
        text.to_owned()
    } else if let Some(text) = decode_gb18030_source_mod(bytes) {
        text
    } else {
        decode_without_replacement(WINDOWS_1252, bytes)
            .ok_or_else(|| "不是受支持的 UTF-8、UTF-16、GBK 或 ANSI 文本".to_string())?
    };
    if decoded.contains('\0') {
        return Err("文本包含 NUL 字节，疑似不是有效的数据表".to_string());
    }
    Ok(decoded
        .strip_prefix('\u{feff}')
        .unwrap_or(&decoded)
        .to_string())
}

fn read_excel_text(path: &Path) -> Result<String, String> {
    let bytes =
        std::fs::read(path).map_err(|error| format!("读取失败 {}: {error}", path.display()))?;
    decode_excel_text(&bytes).map_err(|error| format!("读取文本表失败 {}: {error}", path.display()))
}

fn read_text_with_fallback<F>(
    local_path: &Path,
    fallback_source: String,
    fallback: F,
) -> Result<ResolvedTextFile, String>
where
    F: FnOnce() -> Result<String, String>,
{
    if local_path.is_file() {
        return Ok(ResolvedTextFile {
            text: read_excel_text(local_path)?,
            source: local_path.to_string_lossy().into_owned(),
            from_source_mod: true,
        });
    }
    Ok(ResolvedTextFile {
        text: fallback()?,
        source: fallback_source,
        from_source_mod: false,
    })
}

fn read_excel_with_game_fallback(
    layout: &SourceLayout,
    storage: Option<&crate::game_storage::Storage>,
    game_root: Option<&Path>,
    name: &str,
) -> Result<ResolvedTextFile, String> {
    let local_path = layout.excel.join(name);
    let internal_path = format!("data/global/excel/{name}");
    let fallback_source = format!(
        "CASC:{}:{internal_path}",
        game_root.unwrap_or_else(|| Path::new("?")).display()
    );
    read_text_with_fallback(&local_path, fallback_source, || {
        let storage = storage.ok_or_else(|| {
            format!(
                "源 Mod 缺少 data/global/excel/{name}，且没有可用的 D2R 游戏数据；请在本机游戏目录中运行或显式提供 --game"
            )
        })?;
        read_casc_utf8(storage, &internal_path)
    })
}

fn set_if_present(table: &TsvTable, row: &mut [String], name: &str, value: &str) {
    if let Ok(index) = table.column(name) {
        row[index] = value.to_string();
    }
}

fn copy_directory(source: &Path, target: &Path) -> Result<(), String> {
    std::fs::create_dir_all(target)
        .map_err(|error| format!("创建目录失败 {}: {error}", target.display()))?;
    for entry in std::fs::read_dir(source)
        .map_err(|error| format!("读取源 Mod 失败 {}: {error}", source.display()))?
    {
        let entry = entry.map_err(|error| format!("读取源 Mod 项失败: {error}"))?;
        let source_path = entry.path();
        let target_path = target.join(entry.file_name());
        let file_type = entry
            .file_type()
            .map_err(|error| format!("读取源 Mod 项类型失败 {}: {error}", source_path.display()))?;
        if file_type.is_symlink() {
            return Err(format!(
                "源 Mod 含符号链接/目录联接，拒绝递归复制: {}",
                source_path.display()
            ));
        }
        if file_type.is_dir() {
            copy_directory(&source_path, &target_path)?;
        } else {
            std::fs::copy(&source_path, &target_path).map_err(|error| {
                format!(
                    "复制源 Mod 资源失败 {} -> {}: {error}",
                    source_path.display(),
                    target_path.display()
                )
            })?;
        }
    }
    Ok(())
}

fn write_file(path: &Path, content: impl AsRef<[u8]>) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|error| format!("创建目录失败 {}: {error}", parent.display()))?;
    }
    std::fs::write(path, content).map_err(|error| format!("写入失败 {}: {error}", path.display()))
}

fn room_toolbar_layout() -> serde_json::Value {
    serde_json::json!({
        "type": "TooltipsPanel",
        "name": ROOM_TOOLBAR_PANEL,
        "fields": {
            "priority": 5,
            "anchor": { "x": 1.0 },
            "rect": { "x": -9999, "y": -9999, "scale": 1.0 }
        },
        "children": [
            {
                "type": "ButtonWidget",
                "name": "D2RHubNextGame",
                "fields": {
                    "anchor": { "x": 1.0 },
                    "rect": { "x": ROOM_TOOL_NEXT_X, "y": ROOM_TOOL_BUTTON_Y, "scale": ROOM_TOOL_BUTTON_SCALE },
                    "filename": "FrontEnd\\HD\\Final\\FrontEnd_ButtonLarge",
                    "textString": "下一局",
                    "tooltipString": "左键双击后正常退出当前房间，并用当前角色进入下一局（地狱难度）",
                    "tooltipOffset": { "y": ROOM_TOOL_TOOLTIP_OFFSET_Y },
                    "onClickMessage": format!("PanelManager:OpenPanel:{QUICK_RECREATE_ARM_PANEL}"),
                    "text/style": "$StyleFEButtonText",
                    "pointSize": 56,
                    "textColor": "$FontColorOrange",
                    "hoveredFrame": 3,
                    "disabledFrame": 2,
                    "disabledTint": { "a": 1.0 },
                    "sound": "cursor_launch_game_hd"
                }
            },
            {
                "type": "ButtonWidget",
                "name": "D2RHubCreateGame",
                "fields": {
                    "anchor": { "x": 1.0 },
                    "rect": { "x": ROOM_TOOL_CREATE_X, "y": ROOM_TOOL_BUTTON_Y, "scale": ROOM_TOOL_BUTTON_SCALE },
                    "filename": "FrontEnd\\HD\\Final\\FrontEnd_ButtonLarge",
                    "textString": "创建房间",
                    "tooltipString": "打开创建房间面板；再次点击或按 Esc 关闭",
                    "onClickMessage": "PanelManager:OpenPanel:D2RHubOpenCreateGame",
                    "text/style": "$StyleFEButtonText",
                    "pointSize": 56,
                    "textColor": "$FontColorLightYellow",
                    "hoveredFrame": 3,
                    "disabledFrame": 2,
                    "disabledTint": { "a": 1.0 },
                    "sound": "cursor_select"
                }
            },
            {
                "type": "ButtonWidget",
                "name": "D2RHubJoinGame",
                "fields": {
                    "anchor": { "x": 1.0 },
                    "rect": { "x": ROOM_TOOL_JOIN_X, "y": ROOM_TOOL_BUTTON_Y, "scale": ROOM_TOOL_BUTTON_SCALE },
                    "filename": "FrontEnd\\HD\\Final\\FrontEnd_ButtonLarge",
                    "textString": "加入房间",
                    "tooltipString": "打开加入房间面板；再次点击或按 Esc 关闭",
                    "onClickMessage": "PanelManager:OpenPanel:D2RHubOpenJoinGame",
                    "text/style": "$StyleFEButtonText",
                    "pointSize": 56,
                    "textColor": "$FontColorLightYellow",
                    "hoveredFrame": 3,
                    "disabledFrame": 2,
                    "disabledTint": { "a": 1.0 },
                    "sound": "cursor_select"
                }
            }
        ]
    })
}

fn quick_recreate_arm_layout() -> serde_json::Value {
    serde_json::json!({
        "type": "TooltipsPanel",
        "name": QUICK_RECREATE_ARM_PANEL,
        "fields": {
            "priority": 6,
            "anchor": { "x": 1.0 },
            "rect": { "x": -9999, "y": -9999, "scale": 1.0 }
        },
        "children": [
            {
                "type": "ButtonWidget",
                "name": "D2RHubArmedNextGame",
                "fields": {
                    "anchor": { "x": 1.0 },
                    "rect": { "x": ROOM_TOOL_NEXT_X, "y": ROOM_TOOL_BUTTON_Y, "scale": ROOM_TOOL_BUTTON_SCALE },
                    "filename": "FrontEnd\\HD\\Final\\FrontEnd_ButtonLarge",
                    "textString": "下一局",
                    "tooltipString": "左键双击后正常退出当前房间，并用当前角色进入下一局（地狱难度）",
                    "tooltipOffset": { "y": ROOM_TOOL_TOOLTIP_OFFSET_Y },
                    "onClickMessage": format!("PanelManager:OpenPanel:{QUICK_RECREATE_PANEL}"),
                    "text/style": "$StyleFEButtonText",
                    "pointSize": 56,
                    "textColor": "$FontColorOrange",
                    "hoveredFrame": 3,
                    "disabledFrame": 2,
                    "disabledTint": { "a": 1.0 },
                    "sound": "cursor_launch_game_hd"
                }
            },
            {
                "type": "TimerWidget",
                "name": "D2RHubQuickRecreateArmTimeout",
                "fields": {
                    "time": QUICK_RECREATE_DOUBLE_CLICK_WINDOW_SECONDS,
                    "message": format!("PanelManager:ClosePanel:{QUICK_RECREATE_ARM_PANEL}")
                }
            }
        ]
    })
}

// The first Esc opens PausePanel. Its timer arms this invisible, higher-priority
// Esc receiver for the same 500 ms window as the original Next Game button.
// It has no default focus or mouse hit target, so pause navigation stays available.
fn quick_recreate_esc_arm_layout() -> serde_json::Value {
    serde_json::json!({
        "type": "TooltipsPanel",
        "name": QUICK_RECREATE_ESC_ARM_PANEL,
        "fields": { "priority": 9002 },
        "children": [
            {
                "type": "ButtonWidget",
                "name": "D2RHubEscNextGame",
                "fields": {
                    "rect": { "x": -9999, "y": -9999, "width": 1, "height": 1 },
                    "acceptsEscKeyEverywhere": true,
                    "acceptsReturnKey": false,
                    "focusOnMouseOver": false,
                    "onClickMessage": format!("PanelManager:OpenPanel:{QUICK_RECREATE_PANEL}")
                }
            },
            {
                "type": "TimerWidget",
                "name": "D2RHubEscNextGameTimeout",
                "fields": {
                    "time": QUICK_RECREATE_DOUBLE_CLICK_WINDOW_SECONDS,
                    "message": format!("PanelManager:ClosePanel:{QUICK_RECREATE_ESC_ARM_PANEL}")
                }
            }
        ]
    })
}

fn close_esc_arm_timer() -> serde_json::Value {
    serde_json::json!({
        "type": "TimerWidget",
        "name": "D2RHubCloseEscArm",
        "fields": {
            "time": 0.001,
            "message": format!("PanelManager:ClosePanel:{QUICK_RECREATE_ESC_ARM_PANEL}")
        }
    })
}

fn quick_recreate_layout() -> serde_json::Value {
    serde_json::json!({
        "type": "MainMenuHDPanel",
        "name": QUICK_RECREATE_PANEL,
        "fields": {
            "rect": { "x": -9999, "y": -9999, "scale": 0.01 }
        },
        "children": [
            { "type": "TimerWidget", "name": "D2RHubCloseEscArmBeforeExit",
              "fields": { "time": ROOM_TRANSITION_EXIT_DELAY_SECONDS,
                "message": format!("PanelManager:ClosePanel:{QUICK_RECREATE_ESC_ARM_PANEL}") } },
            close_esc_arm_timer(),
            {
                "type": "TimerWidget",
                "name": "D2RHubQuickRecreateCloseArm",
                "fields": { "time": 0.005, "message": format!("PanelManager:ClosePanel:{QUICK_RECREATE_ARM_PANEL}") }
            },
            {
                "type": "TimerWidget",
                "name": "D2RHubQuickRecreateOpenPause",
                "fields": {
                    "time": ROOM_TRANSITION_OPEN_PAUSE_DELAY_SECONDS,
                    "message": "PanelManager:OpenPanel:PauseLayoutGarden"
                }
            },
            {
                "type": "TimerWidget",
                "name": "D2RHubQuickRecreateExitGame",
                "fields": {
                    "time": ROOM_TRANSITION_EXIT_DELAY_SECONDS,
                    "message": "PausePanelMessage:ExitGame"
                }
            },
            {
                "type": "TimerWidget",
                "name": "D2RHubQuickRecreateAction",
                "fields": {
                    "time": ROOM_TRANSITION_COMMIT_DELAY_SECONDS,
                    "message": "CharacterSelect:LoadCharacter:2"
                }
            },
            {
                "type": "TimerWidget",
                "name": "D2RHubQuickRecreateClose",
                "fields": {
                    "time": ROOM_TRANSITION_CLOSE_DELAY_SECONDS,
                    "message": format!("PanelManager:ClosePanel:{QUICK_RECREATE_PANEL}")
                }
            }
        ]
    })
}

// Queue exit, submit and cleanup at the same deadline, in child order.
const ROOM_SUBMISSION_DELAY_SECONDS: f64 = ROOM_TRANSITION_EXIT_DELAY_SECONDS;

fn room_submission_layout(create: bool) -> serde_json::Value {
    let (panel_name, native_message) = if create {
        (COMMIT_CREATE_GAME_PANEL, "CreateGame:CreateGame")
    } else {
        (COMMIT_JOIN_GAME_PANEL, "JoinGame:JoinGame")
    };
    serde_json::json!({
        "type": "MainMenuHDPanel",
        "name": panel_name,
        "fields": {
            "rect": { "x": -9999, "y": -9999, "scale": 0.01 }
        },
        "children": [
            { "type": "TimerWidget", "name": "D2RHubCloseEscArmBeforeExit",
              "fields": { "time": ROOM_TRANSITION_EXIT_DELAY_SECONDS,
                "message": format!("PanelManager:ClosePanel:{QUICK_RECREATE_ESC_ARM_PANEL}") } },
            close_esc_arm_timer(),
            {
                "type": "TimerWidget",
                "name": "D2RHubRoomSubmissionOpenPause",
                "fields": {
                    "time": ROOM_TRANSITION_OPEN_PAUSE_DELAY_SECONDS,
                    "message": "PanelManager:OpenPanel:PauseLayoutGarden"
                }
            },
            {
                "type": "TimerWidget",
                "name": "D2RHubRoomSubmissionExitGame",
                "fields": {
                    "time": ROOM_TRANSITION_EXIT_DELAY_SECONDS,
                    "message": "PausePanelMessage:ExitGame"
                }
            },
            {
                "type": "TimerWidget",
                "name": "D2RHubRoomSubmissionCommit",
                "fields": {
                    "time": ROOM_SUBMISSION_DELAY_SECONDS,
                    "message": native_message
                }
            },
            {
                "type": "TimerWidget",
                "name": "D2RHubRoomSubmissionClose",
                "fields": {
                    "time": ROOM_SUBMISSION_DELAY_SECONDS,
                    "message": format!("PanelManager:ClosePanel:{panel_name}")
                }
            }
        ]
    })
}

fn room_panel_opener_layout(create: bool) -> serde_json::Value {
    let (name, native_panel, opposite_panel) = if create {
        (
            "D2RHubOpenCreateGame",
            IN_GAME_CREATE_FORM,
            IN_GAME_JOIN_FORM,
        )
    } else {
        ("D2RHubOpenJoinGame", IN_GAME_JOIN_FORM, IN_GAME_CREATE_FORM)
    };
    // Match MDK's stock controller chain. The keyboard gateway opens this
    // controller before D2RHub invokes CfgChat through its F13 secondary
    // binding; the Mod must not add competing alwaysAcceptsKeyInput fields.
    serde_json::json!({
        "type": "Panel",
        "name": name,
        "children": [
            close_esc_arm_timer(),
            {
                "type": "TimerWidget",
                "name": "D2RHubOpenNativeRoomPanel",
                "fields": {
                    "time": 0.1,
                    "message": format!("PanelManager:TogglePanel:{native_panel}")
                }
            },
            {
                "type": "TimerWidget",
                "name": "D2RHubCloseOppositeRoomPanel",
                "fields": {
                    "time": 0.1,
                    "message": format!("PanelManager:ClosePanel:{opposite_panel}")
                }
            },
            {
                "type": "TimerWidget",
                "name": "D2RHubCloseRoomPanelOpener",
                "fields": {
                    "time": 0.1,
                    "message": format!("PanelManager:ClosePanel:{name}")
                }
            }
        ]
    })
}

fn keyboard_room_opener_layout(create: bool) -> serde_json::Value {
    let (name, native_panel, opposite_panel) = if create {
        (
            "D2RHubKeyboardOpenCreate",
            IN_GAME_CREATE_FORM,
            IN_GAME_JOIN_FORM,
        )
    } else {
        (
            "D2RHubKeyboardOpenJoin",
            IN_GAME_JOIN_FORM,
            IN_GAME_CREATE_FORM,
        )
    };
    serde_json::json!({
        "type": "Panel",
        "name": name,
        "children": [
            close_esc_arm_timer(),
            {
                "type": "TimerWidget",
                "name": "D2RHubKeyboardClosePause",
                "fields": {
                    "time": 0.005,
                    "message": "PausePanelMessage:Close"
                }
            },
            {
                "type": "TimerWidget",
                "name": "D2RHubKeyboardOpenNativeRoomPanel",
                "fields": {
                    "time": 0.1,
                    "message": format!("PanelManager:TogglePanel:{native_panel}")
                }
            },
            {
                "type": "TimerWidget",
                "name": "D2RHubKeyboardCloseOppositeRoomPanel",
                "fields": {
                    "time": 0.1,
                    "message": format!("PanelManager:ClosePanel:{opposite_panel}")
                }
            },
            {
                "type": "TimerWidget",
                "name": "D2RHubKeyboardCloseOpener",
                "fields": {
                    "time": 0.1,
                    "message": format!("PanelManager:ClosePanel:{name}")
                }
            }
        ]
    })
}

fn route_pause_buttons_to_keyboard_gateways(
    node: &mut serde_json::Value,
    relative_path: &str,
) -> Result<usize, String> {
    let is_button = node.get("type").and_then(serde_json::Value::as_str) == Some("ButtonWidget");
    // Keep a single Escape action in the rebuilt native pause layout, including
    // when native defaults put a binding on a nested widget.
    if let Some(accepts_esc) = node.pointer_mut("/fields/acceptsEscKeyEverywhere") {
        *accepts_esc = serde_json::json!(false);
    }
    let mut routed = 0;
    if is_button {
        let returns_to_game =
            node.get("name").and_then(serde_json::Value::as_str) == Some("ReturnToGame");
        let fields = node
            .as_object_mut()
            .ok_or_else(|| format!("{relative_path} 的 ButtonWidget 必须是 JSON 对象"))?
            .entry("fields")
            .or_insert_with(|| serde_json::json!({}))
            .as_object_mut()
            .ok_or_else(|| format!("{relative_path} 的 ButtonWidget.fields 必须是 JSON 对象"))?;
        fields.insert(
            "acceptsEscKeyEverywhere".to_string(),
            serde_json::json!(returns_to_game),
        );
        if returns_to_game {
            fields.insert(
                "onClickMessage".to_string(),
                serde_json::json!("PausePanelMessage:Close"),
            );
        }
        let navigation = fields
            .entry("navigation")
            .or_insert_with(|| serde_json::json!({}))
            .as_object_mut()
            .ok_or_else(|| {
                format!("{relative_path} 的 ButtonWidget.fields.navigation 必须是 JSON 对象")
            })?;
        navigation.insert(
            "left".to_string(),
            serde_json::json!({ "name": KEYBOARD_CREATE_GATEWAY }),
        );
        navigation.insert(
            "right".to_string(),
            serde_json::json!({ "name": KEYBOARD_JOIN_GATEWAY }),
        );
        routed += 1;
    }

    if let Some(children) = node.get_mut("children") {
        let children = children
            .as_array_mut()
            .ok_or_else(|| format!("{relative_path} 的 children 必须是 JSON 数组"))?;
        for child in children {
            routed += route_pause_buttons_to_keyboard_gateways(child, relative_path)?;
        }
    }
    Ok(routed)
}

// Cancel the transient Esc receiver before any native menu action (including
// mouse clicks) leaves the pause menu. Otherwise an Esc shortly after returning
// to play could still be mistaken for the second press.
fn wrap_pause_actions(
    mpq_directory: &Path,
    node: &mut serde_json::Value,
    prefix: &str,
    index: &mut usize,
) -> Result<(), String> {
    if node.get("type").and_then(serde_json::Value::as_str) == Some("ButtonWidget") {
        let returns = node.get("name").and_then(serde_json::Value::as_str) == Some("ReturnToGame");
        if let Some(action) = node
            .pointer("/fields/onClickMessage")
            .and_then(serde_json::Value::as_str)
            .map(str::to_owned)
        {
            let panel = if returns {
                "D2RHubPauseReturnToGame".to_string()
            } else {
                format!("D2RHubPause{prefix}Action{index}")
            };
            *index += 1;
            let helper = serde_json::json!({
                "type": "Panel", "name": panel,
                "children": [
                    close_esc_arm_timer(),
                    { "type": "TimerWidget", "name": "D2RHubNativePauseAction",
                      "fields": { "time": 0.005, "message": action } },
                    { "type": "TimerWidget", "name": "D2RHubClosePauseAction",
                      "fields": { "time": 0.005, "message": format!("PanelManager:ClosePanel:{panel}") } }
                ]
            });
            write_json_layout(
                mpq_directory,
                &format!("{UI_LAYOUTS_DIRECTORY}/{panel}hd.json"),
                &helper,
            )?;
            write_json_layout(
                mpq_directory,
                &format!("{UI_LAYOUTS_DIRECTORY}/{panel}.json"),
                &serde_json::json!({ "type": "Panel", "name": panel }),
            )?;
            node["fields"]["onClickMessage"] =
                serde_json::json!(format!("PanelManager:OpenPanel:{panel}"));
        }
    }
    if let Some(children) = node
        .get_mut("children")
        .and_then(serde_json::Value::as_array_mut)
    {
        for child in children {
            wrap_pause_actions(mpq_directory, child, prefix, index)?;
        }
    }
    Ok(())
}

fn rebuild_pause_keyboard_gateway(
    mpq_directory: &Path,
    storage: &crate::game_storage::Storage,
    relative_path: &str,
) -> Result<(), String> {
    // A source layout can run arbitrary panel messages as soon as Escape opens
    // it. Rebuild from this installation's native data so source widgets, timers
    // and message chains never enter the generated pause layout.
    let mut document = read_casc_json_asset(storage, relative_path)
        .map_err(|error| format!("从游戏原版重建暂停布局失败：{error}"))?;
    if find_layout_node(&document, "ReturnToGame")
        .and_then(|node| node.get("type"))
        .and_then(serde_json::Value::as_str)
        != Some("ButtonWidget")
    {
        return Err(format!(
            "游戏原版 {relative_path} 缺少返回游戏按钮 ReturnToGame，无法接管 Esc"
        ));
    }

    // PausePanel normally focuses a real menu action. Start on a no-op hub so a
    // dropped arrow cannot make Return invoke that action. The mouse can still
    // move focus to whichever real button happens to be underneath it as the
    // panel opens, so route both horizontal directions from every source button
    // into the same hidden gateways as well.
    let panel_fields = document
        .as_object_mut()
        .ok_or_else(|| format!("{relative_path} 顶层必须是 JSON 对象"))?
        .entry("fields")
        .or_insert_with(|| serde_json::json!({}))
        .as_object_mut()
        .ok_or_else(|| format!("{relative_path}.fields 必须是 JSON 对象"))?;
    panel_fields.insert(
        "defaultWidget".to_string(),
        serde_json::Value::String(KEYBOARD_GATEWAY_HUB.to_string()),
    );

    if route_pause_buttons_to_keyboard_gateways(&mut document, relative_path)? == 0 {
        return Err(format!("{relative_path} 没有可路由的暂停菜单按钮"));
    }

    wrap_pause_actions(
        mpq_directory,
        &mut document,
        if relative_path.contains("garden") {
            "Garden"
        } else {
            "Classic"
        },
        &mut 0,
    )?;

    let children = document
        .get_mut("children")
        .and_then(serde_json::Value::as_array_mut)
        .ok_or_else(|| format!("{relative_path}.children 必须是 JSON 数组"))?;
    children.retain(|child| {
        child
            .get("name")
            .and_then(serde_json::Value::as_str)
            .is_none_or(|name| {
                ![
                    KEYBOARD_GATEWAY_HUB,
                    KEYBOARD_CREATE_GATEWAY,
                    KEYBOARD_JOIN_GATEWAY,
                ]
                .contains(&name)
            })
    });
    children.push(serde_json::json!({
        "type": "ButtonWidget",
        "name": KEYBOARD_GATEWAY_HUB,
        "fields": {
            "rect": { "x": -9999, "y": -9999, "width": 1, "height": 1 },
            "acceptsEscKeyEverywhere": false,
            "acceptsReturnKey": false,
            "focusOnMouseOver": false,
            "navigation": {
                "left": { "name": KEYBOARD_CREATE_GATEWAY },
                "right": { "name": KEYBOARD_JOIN_GATEWAY },
                "up": { "name": "ReturnToGame" },
                "down": { "name": "ReturnToGame" }
            }
        }
    }));
    for (name, opener, select_direction, back_direction) in [
        (
            KEYBOARD_CREATE_GATEWAY,
            "D2RHubKeyboardOpenCreate",
            "left",
            "right",
        ),
        (
            KEYBOARD_JOIN_GATEWAY,
            "D2RHubKeyboardOpenJoin",
            "right",
            "left",
        ),
    ] {
        let mut gateway_navigation = serde_json::Map::new();
        // Repeating the selection arrow is idempotent, so D2RHub can send it
        // twice without moving away from the intended hidden action.
        gateway_navigation.insert(
            select_direction.to_string(),
            serde_json::json!({ "name": name }),
        );
        gateway_navigation.insert(
            back_direction.to_string(),
            serde_json::json!({ "name": KEYBOARD_GATEWAY_HUB }),
        );
        children.push(serde_json::json!({
            "type": "ButtonWidget",
            "name": name,
            "fields": {
                "rect": { "x": -9999, "y": -9999, "width": 1, "height": 1 },
                "acceptsEscKeyEverywhere": false,
                "acceptsReturnKey": true,
                "focusOnMouseOver": false,
                "onClickMessage": format!("PanelManager:OpenPanel:{opener}"),
                "navigation": gateway_navigation
            }
        }));
    }
    write_json_layout(mpq_directory, relative_path, &document)
}

fn read_local_or_casc_json(
    mpq_directory: &Path,
    storage: Option<&crate::game_storage::Storage>,
    relative_path: &str,
) -> Result<serde_json::Value, String> {
    let local_path = mpq_directory.join(relative_path);
    let text = if local_path.is_file() {
        read_utf8(&local_path)?
    } else {
        let storage = storage.ok_or_else(|| {
            format!("源 Mod 缺少 {relative_path}，且没有可用的 D2R 游戏数据用于补齐局内房间工具")
        })?;
        read_casc_utf8(storage, relative_path)?
    };
    parse_json_value(&text).map_err(|error| format!("解析 {relative_path} 失败: {error}"))
}

fn write_json_layout(
    mpq_directory: &Path,
    relative_path: &str,
    document: &serde_json::Value,
) -> Result<(), String> {
    write_file(
        &mpq_directory.join(relative_path),
        serde_json::to_vec_pretty(document)
            .map_err(|error| format!("序列化 {relative_path} 失败: {error}"))?,
    )
}

fn find_layout_node_mut<'a>(
    document: &'a mut serde_json::Value,
    name: &str,
) -> Option<&'a mut serde_json::Value> {
    if document.get("name").and_then(serde_json::Value::as_str) == Some(name) {
        return Some(document);
    }
    document
        .get_mut("children")
        .and_then(serde_json::Value::as_array_mut)?
        .iter_mut()
        .find_map(|child| find_layout_node_mut(child, name))
}

fn find_layout_node<'a>(
    document: &'a serde_json::Value,
    name: &str,
) -> Option<&'a serde_json::Value> {
    if document.get("name").and_then(serde_json::Value::as_str) == Some(name) {
        return Some(document);
    }
    document
        .get("children")
        .and_then(serde_json::Value::as_array)?
        .iter()
        .find_map(|child| find_layout_node(child, name))
}

fn route_room_submission_messages(
    node: &mut serde_json::Value,
    native_message: &str,
    routed_message: &str,
) -> usize {
    let mut routed = 0;
    if let Some(fields) = node
        .get_mut("fields")
        .and_then(serde_json::Value::as_object_mut)
    {
        for value in fields.values_mut() {
            if value.as_str() == Some(native_message) {
                *value = serde_json::Value::String(routed_message.to_string());
                routed += 1;
            }
        }
    }
    if let Some(children) = node
        .get_mut("children")
        .and_then(serde_json::Value::as_array_mut)
    {
        for child in children {
            routed += route_room_submission_messages(child, native_message, routed_message);
        }
    }
    routed
}

fn default_hell_timer_layout() -> serde_json::Value {
    serde_json::json!({
        "type": "TimerWidget",
        "name": "D2RHubDefaultHell",
        "fields": {
            "time": 0.05,
            "message": "CreateGame:SetDifficulty:2"
        }
    })
}

fn patch_room_form_layout(
    mpq_directory: &Path,
    storage: Option<&crate::game_storage::Storage>,
    relative_path: &str,
    primary_input_name: &str,
) -> Result<(), String> {
    let mut document = read_local_or_casc_json(mpq_directory, storage, relative_path)?;
    let (native_submit_message, commit_panel) = if primary_input_name == "NameInput" {
        ("JoinGame:JoinGame", COMMIT_JOIN_GAME_PANEL)
    } else {
        ("CreateGame:CreateGame", COMMIT_CREATE_GAME_PANEL)
    };
    let routed_submit_message = format!("PanelManager:OpenPanel:{commit_panel}");
    // Restore the shared lobby form before cloning a dedicated in-game form.
    // Only the clone may queue exit + submit; the lobby must never open pause.
    route_room_submission_messages(&mut document, &routed_submit_message, native_submit_message);
    if layout_field_value_count(&document, native_submit_message) == 0 {
        return Err(format!(
            "{relative_path} 没有可路由的房间提交消息 {native_submit_message}"
        ));
    }
    let fields = document
        .as_object_mut()
        .ok_or_else(|| format!("{relative_path} 顶层必须是 JSON 对象"))?
        .entry("fields")
        .or_insert_with(|| serde_json::json!({}))
        .as_object_mut()
        .ok_or_else(|| format!("{relative_path}.fields 必须是 JSON 对象"))?;
    // Preserve the source panel's native priority, focus the first field, and
    // keep every room input out of ChatPanel's global-key-capture behavior.
    // D2RHub enters the real CfgChat text mode after this focused controller opens.
    fields.insert(
        "defaultWidget".to_string(),
        serde_json::Value::String(primary_input_name.to_string()),
    );
    fields.insert("isDismissable".to_string(), serde_json::json!(true));
    fields.insert(
        "acceptsEscKeyEverywhere".to_string(),
        serde_json::json!(true),
    );

    let input_names: &[&str] = if primary_input_name == "NameInput" {
        &["NameInput", "PasswordInput"]
    } else {
        &["GameNameInput", "PasswordInput", "DescriptionInput"]
    };
    for &input_name in input_names {
        let input_fields = find_layout_node_mut(&mut document, input_name)
            .and_then(|node| node.get_mut("fields"))
            .and_then(serde_json::Value::as_object_mut)
            .ok_or_else(|| format!("{relative_path} 缺少输入框 {input_name}"))?;
        // alwaysAcceptsKeyInput means every such widget receives every key even
        // without focus. It must never exist on this multi-field stock form.
        input_fields.insert("imeEnabled".to_string(), serde_json::json!(true));
        input_fields.remove("alwaysAcceptsKeyInput");
    }

    // Blizzard's source layout intentionally declares fontStyle twice: first
    // $StyleSettingsNumeric, then an object that overrides only fontFace. D2R's
    // layout reader merges those declarations, while a standard JSON round trip
    // keeps only the latter. Recreate the merged style explicitly so digits and
    // letters retain their size and vertical alignment instead of being clipped.
    let single_line_input_names: &[&str] = if primary_input_name == "NameInput" {
        &["NameInput", "PasswordInput", "SearchInput"]
    } else {
        &["GameNameInput", "PasswordInput"]
    };
    for &input_name in single_line_input_names {
        let input_fields = find_layout_node_mut(&mut document, input_name)
            .and_then(|node| node.get_mut("fields"))
            .and_then(serde_json::Value::as_object_mut)
            .ok_or_else(|| format!("{relative_path} 缺少单行输入框 {input_name}"))?;
        input_fields.insert(
            "fontStyle".to_string(),
            serde_json::json!({
                "fontFace": "BlizzardGlobal",
                "pointSize": "$MediumFontSize",
                "fontColor": "$FontColorWhite",
                "alignment": { "h": "center", "v": "center" }
            }),
        );
    }
    if primary_input_name == "NameInput" {
        if let Some(join_button_fields) = document
            .get_mut("children")
            .and_then(serde_json::Value::as_array_mut)
            .and_then(|children| {
                children.iter_mut().find(|child| {
                    child.get("name").and_then(serde_json::Value::as_str) == Some("JoinButton")
                })
            })
            .and_then(|child| child.get_mut("fields"))
            .and_then(serde_json::Value::as_object_mut)
        {
            let x = join_button_fields
                .get("rect")
                .and_then(|rect| rect.get("x"))
                .and_then(serde_json::Value::as_i64)
                .unwrap_or_default();
            let y = join_button_fields
                .get("rect")
                .and_then(|rect| rect.get("y"))
                .and_then(serde_json::Value::as_i64)
                .unwrap_or_default();
            if x < 0 || y > 1200 {
                join_button_fields.insert(
                    "rect".to_string(),
                    serde_json::json!({
                        "x": 330,
                        "y": 1080
                    }),
                );
                join_button_fields.insert(
                    "filename".to_string(),
                    serde_json::Value::String(
                        "FrontEnd\\HD\\Final\\FrontEnd_ButtonMed".to_string(),
                    ),
                );
            }
        }
    }
    let children = document
        .get_mut("children")
        .and_then(serde_json::Value::as_array_mut)
        .ok_or_else(|| format!("{relative_path}.children 必须是 JSON 数组"))?;
    children.retain(|child| {
        child
            .get("name")
            .and_then(serde_json::Value::as_str)
            .is_none_or(|name| {
                name != "D2RHubCloseRoomForm"
                    && name != ROOM_FORM_FOCUS_SINK
                    && name != "D2RHubDefaultHell"
            })
    });
    children.push(serde_json::json!({
        "type": "ButtonWidget",
        "name": "D2RHubCloseRoomForm",
        "fields": {
            "rect": { "x": 820, "y": 1080, "scale": 0.55 },
            "filename": "FrontEnd\\HD\\Final\\FrontEnd_ButtonMed",
            "textString": "@strClose",
            "tooltipString": "@strClose",
            "onClickMessage": format!(
                "PanelManager:ClosePanel:{}",
                if primary_input_name == "NameInput" {
                    "JoinGamePanel"
                } else {
                    "CreateGamePanel"
                }
            ),
            "fontType": "10ptE",
            "pointSize": "$MediumLargeFontSize",
            "textColor": "$LightButtonTextColor",
            "hoveredFrame": 3,
            "disabledFrame": 2,
            "disabledTint": { "a": 1.0 },
            "sound": "cursor_close_window_hd",
            "acceptsEscKeyEverywhere": true
        }
    }));
    write_json_layout(mpq_directory, relative_path, &document)?;

    let in_game_panel = if primary_input_name == "NameInput" {
        IN_GAME_JOIN_FORM
    } else {
        IN_GAME_CREATE_FORM
    };
    document["name"] = serde_json::json!(in_game_panel);
    if in_game_panel == IN_GAME_CREATE_FORM {
        route_room_submission_messages(
            &mut document,
            native_submit_message,
            &routed_submit_message,
        );
    } // Joining uses the native message directly, like MDK (button and Return).
    let close = find_layout_node_mut(&mut document, "D2RHubCloseRoomForm")
        .ok_or_else(|| format!("{relative_path} 缺少房间表单关闭按钮"))?;
    close["fields"]["onClickMessage"] =
        serde_json::json!(format!("PanelManager:ClosePanel:{in_game_panel}"));
    if in_game_panel == IN_GAME_CREATE_FORM {
        // Run once after native initialization on each open. Keep focus in the
        // name field, and allow subsequent manual difficulty changes.
        document["children"]
            .as_array_mut()
            .unwrap()
            .push(default_hell_timer_layout());
    }
    write_json_layout(
        mpq_directory,
        &format!("{UI_LAYOUTS_DIRECTORY}/{in_game_panel}hd.json"),
        &document,
    )
}

fn auto_exit_on_death_panel_layout() -> serde_json::Value {
    serde_json::json!({
        "type": "PausePanel",
        "name": AUTO_EXIT_ON_DEATH_PANEL,
        "fields": {
            "anchor": { "x": 0.0 }
        },
        "children": [{
            "type": "TimerWidget",
            "name": "D2RHubAutoExitOnDeathCommit",
            "fields": {
                "time": AUTO_EXIT_ON_DEATH_COMMIT_DELAY,
                "message": "PausePanelMessage:ExitGame"
            }
        }]
    })
}

fn layout_has_named_timed_message(
    document: &serde_json::Value,
    name: &str,
    message: &str,
    time: f64,
) -> bool {
    document
        .get("children")
        .and_then(serde_json::Value::as_array)
        .is_some_and(|children| {
            children.iter().any(|child| {
                child.get("type").and_then(serde_json::Value::as_str) == Some("TimerWidget")
                    && child.get("name").and_then(serde_json::Value::as_str) == Some(name)
                    && child
                        .pointer("/fields/message")
                        .and_then(serde_json::Value::as_str)
                        == Some(message)
                    && child
                        .pointer("/fields/time")
                        .and_then(serde_json::Value::as_f64)
                        .is_some_and(|actual| (actual - time).abs() < f64::EPSILON)
            })
        })
}

fn auto_exit_on_death_layouts_are_current(mpq_directory: &Path, enabled: bool) -> bool {
    let read = |relative_path: &str| {
        read_utf8(&mpq_directory.join(relative_path))
            .ok()
            .and_then(|text| parse_json_value(&text).ok())
    };
    let Some(death_modal) = read(YOU_DIED_LAYOUT) else {
        return false;
    };
    let launcher_message = format!("PanelManager:OpenPanel:{AUTO_EXIT_ON_DEATH_PANEL}");
    let has_launcher = layout_has_named_timed_message(
        &death_modal,
        AUTO_EXIT_ON_DEATH_LAUNCHER,
        &launcher_message,
        AUTO_EXIT_ON_DEATH_TRIGGER_DELAY,
    );
    if has_launcher != enabled
        || death_modal
            .get("children")
            .and_then(serde_json::Value::as_array)
            .is_some_and(|children| {
                children.iter().any(|child| {
                    child.get("type").and_then(serde_json::Value::as_str) == Some("TimerWidget")
                        && child
                            .pointer("/fields/message")
                            .and_then(serde_json::Value::as_str)
                            == Some("PanelManager:OpenPanel:exitgame")
                })
            })
    {
        return false;
    }
    let Some(exit_panel) = read(&format!(
        "{UI_LAYOUTS_DIRECTORY}/{AUTO_EXIT_ON_DEATH_PANEL}hd.json"
    )) else {
        return false;
    };
    if exit_panel.get("type").and_then(serde_json::Value::as_str) != Some("PausePanel")
        || exit_panel.get("name").and_then(serde_json::Value::as_str)
            != Some(AUTO_EXIT_ON_DEATH_PANEL)
        || !layout_has_named_timed_message(
            &exit_panel,
            "D2RHubAutoExitOnDeathCommit",
            "PausePanelMessage:ExitGame",
            AUTO_EXIT_ON_DEATH_COMMIT_DELAY,
        )
    {
        return false;
    }
    read(&format!(
        "{UI_LAYOUTS_DIRECTORY}/{AUTO_EXIT_ON_DEATH_PANEL}.json"
    ))
    .is_some_and(|stub| {
        stub.get("type").and_then(serde_json::Value::as_str) == Some("Panel")
            && stub.get("name").and_then(serde_json::Value::as_str)
                == Some(AUTO_EXIT_ON_DEATH_PANEL)
    })
}

fn install_auto_exit_on_death(
    mpq_directory: &Path,
    storage: Option<&crate::game_storage::Storage>,
    enabled: bool,
    compatibility: &mut Vec<AudioModCompatibility>,
) -> Result<bool, String> {
    if storage.is_none() && !mpq_directory.join(YOU_DIED_LAYOUT).is_file() {
        compatibility.push(AudioModCompatibility {
            target: "死亡后自动退出".to_string(),
            action: "skip_without_death_layout".to_string(),
            detail: "源 Mod 未包含完整死亡界面，且未提供可读取的 D2R 游戏目录；为避免用不完整布局覆盖游戏原界面，本次未追加死亡后自动退出。".to_string(),
        });
        return Ok(false);
    }

    let (edit, mut death_modal) =
        composition::JsonEdit::open(mpq_directory, storage, YOU_DIED_LAYOUT)?;
    let children = death_modal
        .as_object_mut()
        .ok_or_else(|| format!("{YOU_DIED_LAYOUT} 顶层必须是 JSON 对象"))?
        .entry("children")
        .or_insert_with(|| serde_json::json!([]))
        .as_array_mut()
        .ok_or_else(|| format!("{YOU_DIED_LAYOUT}.children 必须是 JSON 数组"))?;
    children.retain(|child| {
        let name = child.get("name").and_then(serde_json::Value::as_str);
        let widget_type = child.get("type").and_then(serde_json::Value::as_str);
        let message = child
            .pointer("/fields/message")
            .and_then(serde_json::Value::as_str);
        name != Some(AUTO_EXIT_ON_DEATH_LAUNCHER)
            && !(widget_type == Some("TimerWidget")
                && matches!(
                    message,
                    Some("PanelManager:OpenPanel:D2RHubAutoExitOnDeath")
                        | Some("PanelManager:OpenPanel:exitgame")
                ))
    });
    if enabled {
        children.push(serde_json::json!({
            "type": "TimerWidget",
            "name": AUTO_EXIT_ON_DEATH_LAUNCHER,
            "fields": {
                "time": AUTO_EXIT_ON_DEATH_TRIGGER_DELAY,
                "message": format!("PanelManager:OpenPanel:{AUTO_EXIT_ON_DEATH_PANEL}")
            }
        }));
    }
    edit.save(&death_modal)?;

    write_json_layout(
        mpq_directory,
        &format!("{UI_LAYOUTS_DIRECTORY}/{AUTO_EXIT_ON_DEATH_PANEL}hd.json"),
        &auto_exit_on_death_panel_layout(),
    )?;
    write_json_layout(
        mpq_directory,
        &format!("{UI_LAYOUTS_DIRECTORY}/{AUTO_EXIT_ON_DEATH_PANEL}.json"),
        &serde_json::json!({
            "type": "Panel",
            "name": AUTO_EXIT_ON_DEATH_PANEL
        }),
    )?;
    if !auto_exit_on_death_layouts_are_current(mpq_directory, enabled) {
        return Err("死亡后自动退出布局写入后未通过结构校验".to_string());
    }

    compatibility.push(AudioModCompatibility {
        target: "死亡后自动退出".to_string(),
        action: if enabled {
            "enable_auto_exit_after_death_modal".to_string()
        } else {
            "disable_auto_exit_after_death_modal".to_string()
        },
        detail: if enabled {
            format!(
                "保留源 Mod 或游戏原版死亡界面，只注入具名定时入口；死亡弹窗出现 {:.0}ms 后打开独立退出面板，再于 {:.0}ms 后发送 PausePanelMessage:ExitGame。该功能发生在死亡判定之后，不能挽救专家模式角色。",
                AUTO_EXIT_ON_DEATH_TRIGGER_DELAY * 1_000.0,
                AUTO_EXIT_ON_DEATH_COMMIT_DELAY * 1_000.0
            )
        } else {
            "保留死亡自动退房能力及其独立面板，但移除死亡界面的启动定时器；可在 D2RHub 的具体 Mod 条目中直接启用。".to_string()
        },
    });
    Ok(true)
}

fn lobby_return_hint_widget() -> serde_json::Value {
    serde_json::json!({
        "type": "TextBoxWidget",
        "name": LOBBY_RETURN_HINT,
        "fields": {
            "rect": { "x": -50, "y": 0 },
            "text": "按 Esc 键返回",
            "style": {
                "alignment": { "h": "center", "v": "center" },
                "fontColor": "$FontColorDarkGold",
                "pointSize": 120
            }
        }
    })
}

fn install_lobby_return_hint(
    mpq_directory: &Path,
    storage: Option<&crate::game_storage::Storage>,
) -> Result<(), String> {
    let (edit, mut lobby) =
        composition::JsonEdit::open(mpq_directory, storage, LOBBY_BACKGROUND_LAYOUT)?;
    let children = lobby
        .as_object_mut()
        .ok_or_else(|| format!("{LOBBY_BACKGROUND_LAYOUT} 顶层必须是 JSON 对象"))?
        .entry("children")
        .or_insert_with(|| serde_json::json!([]))
        .as_array_mut()
        .ok_or_else(|| format!("{LOBBY_BACKGROUND_LAYOUT}.children 必须是 JSON 数组"))?;

    // Keep JCY's existing placement, and replace our own node on repeated processing.
    if let Some(hint) = children.iter_mut().find_map(|child| {
        if child
            .pointer("/fields/text")
            .and_then(serde_json::Value::as_str)
            == Some("@JcyPressTheEscKeyToReturn")
        {
            Some(child)
        } else {
            find_layout_node_mut(child, LOBBY_RETURN_HINT)
        }
    }) {
        *hint = lobby_return_hint_widget();
    } else {
        // A screen-sized transparent layer keeps the fallback independent of custom lobby
        // anchors. Insert behind the existing backgrounds so the normal lobby stays intact.
        children.insert(
            0,
            serde_json::json!({
                "type": "RectangleWidget",
                "name": "D2RHubLobbyReturnHintBackground",
                "fields": { "fitToScreen": true, "color": [0.0, 0.0, 0.0, 0.0] },
                "children": [{
                    "type": "Widget",
                    "name": "D2RHubLobbyReturnHintAnchor",
                    "fields": { "anchor": { "x": 0.5, "y": 0.45 } },
                    "children": [lobby_return_hint_widget()]
                }]
            }),
        );
    }
    edit.save(&lobby)
}

fn esc_next_game_feature_group() -> ModFeatureGroup {
    ModFeatureGroup {
        id: ESC_NEXT_GAME_FEATURE_ID.to_string(),
        recipe_version: 4,
        fingerprint: "esc-next-game-v4;window_ms=500;pause_timeout=1;hud_cleanup=0".to_string(),
        reused_from_source: false,
    }
}

fn install_esc_next_game(
    mpq_directory: &Path,
    storage: Option<&crate::game_storage::Storage>,
    room_tools_available: bool,
) -> Result<(), String> {
    for (panel, document) in [
        (
            QUICK_RECREATE_ESC_ARM_PANEL,
            quick_recreate_esc_arm_layout(),
        ),
        (QUICK_RECREATE_ARM_PANEL, quick_recreate_arm_layout()),
        (QUICK_RECREATE_PANEL, quick_recreate_layout()),
    ] {
        write_json_layout(
            mpq_directory,
            &format!("{UI_LAYOUTS_DIRECTORY}/{panel}hd.json"),
            &document,
        )?;
        write_json_layout(
            mpq_directory,
            &format!("{UI_LAYOUTS_DIRECTORY}/{panel}.json"),
            &serde_json::json!({ "type": "Panel", "name": panel }),
        )?;
    }
    let (edit, mut hud) = composition::JsonEdit::open(mpq_directory, storage, HUD_WARNINGS_LAYOUT)?;
    let children = hud
        .get_mut("children")
        .and_then(serde_json::Value::as_array_mut)
        .ok_or_else(|| "HUD children 必须是数组".to_string())?;
    children.retain(|child| {
        child.get("name").and_then(serde_json::Value::as_str) != Some("D2RHubCloseEscArm")
    });
    // Persistent HUDs must not close the double-Esc receiver.
    edit.save(&hud)?;
    for relative_path in PAUSE_LAYOUTS {
        // Preserve the room module's navigation; standalone mode starts from native pause.
        let mut document = if room_tools_available {
            read_local_or_casc_json(mpq_directory, storage, relative_path)?
        } else {
            read_casc_json_asset(
                storage.ok_or_else(|| "双击 Esc 下一局需要可读取的 D2R 游戏目录".to_string())?,
                relative_path,
            )?
        };
        if !room_tools_available {
            configure_standalone_pause_escape(&mut document);
            wrap_pause_actions(
                mpq_directory,
                &mut document,
                if relative_path.contains("garden") {
                    "Garden"
                } else {
                    "Classic"
                },
                &mut 0,
            )?;
        }
        let children = document
            .get_mut("children")
            .and_then(serde_json::Value::as_array_mut)
            .ok_or_else(|| format!("{relative_path}.children 必须是数组"))?;
        children.retain(|child| {
            !matches!(
                child.get("name").and_then(serde_json::Value::as_str),
                Some("D2RHubEscNextGameLauncher" | "D2RHubEscNextGamePauseTimeout")
            )
        });
        children.push(serde_json::json!({
            "type": "TimerWidget",
            "name": "D2RHubEscNextGameLauncher",
            "fields": {
                "time": 0.01,
                "message": format!("PanelManager:OpenPanel:{QUICK_RECREATE_ESC_ARM_PANEL}")
            }
        }));
        // Bound the receiver lifetime from the pause menu too, rather than
        // relying exclusively on updates inside the transient tooltip panel.
        children.push(serde_json::json!({
            "type": "TimerWidget",
            "name": "D2RHubEscNextGamePauseTimeout",
            "fields": {
                "time": QUICK_RECREATE_DOUBLE_CLICK_WINDOW_SECONDS,
                "message": format!("PanelManager:ClosePanel:{QUICK_RECREATE_ESC_ARM_PANEL}")
            }
        }));
        write_json_layout(mpq_directory, relative_path, &document)?;
    }
    Ok(())
}

fn configure_standalone_pause_escape(node: &mut serde_json::Value) {
    let returns = node.get("name").and_then(serde_json::Value::as_str) == Some("ReturnToGame");
    if let Some(fields) = node
        .get_mut("fields")
        .and_then(serde_json::Value::as_object_mut)
    {
        fields.insert(
            "acceptsEscKeyEverywhere".to_string(),
            serde_json::json!(returns),
        );
        if returns {
            fields.insert(
                "onClickMessage".to_string(),
                serde_json::json!("PausePanelMessage:Close"),
            );
        }
    }
    if let Some(children) = node
        .get_mut("children")
        .and_then(serde_json::Value::as_array_mut)
    {
        for child in children {
            configure_standalone_pause_escape(child);
        }
    }
}

fn install_in_game_room_tools(
    mpq_directory: &Path,
    storage: Option<&crate::game_storage::Storage>,
    compatibility: &mut Vec<AudioModCompatibility>,
) -> Result<bool, String> {
    let game_storage = storage.ok_or_else(|| {
        "局内房间工具需要从游戏原版重建暂停菜单，请提供可读取的 D2R 游戏目录（含 Steam data/.build.config 或战网 .build.info 与 Data）；不能使用源 Mod 的暂停布局代替。".to_string()
    })?;
    let (edit, mut hud) = composition::JsonEdit::open(mpq_directory, storage, HUD_WARNINGS_LAYOUT)?;
    let children = hud
        .as_object_mut()
        .ok_or_else(|| format!("{HUD_WARNINGS_LAYOUT} 顶层必须是 JSON 对象"))?
        .entry("children")
        .or_insert_with(|| serde_json::json!([]))
        .as_array_mut()
        .ok_or_else(|| format!("{HUD_WARNINGS_LAYOUT}.children 必须是 JSON 数组"))?;
    children.retain(|child| {
        !matches!(
            child
                .pointer("/fields/message")
                .and_then(serde_json::Value::as_str),
            Some(
                "PanelManager:OpenPanel:D2RHubRoomToolbar"
                    | "PanelManager:ClosePanel:D2RHubRoomToolbar"
            )
        )
    });
    children.retain(|child| {
        child.get("name").and_then(serde_json::Value::as_str) != Some("D2RHubCloseEscArm")
    });
    children.insert(
        0,
        serde_json::json!({
            "type": "TimerWidget",
            "name": "D2RHubRoomToolbarLauncher",
            "fields": {
                "time": 0.01,
                "message": "PanelManager:ClosePanel:D2RHubRoomToolbar"
            }
        }),
    );
    edit.save(&hud)?;

    for (file_name, document) in [
        ("D2RHubRoomToolbarhd.json", room_toolbar_layout()),
        ("D2RHubQuickRecreateArmhd.json", quick_recreate_arm_layout()),
        (
            "D2RHubQuickRecreateEscArmhd.json",
            quick_recreate_esc_arm_layout(),
        ),
        ("D2RHubQuickRecreatehd.json", quick_recreate_layout()),
        (
            "D2RHubCommitCreateGamehd.json",
            room_submission_layout(true),
        ),
        (
            "D2RHubOpenCreateGamehd.json",
            room_panel_opener_layout(true),
        ),
        ("D2RHubOpenJoinGamehd.json", room_panel_opener_layout(false)),
        (
            "D2RHubKeyboardOpenCreatehd.json",
            keyboard_room_opener_layout(true),
        ),
        (
            "D2RHubKeyboardOpenJoinhd.json",
            keyboard_room_opener_layout(false),
        ),
    ] {
        write_json_layout(
            mpq_directory,
            &format!("{UI_LAYOUTS_DIRECTORY}/{file_name}"),
            &document,
        )?;
    }
    for file_name in [
        "D2RHubRoomToolbar.json",
        "D2RHubQuickRecreateEscArm.json",
        "D2RHubQuickRecreateArm.json",
        "D2RHubQuickRecreate.json",
        "D2RHubCommitCreateGame.json",
        "D2RHubInGameCreateGame.json",
        "D2RHubInGameJoinGame.json",
        "D2RHubOpenCreateGame.json",
        "D2RHubOpenJoinGame.json",
        "D2RHubKeyboardOpenCreate.json",
        "D2RHubKeyboardOpenJoin.json",
    ] {
        write_json_layout(
            mpq_directory,
            &format!("{UI_LAYOUTS_DIRECTORY}/{file_name}"),
            &serde_json::json!({
                "type": "Panel",
                "name": file_name.trim_end_matches(".json")
            }),
        )?;
    }
    for obsolete_name in [
        "D2RHubCommitJoinGamehd.json",
        "D2RHubCommitJoinGame.json",
        "D2RHubQuickRecreateConfirmhd.json",
        "D2RHubQuickRecreateConfirm.json",
    ] {
        let obsolete_path = mpq_directory.join(UI_LAYOUTS_DIRECTORY).join(obsolete_name);
        if obsolete_path.exists() {
            std::fs::remove_file(&obsolete_path).map_err(|error| {
                format!(
                    "移除旧版房间工具布局失败 {}: {error}",
                    obsolete_path.display()
                )
            })?;
        }
    }

    patch_room_form_layout(
        mpq_directory,
        storage,
        "data/global/ui/layouts/creategamepanelhd.json",
        "GameNameInput",
    )?;
    for relative_path in PAUSE_LAYOUTS {
        rebuild_pause_keyboard_gateway(mpq_directory, game_storage, relative_path)?;
    }
    patch_room_form_layout(
        mpq_directory,
        storage,
        "data/global/ui/layouts/joingamepanelhd.json",
        "NameInput",
    )?;

    install_lobby_return_hint(mpq_directory, storage)?;

    compatibility.push(AudioModCompatibility {
        target: "局内房间工具".to_string(),
        action: "add_in_game_create_join_and_recreate".to_string(),
        detail: "双击 Esc 下一局地狱已拆分为独立可选模块。大厅与局内创建/加入使用独立表单：大厅保留原生提交，局内表单进入退出提交控制器。局内创建保持基准时序：确认后 10ms 打开暂停菜单，50ms 依次发送退出、创建、关闭控制器；此顺序不代表服务器已确认退出。加入按钮与输入框回车直接发送 JoinGame:JoinGame，不发送退出消息。创建表单默认地狱。下一局保留原有同帧退出与提交时序。两套高清暂停布局均从当前 D2R 游戏原版重建后注入房间入口，覆盖源 Mod 在这两份文件中的自定义外观、按钮、定时器和消息链；单击 Esc 打开暂停菜单，再次 Esc 返回游戏。下一局、创建和加入三个工具栏按钮始终隐藏，暂停菜单保留隐藏安全焦点，所有原版按钮的左右导航汇入创建/加入入口。自动填写使用 Esc+左/右两次+确认打开原生表单，再以备份过的 F13 次键调用 CfgChat 文本态。".to_string(),
    });
    Ok(true)
}

fn validate_misc(
    table: &TsvTable,
    include_runes: bool,
    items: &[SupportedItemDefinition],
) -> Result<(), String> {
    let code_index = table.column("code")?;
    let mut codes = items
        .iter()
        .map(|item| item.code.to_string())
        .collect::<Vec<_>>();
    if include_runes {
        codes.extend((1..=RUNE_COUNT).map(|rune_number| format!("r{rune_number:02}")));
    }
    for code in codes {
        table
            .rows
            .iter()
            .find(|row| row[code_index].eq_ignore_ascii_case(&code))
            .ok_or_else(|| format!("misc.txt 缺少追踪物品代码 {code}"))?;
    }
    Ok(())
}

#[derive(Clone, Copy)]
enum SoundRole {
    RuneGroundHeartbeat,
}

fn configure_sound_row(table: &TsvTable, row: &mut [String], _role: SoundRole) {
    for (column, value) in [
        ("Redirect", ""),
        ("Volume Min", "255"),
        ("Volume Max", "255"),
        ("Pitch Min", "100"),
        ("Pitch Max", "100"),
        ("Group Size", "0"),
        ("Group Weight", "0"),
        ("Loop", "0"),
        ("Duration", "0"),
        ("Delay", "0"),
        ("Defer Inst", "0"),
        ("Stop Inst", "0"),
        ("Compound", "0"),
        ("Stream", "0"),
        ("Tracking", "0"),
        ("Is2D", "1"),
        ("IsAmbientScene", "0"),
        ("IsAmbientEvent", "0"),
    ] {
        set_if_present(table, row, column, value);
    }
}

fn rune_unit_definition_candidates(mpq_directory: &Path, rune_number: u32) -> Vec<PathBuf> {
    let rune_name = rune_data::RUNE_NAMES_EN[(rune_number - 1) as usize].to_ascii_lowercase();
    ["rune", "runes"]
        .into_iter()
        .map(|folder| {
            mpq_directory.join(format!("data/hd/items/misc/{folder}/{rune_name}_rune.json"))
        })
        .collect()
}

fn parse_json_value(text: &str) -> Result<serde_json::Value, String> {
    let normalized = text.strip_prefix('\u{feff}').unwrap_or(text);
    match serde_json::from_str(normalized) {
        Ok(document) => Ok(document),
        Err(strict_error) => json5::from_str(normalized).map_err(|relaxed_error| {
            format!("严格 JSON: {strict_error}；宽松 JSON5: {relaxed_error}")
        }),
    }
}

fn read_json_asset(
    mpq_directory: &Path,
    storage: Option<&crate::game_storage::Storage>,
    internal_path: &str,
) -> Result<(serde_json::Value, String), String> {
    let normalized = internal_path.replace('\\', "/");
    let local = mpq_directory.join(&normalized);
    let (text, source) = if local.is_file() {
        (read_utf8(&local)?, format!("Mod:{}", normalized))
    } else if let Some(storage) = storage {
        (
            read_casc_utf8(storage, &normalized)?,
            format!("CASC:{normalized}"),
        )
    } else {
        return Err(format!(
            "源 Mod 未包含 {normalized}，且没有可用的 D2R CASC；无法保留原状态机"
        ));
    };
    let document =
        parse_json_value(&text).map_err(|error| format!("解析 JSON 资源失败 {source}: {error}"))?;
    Ok((document, source))
}

fn read_casc_json_asset(
    storage: &crate::game_storage::Storage,
    internal_path: &str,
) -> Result<serde_json::Value, String> {
    let normalized = internal_path.replace('\\', "/");
    let text = read_casc_utf8(storage, &normalized)?;
    parse_json_value(&text)
        .map_err(|error| format!("解析 D2R CASC JSON 资源失败 {normalized}: {error}"))
}

// A disabled override is different from a missing or malformed asset. Only
// telemetry-owned readers may opt in to rebuilding its required structure.
fn is_disabled_json(text: &str) -> bool {
    let mut rest = text.strip_prefix('\u{feff}').unwrap_or(text).trim_start();
    loop {
        if let Some(comment) = rest.strip_prefix("//") {
            rest = comment
                .find(['\r', '\n'])
                .map(|end| &comment[end..])
                .unwrap_or("")
                .trim_start();
        } else if let Some(comment) = rest.strip_prefix("/*") {
            let Some(end) = comment.find("*/") else {
                return false;
            };
            rest = comment[end + 2..].trim_start();
        } else {
            return rest.is_empty();
        }
    }
}

fn local_json_is_disabled(mpq_directory: &Path, relative: &str) -> Result<bool, String> {
    let path = mpq_directory.join(relative.replace('\\', "/"));
    if !path.is_file() {
        return Ok(false);
    }
    Ok(is_disabled_json(&read_utf8(&path)?))
}

#[derive(Clone, Copy)]
enum TelemetryJsonKind {
    Entity,
    StateMachine,
}

fn silence_disabled_state_machine(document: &mut serde_json::Value) {
    if let Some(dependencies) = document
        .get_mut("dependencies")
        .and_then(serde_json::Value::as_object_mut)
    {
        for (kind, references) in dependencies {
            if !matches!(kind.as_str(), "animations" | "skeletons") {
                *references = serde_json::json!([]);
            }
        }
    }
    if let Some(states) = document
        .get_mut("states")
        .and_then(serde_json::Value::as_array_mut)
    {
        for state in states {
            state["audioId"] = serde_json::json!("");
            state["enableVfxAttributes"] = serde_json::json!(false);
            state["enterEvents"] = serde_json::json!([]);
            state["exitEvents"] = serde_json::json!([]);
        }
    }
}

// Motion can be necessary to reach the existing Flippy/Ground transitions even
// without a mesh. Never unblank a shared motion resource: use a private copy.
fn restore_disabled_motion_dependencies(
    value: &mut serde_json::Value,
    mpq_directory: &Path,
    storage: Option<&crate::game_storage::Storage>,
) -> Result<(), String> {
    match value {
        serde_json::Value::String(path)
            if path.ends_with(".skeleton")
                || path.ends_with(".animation")
                || path.ends_with(".animations") =>
        {
            let normalized = path.replace('\\', "/");
            if !normalized.starts_with("data/")
                || normalized.contains(':')
                || normalized.split('/').any(|part| part == "..")
            {
                return Err(format!("必要动作资源路径不安全: {normalized}"));
            }
            let local = mpq_directory.join(&normalized);
            if local.is_file()
                && std::fs::metadata(&local)
                    .map_err(|error| format!("读取动作资源元数据失败: {error}"))?
                    .len()
                    == 0
            {
                let storage = storage.ok_or_else(|| {
                    format!("必要动作资源 {normalized} 被清空，需要本机 D2R 数据")
                })?;
                let target = format!("data/hd/items/audio_telemetry/motion/{}", &normalized[5..]);
                let destination = mpq_directory.join(&target);
                if !destination.is_file() {
                    extract_casc_file(storage, &normalized, &destination)?;
                }
                *path = target;
            }
        }
        serde_json::Value::Array(values) => {
            for value in values {
                restore_disabled_motion_dependencies(value, mpq_directory, storage)?;
            }
        }
        serde_json::Value::Object(values) => {
            for value in values.values_mut() {
                restore_disabled_motion_dependencies(value, mpq_directory, storage)?;
            }
        }
        _ => {}
    }
    Ok(())
}

fn disabled_entity_from_baseline(
    mut document: serde_json::Value,
) -> Result<serde_json::Value, String> {
    let entities = document
        .get_mut("entities")
        .and_then(serde_json::Value::as_array_mut)
        .ok_or("游戏基线实体缺少 entities，无法构建无模型声纹实体")?;
    // Retain only the root and its skeleton/transform. No models, textures,
    // attachments, VFX, preloads or secondary entities may be resurrected.
    entities.retain(|entity| {
        entity
            .get("components")
            .and_then(serde_json::Value::as_array)
            .is_some_and(|components| components.iter().any(|c| c["type"] == "UnitRootComponent"))
    });
    for entity in entities.iter_mut() {
        if let Some(components) = entity
            .get_mut("components")
            .and_then(serde_json::Value::as_array_mut)
        {
            components.retain(|c| {
                matches!(
                    c["type"].as_str(),
                    Some(
                        "UnitRootComponent"
                            | "SkeletonDefinitionComponent"
                            | "TransformDefinitionComponent"
                    )
                )
            });
            for component in components {
                if component["type"] == "UnitRootComponent" {
                    component["onCreateEventName"] = serde_json::json!("");
                }
            }
        }
    }
    if entities.is_empty() {
        return Err("游戏基线实体缺少 UnitRootComponent，无法构建声纹实体".to_string());
    }
    // Rebuild preload references from retained components, rather than keeping
    // references to the removed meshes and materials.
    let mut skeletons = Vec::new();
    let mut json = Vec::new();
    for entity in entities.iter() {
        for component in entity["components"].as_array().into_iter().flatten() {
            if component["type"] == "SkeletonDefinitionComponent" {
                if let Some(path) = component["filename"].as_str() {
                    skeletons.push(serde_json::json!({"path": path}));
                }
            }
            if component["type"] == "UnitRootComponent" {
                if let Some(path) = component["state_machine_filename"].as_str() {
                    json.push(serde_json::json!({"path": path}));
                }
            }
        }
    }
    document["dependencies"] = serde_json::json!({
        "particles": [], "models": [], "skeletons": skeletons, "animations": [],
        "textures": [], "physics": [], "json": json, "variantdata": [], "objecteffects": [], "other": []
    });
    Ok(document)
}

fn read_telemetry_json_asset(
    mpq_directory: &Path,
    storage: Option<&crate::game_storage::Storage>,
    relative: &str,
    kind: TelemetryJsonKind,
) -> Result<(serde_json::Value, String), String> {
    if !local_json_is_disabled(mpq_directory, relative)? {
        return read_json_asset(mpq_directory, storage, relative);
    }
    let storage = storage.ok_or_else(|| format!(
        "源 Mod 用空 JSON 屏蔽了 {relative}；声纹适配需要 --game 指定的本机 D2R 数据，无法凭空恢复必要结构"
    ))?;
    let baseline = read_casc_json_asset(storage, relative).or_else(|error| {
        // Some source Mods use the historical plural rune directory, whereas
        // the game's baseline uses misc/rune. Keep the source output path.
        let normalized = relative.replace('\\', "/");
        if matches!(kind, TelemetryJsonKind::Entity)
            && normalized.contains("/misc/runes/")
            && is_missing_compatibility_asset_error(&error)
        {
            read_casc_json_asset(storage, &normalized.replace("/misc/runes/", "/misc/rune/"))
        } else {
            Err(error)
        }
    })?;
    let mut document = match kind {
        TelemetryJsonKind::Entity => disabled_entity_from_baseline(baseline)?,
        // This is cloned to a private path by the caller; the shared empty
        // source state machine remains untouched.
        TelemetryJsonKind::StateMachine => {
            let mut state_machine = baseline;
            silence_disabled_state_machine(&mut state_machine);
            state_machine
        }
    };
    restore_disabled_motion_dependencies(&mut document, mpq_directory, Some(storage))?;
    Ok((document, format!("DisabledMod:{relative} → CASC 必要结构")))
}

fn redirect_state_machine_dependency(
    document: &mut serde_json::Value,
    original: &str,
    replacement: &str,
) -> Result<(), String> {
    let object = document.as_object_mut().ok_or("实体必须是 JSON 对象")?;
    let dependencies = object
        .entry("dependencies")
        .or_insert_with(|| serde_json::json!({}));
    let dependencies = dependencies
        .as_object_mut()
        .ok_or("实体 dependencies 必须是对象")?;
    let references = dependencies
        .entry("json")
        .or_insert_with(|| serde_json::json!([]));
    let references = references
        .as_array_mut()
        .ok_or("实体 dependencies.json 必须是数组")?;
    let mut found = false;
    for reference in references.iter_mut() {
        if reference
            .get("path")
            .and_then(serde_json::Value::as_str)
            .is_some_and(|path| {
                path.replace('\\', "/")
                    .eq_ignore_ascii_case(&original.replace('\\', "/"))
            })
        {
            reference["path"] = serde_json::json!(replacement);
            found = true;
        }
    }
    if !found
        && !references.iter().any(|reference| {
            reference.get("path").and_then(serde_json::Value::as_str) == Some(replacement)
        })
    {
        references.push(serde_json::json!({"path": replacement}));
    }
    Ok(())
}

fn read_telemetry_item_mapping(
    mpq_directory: &Path,
    storage: Option<&crate::game_storage::Storage>,
    tracked_codes: &[String],
    compatibility: &mut Vec<AudioModCompatibility>,
) -> Result<(serde_json::Value, String), String> {
    let relative = "data/hd/items/items.json";
    if !local_json_is_disabled(mpq_directory, relative)? {
        return read_json_asset(mpq_directory, storage, relative);
    }
    let storage =
        storage.ok_or("源 Mod 屏蔽了 items.json；需要本机 D2R 数据恢复所选物品的声纹映射")?;
    let mut document = read_casc_json_asset(storage, relative)?;
    let rows = document
        .as_array_mut()
        .ok_or("游戏基线 items.json 必须是数组")?;
    for row in rows.iter_mut() {
        let entries = row
            .as_object_mut()
            .ok_or("游戏基线 items.json 条目必须是对象")?;
        entries.retain(|code, _| {
            tracked_codes
                .iter()
                .any(|tracked| tracked.eq_ignore_ascii_case(code))
        });
    }
    rows.retain(|row| row.as_object().is_some_and(|entries| !entries.is_empty()));
    compatibility.push(AudioModCompatibility {
        target: relative.to_string(),
        action: "rebuild_disabled_item_mapping_for_audio".to_string(),
        detail: "源物品映射为空；仅从本机游戏恢复本次选中的物品映射，不恢复整张原版映射表。"
            .to_string(),
    });
    Ok((document, format!("DisabledMod:{relative} → CASC 所选映射")))
}

fn state_transition_exists(document: &serde_json::Value, from: i64, to: i64) -> bool {
    document
        .get("transitions")
        .and_then(serde_json::Value::as_array)
        .is_some_and(|groups| {
            groups.iter().any(|group| {
                group.get("from").and_then(serde_json::Value::as_i64) == Some(from)
                    && group
                        .get("settings")
                        .and_then(serde_json::Value::as_array)
                        .is_some_and(|settings| {
                            settings.iter().any(|setting| {
                                setting.get("to").and_then(serde_json::Value::as_i64) == Some(to)
                            })
                        })
            })
        })
}

fn patch_rune_unit_definitions(
    mpq_directory: &Path,
    storage: Option<&crate::game_storage::Storage>,
    compatibility: &mut Vec<AudioModCompatibility>,
) -> Result<Vec<RuneStatePlan>, String> {
    let mut plans = Vec::with_capacity(RUNE_COUNT as usize);
    for rune_number in 1..=RUNE_COUNT {
        let rune_name = rune_data::RUNE_NAMES_EN[(rune_number - 1) as usize].to_ascii_lowercase();
        let relative = format!("data/hd/items/misc/rune/{rune_name}_rune.json");
        let path = rune_unit_definition_candidates(mpq_directory, rune_number)
            .into_iter()
            .find(|candidate| candidate.is_file())
            .unwrap_or_else(|| mpq_directory.join(&relative));
        let entity_relative = path
            .strip_prefix(mpq_directory)
            .map_err(|error| format!("符文资源路径异常: {error}"))?
            .to_string_lossy()
            .replace('\\', "/");
        let (mut document, entity_source) = read_telemetry_json_asset(
            mpq_directory,
            storage,
            &entity_relative,
            TelemetryJsonKind::Entity,
        )?;
        let entity_disabled = entity_source.starts_with("DisabledMod:")
            || local_json_is_disabled(mpq_directory, "data/hd/items/items.json")?;
        if entity_disabled && !entity_source.starts_with("DisabledMod:") {
            document = disabled_entity_from_baseline(document)?;
        }
        if entity_source.starts_with("DisabledMod:") {
            compatibility.push(AudioModCompatibility {
                target: format!("#{rune_number:02} 符文实体"),
                action: "rebuild_disabled_entity_for_audio".to_string(),
                detail: format!("{entity_source}；只保留根、骨骼和变换组件供声纹状态机使用，不恢复模型、材质及视觉组件。"),
            });
        }
        if entity_disabled {
            restore_disabled_motion_dependencies(&mut document, mpq_directory, storage)?;
        }
        let entities = document
            .get_mut("entities")
            .and_then(serde_json::Value::as_array_mut)
            .ok_or_else(|| format!("HD 符文实体缺少 entities 数组: {}", path.display()))?;
        let components = entities
            .iter_mut()
            .filter_map(|entity| entity.get_mut("components"))
            .filter_map(serde_json::Value::as_array_mut)
            .find(|components| {
                components.iter().any(|component| {
                    component.get("type").and_then(serde_json::Value::as_str)
                        == Some("UnitRootComponent")
                })
            })
            .ok_or_else(|| format!("HD 符文实体缺少 UnitRootComponent: {}", path.display()))?;
        components.retain(|component| {
            !(component.get("type").and_then(serde_json::Value::as_str)
                == Some("AudioEmitterComponent")
                && component
                    .get("name")
                    .and_then(serde_json::Value::as_str)
                    .is_some_and(|name| name.starts_with("D2RHub_Rune_")))
        });
        let unit_root = components
            .iter_mut()
            .find(|component| {
                component.get("type").and_then(serde_json::Value::as_str)
                    == Some("UnitRootComponent")
            })
            .ok_or_else(|| format!("HD 符文缺少 UnitRootComponent: {}", path.display()))?;
        let original_state_machine = unit_root
            .get("state_machine_filename")
            .and_then(serde_json::Value::as_str)
            .ok_or_else(|| format!("HD 符文缺少落地状态机路径: {}", path.display()))?
            .to_string();
        let normalized_original = original_state_machine.replace('\\', "/");
        if normalized_original.contains("/d2rhub_audio/")
            || normalized_original.contains("/audio_telemetry/")
        {
            return Err(format!(
                "#{rune_number:02} 已指向旧版 D2RHub 状态机；请选原始 Mod，而不是加工后的输出"
            ));
        }
        let (mut state_machine, state_machine_source) = read_telemetry_json_asset(
            mpq_directory,
            storage,
            &normalized_original,
            TelemetryJsonKind::StateMachine,
        )?;
        if entity_disabled {
            silence_disabled_state_machine(&mut state_machine);
            restore_disabled_motion_dependencies(&mut state_machine, mpq_directory, storage)?;
        }
        if state_machine_source.starts_with("DisabledMod:") {
            compatibility.push(AudioModCompatibility {
                target: normalized_original.clone(),
                action: "clone_disabled_state_machine_for_audio".to_string(),
                detail: "源状态机为空；仅在独立声纹路径恢复动作和转场，保留共享空文件，不恢复原声音和视觉事件。".to_string(),
            });
        }
        let (flippy_index, flippy_id, ground_id, original_audio_id) = {
            let states = state_machine
                .get("states")
                .and_then(serde_json::Value::as_array)
                .ok_or_else(|| format!("状态机缺少 states 数组: {state_machine_source}"))?;
            let flippy_index = states
                .iter()
                .position(|state| {
                    state
                        .get("_name")
                        .and_then(serde_json::Value::as_str)
                        .is_some_and(|name| name.eq_ignore_ascii_case("Flippy"))
                })
                .ok_or_else(|| format!("状态机没有 Flippy 状态: {state_machine_source}"))?;
            let ground_index = states
                .iter()
                .position(|state| {
                    state
                        .get("_name")
                        .and_then(serde_json::Value::as_str)
                        .is_some_and(|name| name.eq_ignore_ascii_case("Ground"))
                })
                .ok_or_else(|| format!("状态机没有 Ground 状态: {state_machine_source}"))?;
            let flippy_id = states[flippy_index]
                .get("stateId")
                .and_then(serde_json::Value::as_i64)
                .ok_or_else(|| format!("Flippy 状态缺少 stateId: {state_machine_source}"))?;
            let ground_id = states[ground_index]
                .get("stateId")
                .and_then(serde_json::Value::as_i64)
                .ok_or_else(|| format!("Ground 状态缺少 stateId: {state_machine_source}"))?;
            let original_audio_id = states[flippy_index]
                .get("audioId")
                .and_then(serde_json::Value::as_str)
                .map(str::trim)
                .filter(|value| !value.is_empty())
                .map(str::to_string);
            (flippy_index, flippy_id, ground_id, original_audio_id)
        };
        if !state_transition_exists(&state_machine, flippy_id, ground_id)
            || !state_transition_exists(&state_machine, ground_id, flippy_id)
        {
            return Err(format!(
                "#{rune_number:02} 的原状态机没有完整 Flippy ↔ Ground 循环，兼容优先模式拒绝改写转场: {state_machine_source}"
            ));
        }
        state_machine["states"][flippy_index]["audioId"] =
            serde_json::Value::String(format!("audio_telemetry_r{rune_number:02}"));
        if let Some(name) = state_machine.get_mut("name") {
            *name =
                serde_json::Value::String(format!("audio_telemetry_r{rune_number:02}_compatible"));
        }
        let telemetry_state_machine =
            format!("data/hd/items/audio_telemetry/runes/r{rune_number:02}_ground_heartbeat.json");
        unit_root["state_machine_filename"] =
            serde_json::Value::String(telemetry_state_machine.clone());

        redirect_state_machine_dependency(
            &mut document,
            &original_state_machine,
            &telemetry_state_machine,
        )?;

        write_file(
            &mpq_directory.join(telemetry_state_machine.replace('/', "\\")),
            serde_json::to_vec_pretty(&state_machine)
                .map_err(|error| format!("序列化符文地面心跳状态机失败: {error}"))?,
        )?;
        write_file(
            &path,
            serde_json::to_vec_pretty(&document)
                .map_err(|error| format!("序列化 HD 符文实体失败: {error}"))?,
        )?;
        compatibility.push(AudioModCompatibility {
            target: format!("#{rune_number:02} 符文状态机"),
            action: if original_audio_id.is_some() {
                "mix_original_audio".to_string()
            } else {
                "attach_in_place".to_string()
            },
            detail: format!(
                "从 {state_machine_source} 克隆；{}，将 Flippy.audioId 指向独立声纹{}。",
                if entity_disabled || state_machine_source.starts_with("DisabledMod:") {
                    "保留必要动作和双向转场，不恢复被屏蔽的视觉事件与原声音"
                } else {
                    "保留原动画、VFX、依赖和双向转场"
                },
                original_audio_id
                    .as_deref()
                    .map(|audio| format!("，原声音 {audio} 将混入新资源"))
                    .unwrap_or_default()
            ),
        });
        plans.push(RuneStatePlan {
            rune_number,
            original_audio_id,
        });
    }
    Ok(plans)
}

fn item_asset(document: &serde_json::Value, code: &str) -> Option<String> {
    document.as_array()?.iter().find_map(|row| {
        let object = row.as_object()?;
        object.iter().find_map(|(candidate, value)| {
            candidate.eq_ignore_ascii_case(code).then(|| {
                value
                    .get("asset")
                    .and_then(serde_json::Value::as_str)
                    .map(str::to_string)
            })?
        })
    })
}

fn set_item_asset(document: &mut serde_json::Value, code: &str, asset: &str) -> Result<(), String> {
    let rows = document
        .as_array_mut()
        .ok_or_else(|| "data/hd/items/items.json 不是数组".to_string())?;
    for row in rows {
        let Some(object) = row.as_object_mut() else {
            continue;
        };
        let Some(key) = object
            .keys()
            .find(|candidate| candidate.eq_ignore_ascii_case(code))
            .cloned()
        else {
            continue;
        };
        let value = object
            .get_mut(&key)
            .ok_or_else(|| format!("items.json 中 {code} 映射异常"))?;
        let target = value
            .as_object_mut()
            .ok_or_else(|| format!("items.json 中 {code} 不是对象"))?;
        target.insert(
            "asset".to_string(),
            serde_json::Value::String(asset.to_string()),
        );
        return Ok(());
    }
    Err(format!("items.json 缺少物品代码 {code}"))
}

fn copy_item_ui_sprites(
    mpq_directory: &Path,
    storage: Option<&crate::game_storage::Storage>,
    source_assets: &[&str],
    cloned_asset: &str,
) -> Result<usize, String> {
    let target_stem = cloned_asset.replace('\\', "/");
    let mut copied = 0;
    for suffix in std::iter::once(String::new()).chain((1..=16).map(|number| number.to_string())) {
        for ending in [".sprite", ".lowend.sprite"] {
            let mut bytes = None;
            for asset in source_assets {
                let source_stem = asset.replace('\\', "/");
                let source = format!("data/hd/global/ui/items/misc/{source_stem}{suffix}{ending}");
                let local = mpq_directory.join(source.replace('/', "\\"));
                bytes = if local.is_file() {
                    Some(std::fs::read(&local).map_err(|error| {
                        format!("读取源 Mod 物品图标失败 {}: {error}", local.display())
                    })?)
                } else if let Some(storage) = storage {
                    storage.read(&casc_path(&source)).ok()
                } else {
                    None
                };
                if bytes.is_some() {
                    break;
                }
            }
            let Some(bytes) = bytes else {
                continue;
            };
            let target = format!("data/hd/global/ui/items/misc/{target_stem}{suffix}{ending}");
            write_file(&mpq_directory.join(target.replace('/', "\\")), bytes)?;
            copied += 1;
        }
    }
    if copied == 0 {
        return Err(format!(
            "无法从候选映射 [{}] 找到 HD 背包/仓库图标资源；拒绝生成不可见物品",
            source_assets.join(", ")
        ));
    }
    Ok(copied)
}

fn item_entity_candidates(asset: &str) -> Vec<String> {
    let normalized = asset.replace('\\', "/").trim_matches('/').to_string();
    let mut candidates = Vec::new();
    if normalized.starts_with("misc/") {
        candidates.push(format!("data/hd/items/{normalized}.json"));
    } else {
        // misc item mappings are relative to data/hd/items/misc.
        candidates.push(format!("data/hd/items/misc/{normalized}.json"));
        candidates.push(format!("data/hd/items/{normalized}.json"));
    }
    candidates
}

fn read_item_entity_asset(
    mpq_directory: &Path,
    storage: Option<&crate::game_storage::Storage>,
    asset: &str,
) -> Result<(serde_json::Value, String, String), String> {
    let mut errors = Vec::new();
    for candidate in item_entity_candidates(asset) {
        match read_telemetry_json_asset(
            mpq_directory,
            storage,
            &candidate,
            TelemetryJsonKind::Entity,
        ) {
            Ok((document, source)) => return Ok((document, source, candidate)),
            // An explicit override must not be bypassed by another path.
            Err(error) if mpq_directory.join(&candidate).is_file() => return Err(error),
            Err(error) => errors.push(error),
        }
    }
    Err(format!(
        "无法解析 items.json 资源映射 {asset}: {}",
        errors.join("；")
    ))
}

fn resolve_item_entity_asset(
    mpq_directory: &Path,
    storage: Option<&crate::game_storage::Storage>,
    preferred_asset: &str,
    baseline_asset: Option<&str>,
) -> Result<ResolvedItemEntityAsset, String> {
    match read_item_entity_asset(mpq_directory, storage, preferred_asset) {
        Ok((document, source, _)) => Ok(ResolvedItemEntityAsset {
            document,
            source,
            asset: preferred_asset.to_string(),
            used_baseline_mapping: false,
            preferred_error: None,
        }),
        Err(preferred_error) => {
            if item_entity_candidates(preferred_asset)
                .iter()
                .any(|candidate| mpq_directory.join(candidate).is_file())
            {
                return Err(preferred_error);
            }
            let baseline_asset = baseline_asset
                .map(str::trim)
                .filter(|asset| !asset.is_empty())
                .filter(|asset| !asset.eq_ignore_ascii_case(preferred_asset));
            let Some(baseline_asset) = baseline_asset else {
                return Err(preferred_error);
            };
            match read_item_entity_asset(mpq_directory, storage, baseline_asset) {
                Ok((document, source, _)) => Ok(ResolvedItemEntityAsset {
                    document,
                    source,
                    asset: baseline_asset.to_string(),
                    used_baseline_mapping: true,
                    preferred_error: Some(preferred_error),
                }),
                Err(baseline_error) => Err(format!(
                    "源 Mod 映射与游戏基线映射均无法解析。源映射：{preferred_error}；基线映射：{baseline_error}"
                )),
            }
        }
    }
}

fn strip_item_formatting(value: &str) -> String {
    let base = value.split('|').next().unwrap_or(value);
    let mut output = String::new();
    let mut characters = base.chars().peekable();
    while let Some(character) = characters.next() {
        if character == '\u{00ff}' && characters.peek() == Some(&'c') {
            let _ = characters.next();
            // D2 color controls are normally one character (ÿc1). A few Mods
            // use a semicolon tag (ÿc;SC); discard that compact tag as well.
            if characters.peek() == Some(&';') {
                let _ = characters.next();
                while characters
                    .peek()
                    .is_some_and(|next| next.is_ascii_uppercase())
                {
                    let _ = characters.next();
                }
            } else {
                let _ = characters.next();
            }
            continue;
        }
        output.push(character);
    }
    output.trim().trim_matches('★').trim().to_string()
}

fn load_item_localization(
    mpq_directory: &Path,
    storage: Option<&crate::game_storage::Storage>,
) -> Result<HashMap<String, (String, String)>, String> {
    let relative = "data/local/lng/strings/item-names.json";
    // Prefer the game's own localization so a visual Mod's decorations do not
    // leak into persisted statistics. Fall back to the copied Mod if necessary.
    let text = if let Some(storage) = storage {
        read_casc_utf8(storage, relative).or_else(|_| {
            let local = mpq_directory.join(relative);
            read_utf8(&local)
        })?
    } else {
        read_utf8(&mpq_directory.join(relative))?
    };
    let rows: serde_json::Value =
        serde_json::from_str(text.strip_prefix('\u{feff}').unwrap_or(&text))
            .map_err(|error| format!("解析物品名称本地化失败: {error}"))?;
    Ok(rows
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|row| {
            let key = row
                .get("Key")
                .or_else(|| row.get("key"))
                .and_then(serde_json::Value::as_str)?;
            let english = row
                .get("enUS")
                .and_then(serde_json::Value::as_str)
                .map(strip_item_formatting)
                .filter(|value| !value.is_empty())?;
            let chinese = row
                .get("zhCN")
                .or_else(|| row.get("zhTW"))
                .and_then(serde_json::Value::as_str)
                .map(strip_item_formatting)
                .filter(|value| !value.is_empty())
                .unwrap_or_else(|| english.clone());
            Some((key.to_ascii_lowercase(), (chinese, english)))
        })
        .collect())
}

fn is_missing_compatibility_asset_error(error: &str) -> bool {
    error.contains("CascLib reported error 0x2 (CascOpenFile)")
}

fn patch_item_unit_definitions(
    mpq_directory: &Path,
    storage: Option<&crate::game_storage::Storage>,
    items_document: &mut serde_json::Value,
    baseline_items_document: Option<&serde_json::Value>,
    definitions: &[SupportedItemDefinition],
    localization: &HashMap<String, (String, String)>,
    compatibility: &mut Vec<AudioModCompatibility>,
) -> Result<Vec<ItemStatePlan>, String> {
    let mut plans = Vec::with_capacity(definitions.len());
    for definition in definitions {
        let original_asset = item_asset(items_document, definition.code)
            .ok_or_else(|| format!("items.json 缺少物品代码 {}", definition.code))?;
        let normalized_asset = original_asset.replace('\\', "/");
        if normalized_asset.contains("d2rhub_audio/")
            || normalized_asset.contains("audio_telemetry/")
        {
            return Err(format!(
                "物品 {} 已指向旧版 D2RHub 资源；请选原始 Mod，而不是加工后的输出",
                definition.code
            ));
        }
        let baseline_asset =
            baseline_items_document.and_then(|document| item_asset(document, definition.code));
        let resolved_entity = resolve_item_entity_asset(
            mpq_directory,
            storage,
            &original_asset,
            baseline_asset.as_deref(),
        )?;
        let entity_source = resolved_entity.source.clone();
        let entity_asset = resolved_entity.asset.clone();
        let used_baseline_mapping = resolved_entity.used_baseline_mapping;
        let preferred_error = resolved_entity.preferred_error.clone();
        if entity_source.starts_with("DisabledMod:") {
            compatibility.push(AudioModCompatibility {
                target: format!("{} ({})", definition.fallback_name, definition.code),
                action: "rebuild_disabled_entity_for_audio".to_string(),
                detail: format!(
                    "{entity_source}；只构建无模型声纹实体，原屏蔽文件和其他物品保持不变。"
                ),
            });
        }
        let mut document = resolved_entity.document;
        let entity_disabled = entity_source.starts_with("DisabledMod:")
            || local_json_is_disabled(mpq_directory, "data/hd/items/items.json")?;
        if entity_disabled && !entity_source.starts_with("DisabledMod:") {
            document = disabled_entity_from_baseline(document)?;
        }
        if entity_disabled {
            restore_disabled_motion_dependencies(&mut document, mpq_directory, storage)?;
        }
        let entities = document
            .get_mut("entities")
            .and_then(serde_json::Value::as_array_mut)
            .ok_or_else(|| format!("物品实体缺少 entities 数组: {entity_source}"))?;
        let components = entities
            .iter_mut()
            .filter_map(|entity| entity.get_mut("components"))
            .filter_map(serde_json::Value::as_array_mut)
            .find(|components| {
                components.iter().any(|component| {
                    component.get("type").and_then(serde_json::Value::as_str)
                        == Some("UnitRootComponent")
                })
            })
            .ok_or_else(|| format!("物品实体缺少 UnitRootComponent: {entity_source}"))?;
        let unit_root = components
            .iter_mut()
            .find(|component| {
                component.get("type").and_then(serde_json::Value::as_str)
                    == Some("UnitRootComponent")
            })
            .ok_or_else(|| format!("物品实体缺少 UnitRootComponent: {entity_source}"))?;
        let original_state_machine = unit_root
            .get("state_machine_filename")
            .and_then(serde_json::Value::as_str)
            .ok_or_else(|| format!("物品实体缺少落地状态机路径: {entity_source}"))?
            .to_string();
        let normalized_original = original_state_machine.replace('\\', "/");
        if normalized_original.contains("/d2rhub_audio/")
            || normalized_original.contains("/audio_telemetry/")
        {
            return Err(format!(
                "物品 {} 已指向旧版 D2RHub 状态机；请选原始 Mod",
                definition.code
            ));
        }
        let (mut state_machine, state_machine_source) = match read_telemetry_json_asset(
            mpq_directory,
            storage,
            &normalized_original,
            TelemetryJsonKind::StateMachine,
        ) {
            Ok(asset) => asset,
            Err(error) if is_missing_compatibility_asset_error(&error) => {
                compatibility.push(AudioModCompatibility {
                        target: format!("{} ({})", definition.fallback_name, definition.code),
                        action: "skip_missing_original_state_machine".to_string(),
                        detail: format!(
                            "原始状态机 {normalized_original} 无法从源 Mod 或本机 D2R CASC 读取，已保留该物品原配置并跳过声纹注入；其他物品继续按兼容模式处理。详情：{error}"
                        ),
                    });
                continue;
            }
            Err(error) => return Err(error),
        };
        if entity_disabled {
            silence_disabled_state_machine(&mut state_machine);
            restore_disabled_motion_dependencies(&mut state_machine, mpq_directory, storage)?;
        }
        if state_machine_source.starts_with("DisabledMod:") {
            compatibility.push(AudioModCompatibility {
                target: normalized_original.clone(),
                action: "clone_disabled_state_machine_for_audio".to_string(),
                detail: "源状态机为空；仅在独立声纹路径恢复动作和转场，保留共享空文件，不恢复原声音和视觉事件。".to_string(),
            });
        }
        let (flippy_index, flippy_id, ground_id, original_audio_id) = {
            let states = state_machine
                .get("states")
                .and_then(serde_json::Value::as_array)
                .ok_or_else(|| format!("状态机缺少 states 数组: {state_machine_source}"))?;
            let flippy_index = states
                .iter()
                .position(|state| {
                    state
                        .get("_name")
                        .and_then(serde_json::Value::as_str)
                        .is_some_and(|name| name.eq_ignore_ascii_case("Flippy"))
                })
                .ok_or_else(|| format!("状态机没有 Flippy 状态: {state_machine_source}"))?;
            let ground_index = states
                .iter()
                .position(|state| {
                    state
                        .get("_name")
                        .and_then(serde_json::Value::as_str)
                        .is_some_and(|name| name.eq_ignore_ascii_case("Ground"))
                })
                .ok_or_else(|| format!("状态机没有 Ground 状态: {state_machine_source}"))?;
            let flippy_id = states[flippy_index]
                .get("stateId")
                .and_then(serde_json::Value::as_i64)
                .ok_or_else(|| format!("Flippy 状态缺少 stateId: {state_machine_source}"))?;
            let ground_id = states[ground_index]
                .get("stateId")
                .and_then(serde_json::Value::as_i64)
                .ok_or_else(|| format!("Ground 状态缺少 stateId: {state_machine_source}"))?;
            let original_audio_id = states[flippy_index]
                .get("audioId")
                .and_then(serde_json::Value::as_str)
                .map(str::trim)
                .filter(|value| !value.is_empty())
                .map(str::to_string);
            (flippy_index, flippy_id, ground_id, original_audio_id)
        };
        if !state_transition_exists(&state_machine, flippy_id, ground_id)
            || !state_transition_exists(&state_machine, ground_id, flippy_id)
        {
            return Err(format!(
                "物品 {} 的原状态机没有完整 Flippy ↔ Ground 循环，兼容优先模式拒绝改写: {state_machine_source}",
                definition.code
            ));
        }

        let sound_id = format!("audio_telemetry_i{:02}", definition.item_id);
        state_machine["states"][flippy_index]["audioId"] = serde_json::Value::String(sound_id);
        if let Some(name) = state_machine.get_mut("name") {
            *name = serde_json::Value::String(format!(
                "audio_telemetry_i{:02}_{}_compatible",
                definition.item_id, definition.code
            ));
        }
        let telemetry_state_machine = format!(
            "data/hd/items/audio_telemetry/state_machines/i{:02}_{}_ground_heartbeat.json",
            definition.item_id, definition.code
        );
        unit_root["state_machine_filename"] =
            serde_json::Value::String(telemetry_state_machine.clone());
        redirect_state_machine_dependency(
            &mut document,
            &original_state_machine,
            &telemetry_state_machine,
        )?;

        let cloned_asset = format!(
            "audio_telemetry/items/i{:02}_{}",
            definition.item_id, definition.code
        );
        let cloned_entity_path =
            mpq_directory.join(format!("data/hd/items/misc/{cloned_asset}.json"));
        write_file(
            &mpq_directory.join(telemetry_state_machine.replace('/', "\\")),
            serde_json::to_vec_pretty(&state_machine)
                .map_err(|error| format!("序列化物品地面状态机失败: {error}"))?,
        )?;
        write_file(
            &cloned_entity_path,
            serde_json::to_vec_pretty(&document)
                .map_err(|error| format!("序列化物品实体失败: {error}"))?,
        )?;
        let mut sprite_assets = vec![original_asset.as_str()];
        if !entity_asset.eq_ignore_ascii_case(&original_asset) {
            sprite_assets.push(entity_asset.as_str());
        }
        let copied_sprites =
            copy_item_ui_sprites(mpq_directory, storage, &sprite_assets, &cloned_asset)?;
        set_item_asset(items_document, definition.code, &cloned_asset)?;

        let (name, name_en) = localization
            .get(&definition.code.to_ascii_lowercase())
            .cloned()
            .unwrap_or_else(|| {
                (
                    definition.fallback_name.to_string(),
                    definition.fallback_name_en.to_string(),
                )
            });
        let entry = ItemCatalogEntry {
            item_id: definition.item_id,
            code: definition.code.to_string(),
            category: definition.category.to_string(),
            name,
            name_en,
            asset: cloned_asset,
        };
        compatibility.push(AudioModCompatibility {
            target: format!("{} ({})", entry.name, entry.code),
            action: if used_baseline_mapping {
                "clone_with_baseline_entity_mapping".to_string()
            } else if original_audio_id.is_some() {
                "mix_original_audio".to_string()
            } else {
                "clone_and_attach".to_string()
            },
            detail: format!(
                "从 {entity_source} 克隆为独立实体；{}，按 [{}] 的优先级复制 {copied_sprites} 个背包/仓库 sprite 资源，替换克隆体的 Flippy.audioId{}{}。",
                if entity_disabled { "使用无模型声纹实体，保留必要动作和双向转场" }
                else if state_machine_source.starts_with("DisabledMod:") { "保留源实体，补充必要动作和双向转场，不恢复状态机视觉事件与原声音" }
                else { "保留原模型、VFX、动画、依赖和双向转场" },
                sprite_assets.join(", "),
                original_audio_id
                    .as_deref()
                    .map(|audio| format!("，并混入原声音 {audio}"))
                    .unwrap_or_default(),
                preferred_error
                    .as_deref()
                    .map(|error| format!("；源映射缺少可解析世界实体，已按同一物品代码使用游戏基线映射 {entity_asset}。原解析信息：{error}"))
                    .unwrap_or_default()
            ),
        });
        plans.push(ItemStatePlan {
            entry,
            original_audio_id,
        });
    }
    Ok(plans)
}

fn patch_sounds(
    mut table: TsvTable,
    rune_plans: &[RuneStatePlan],
    item_plans: &[ItemStatePlan],
    _compatibility: &mut Vec<AudioModCompatibility>,
) -> Result<(TsvTable, Vec<SoundDefinition>), String> {
    let mut next_index = table.max_number("*Index")? + 1;
    let rune_template = table
        .row_by("Sound", "item_rune_hd")
        .or_else(|_| table.row_by("Sound", "item_rune"))?;
    let mut definitions = Vec::with_capacity(rune_plans.len() + item_plans.len());

    for plan in rune_plans {
        let rune_number = plan.rune_number;
        let marker = TelemetryMarker::Rune { rune_number };
        let sound = format!("audio_telemetry_r{rune_number:02}");
        let relative_path = format!("audio_telemetry\\runes\\r{rune_number:02}.flac");
        let (mut row, source_filename) = if let Some(original_audio_id) = &plan.original_audio_id {
            let mut current = original_audio_id.clone();
            let sound_column = table.column("Sound")?;
            let filename_column = table.column("FileName")?;
            let redirect_column = table.column("Redirect").ok();
            let compound_column = table.column("Compound").ok();
            let mut resolved = None;
            for _ in 0..8 {
                let candidate = table
                    .rows
                    .iter()
                    .find(|row| row[sound_column].eq_ignore_ascii_case(&current))
                    .cloned()
                    .ok_or_else(|| {
                        format!(
                            "#{rune_number:02} 的 Flippy.audioId={original_audio_id} 在 sounds.txt 中不存在"
                        )
                    })?;
                if let Some(redirect) = redirect_column
                    .and_then(|index| candidate.get(index))
                    .map(String::as_str)
                    .filter(|value| !value.trim().is_empty())
                {
                    current = redirect.to_string();
                    continue;
                }
                if compound_column
                    .and_then(|index| candidate.get(index))
                    .is_some_and(|value| !value.trim().is_empty() && value.trim() != "0")
                {
                    return Err(format!(
                        "#{rune_number:02} 的原声音 {original_audio_id} 是 Compound 声音；兼容优先模式无法证明单文件混音无损"
                    ));
                }
                let filename = candidate[filename_column].trim().to_string();
                if filename.is_empty() {
                    return Err(format!(
                        "#{rune_number:02} 的原声音 {original_audio_id} 没有可混音的 FileName"
                    ));
                }
                resolved = Some((candidate, filename));
                break;
            }
            resolved.ok_or_else(|| {
                format!("#{rune_number:02} 的原声音 {original_audio_id} Redirect 链过长")
            })?
        } else {
            (rune_template.clone(), String::new())
        };
        table.set(&mut row, "Sound", &sound)?;
        table.set(&mut row, "*Index", next_index.to_string())?;
        table.set(&mut row, "FileName", &relative_path)?;
        set_if_present(&table, &mut row, "Redirect", "");
        if plan.original_audio_id.is_none() {
            configure_sound_row(&table, &mut row, SoundRole::RuneGroundHeartbeat);
        }
        table.rows.push(row);
        definitions.push(SoundDefinition {
            marker,
            group: SoundAssetGroup::Rune,
            sound,
            relative_path,
            source_filename: (!source_filename.is_empty()).then_some(source_filename),
            source_gain: 1.0,
            output_root: "data/hd/global/sfx",
        });
        next_index += 1;
    }

    for plan in item_plans {
        let marker = TelemetryMarker::Item {
            item_id: plan.entry.item_id,
        };
        let sound = format!("audio_telemetry_i{:02}", plan.entry.item_id);
        let relative_path = format!(
            "audio_telemetry\\items\\i{:02}_{}.flac",
            plan.entry.item_id, plan.entry.code
        );
        let (mut row, source_filename) = if let Some(original_audio_id) = &plan.original_audio_id {
            let mut current = original_audio_id.clone();
            let sound_column = table.column("Sound")?;
            let filename_column = table.column("FileName")?;
            let redirect_column = table.column("Redirect").ok();
            let compound_column = table.column("Compound").ok();
            let mut resolved = None;
            for _ in 0..8 {
                let candidate = table
                    .rows
                    .iter()
                    .find(|row| row[sound_column].eq_ignore_ascii_case(&current))
                    .cloned()
                    .ok_or_else(|| {
                        format!(
                            "物品 {} 的 Flippy.audioId={original_audio_id} 在 sounds.txt 中不存在",
                            plan.entry.code
                        )
                    })?;
                if let Some(redirect) = redirect_column
                    .and_then(|index| candidate.get(index))
                    .map(String::as_str)
                    .filter(|value| !value.trim().is_empty())
                {
                    current = redirect.to_string();
                    continue;
                }
                if compound_column
                    .and_then(|index| candidate.get(index))
                    .is_some_and(|value| !value.trim().is_empty() && value.trim() != "0")
                {
                    return Err(format!(
                        "物品 {} 的原声音 {original_audio_id} 是 Compound 声音；兼容优先模式无法证明单文件混音无损",
                        plan.entry.code
                    ));
                }
                let filename = candidate[filename_column].trim().to_string();
                if filename.is_empty() {
                    return Err(format!(
                        "物品 {} 的原声音 {original_audio_id} 没有可混音的 FileName",
                        plan.entry.code
                    ));
                }
                resolved = Some((candidate, filename));
                break;
            }
            resolved.ok_or_else(|| {
                format!(
                    "物品 {} 的原声音 {original_audio_id} Redirect 链过长",
                    plan.entry.code
                )
            })?
        } else {
            (rune_template.clone(), String::new())
        };
        table.set(&mut row, "Sound", &sound)?;
        table.set(&mut row, "*Index", next_index.to_string())?;
        table.set(&mut row, "FileName", &relative_path)?;
        set_if_present(&table, &mut row, "Redirect", "");
        if plan.original_audio_id.is_none() {
            configure_sound_row(&table, &mut row, SoundRole::RuneGroundHeartbeat);
        }
        table.rows.push(row);
        definitions.push(SoundDefinition {
            marker,
            group: SoundAssetGroup::Item,
            sound,
            relative_path,
            source_filename: (!source_filename.is_empty()).then_some(source_filename),
            source_gain: 1.0,
            output_root: "data/hd/global/sfx",
        });
        next_index += 1;
    }

    Ok((table, definitions))
}

fn sanitize_scene_key(value: &str, area_id: u32) -> String {
    let mut output = String::new();
    let mut underscore = false;
    for character in value.chars() {
        if character.is_ascii_alphanumeric() {
            output.push(character.to_ascii_lowercase());
            underscore = false;
        } else if !underscore && !output.is_empty() {
            output.push('_');
            underscore = true;
        }
    }
    while output.ends_with('_') {
        output.pop();
    }
    if output.is_empty() {
        format!("area_{area_id}")
    } else {
        format!("area_{area_id}_{output}")
    }
}

fn strip_level_annotation(value: &str) -> String {
    let trimmed = value.trim();
    trimmed
        .rfind('[')
        .filter(|&index| trimmed.ends_with(']') && index > 0)
        .map(|index| trimmed[..index].trim().to_string())
        .unwrap_or_else(|| trimmed.to_string())
}

fn load_area_localization(
    mpq_directory: &Path,
    storage: Option<&crate::game_storage::Storage>,
) -> Result<HashMap<String, (String, String)>, String> {
    let relative = "data/local/lng/strings/levels.json";
    let local = mpq_directory.join(relative);
    let text = if local.is_file() {
        read_utf8(&local)?
    } else if let Some(storage) = storage {
        read_casc_utf8(storage, relative)?
    } else {
        return Ok(HashMap::new());
    };
    let document = parse_json_value(&text)
        .map_err(|error| format!("解析地图本地化 levels.json 失败: {error}"))?;
    let rows = match document {
        serde_json::Value::Array(rows) => rows,
        _ => return Err("解析地图本地化 levels.json 失败: 顶层必须是数组".to_string()),
    };
    Ok(rows
        .into_iter()
        .filter_map(|row| {
            let key = row.get("Key")?.as_str()?.trim();
            if key.is_empty() {
                return None;
            }
            let english = row
                .get("enUS")
                .and_then(serde_json::Value::as_str)
                .map(strip_level_annotation)
                .filter(|value| !value.is_empty())
                .unwrap_or_else(|| key.to_string());
            let chinese = row
                .get("zhCN")
                .or_else(|| row.get("zhTW"))
                .and_then(serde_json::Value::as_str)
                .map(strip_level_annotation)
                .filter(|value| !value.is_empty())
                .unwrap_or_else(|| english.clone());
            Some((key.to_ascii_lowercase(), (chinese, english)))
        })
        .collect())
}

fn collect_areas_localized(
    levels: &TsvTable,
    localization: &HashMap<String, (String, String)>,
) -> Result<Vec<AreaCatalogEntry>, String> {
    let id = levels.column("Id")?;
    let name = levels.column("Name")?;
    let level_name = levels.column("LevelName").unwrap_or(name);
    let mut areas = levels
        .rows
        .iter()
        .filter_map(|row| {
            let area_id = row[id].trim().parse::<u32>().ok()?;
            if !(1..=MAX_AREA_ID).contains(&area_id) {
                return None;
            }
            let internal_name = row[name].trim();
            let display_name = row[level_name].trim();
            if internal_name.is_empty() || internal_name.eq_ignore_ascii_case("null") {
                return None;
            }
            let lookup_key = if display_name.is_empty() {
                internal_name
            } else {
                display_name
            };
            let localized = localization.get(&lookup_key.to_ascii_lowercase());
            let scene_name = localized
                .map(|(chinese, _)| chinese.as_str())
                .unwrap_or(lookup_key);
            let scene_name_en = localized
                .map(|(_, english)| english.as_str())
                .unwrap_or(lookup_key);
            let kind = if internal_name.to_ascii_lowercase().contains(" - town")
                || matches!(area_id, 1 | 40 | 75 | 103 | 109)
            {
                LocationKind::Town
            } else {
                LocationKind::Wilderness
            };
            Some(AreaCatalogEntry {
                area_id,
                scene_key: sanitize_scene_key(scene_name, area_id),
                scene_name: scene_name.to_string(),
                scene_name_en: scene_name_en.to_string(),
                kind,
            })
        })
        .collect::<Vec<_>>();
    areas.sort_by_key(|area| area.area_id);
    areas.dedup_by_key(|area| area.area_id);
    if areas.is_empty() {
        return Err("levels.txt 中没有可编码的 Area Id".to_string());
    }
    Ok(areas)
}

fn resolve_audio_source(
    mpq_directory: &Path,
    storage: Option<&crate::game_storage::Storage>,
    filename: &str,
    cache_directory: &Path,
    cache_key: &str,
) -> Result<ResolvedAudioSource, String> {
    if filename.trim().is_empty() {
        return Ok(ResolvedAudioSource {
            path: None,
            label: "Mod:空声音引用（静音）".into(),
        });
    }
    let normalized = filename.replace('\\', "/");
    let mut candidates = vec![normalized.clone()];
    if let Some(stem) = normalized.strip_suffix("_hd.flac") {
        candidates.push(format!("{stem}.flac"));
    }
    for root in [
        "data/hd/global/sfx",
        "data/hd/global/music",
        "data/global/music",
    ] {
        for candidate in &candidates {
            let local = mpq_directory.join(root).join(candidate);
            if local.is_file() {
                let is_empty = local
                    .metadata()
                    .map_err(|error| format!("读取声音资源信息失败 {}: {error}", local.display()))?
                    .len()
                    == 0;
                return Ok(ResolvedAudioSource {
                    path: (!is_empty).then_some(local),
                    label: if is_empty {
                        format!("Mod:{root}/{candidate}（空文件静音占位）")
                    } else {
                        format!("Mod:{root}/{candidate}")
                    },
                });
            }
        }
    }
    let storage = storage.ok_or_else(|| {
        format!("Mod 中找不到声音 {filename}，且没有可用的 D2R CASC；无法保留原声")
    })?;
    for root in [
        "data:data\\hd\\global\\sfx",
        "data:data\\hd\\global\\music",
        "data:data\\global\\music",
    ] {
        for candidate in &candidates {
            let internal = format!("{root}\\{}", candidate.replace('/', "\\"));
            if let Ok(bytes) = storage.read(&internal) {
                if bytes.is_empty() {
                    return Ok(ResolvedAudioSource {
                        path: None,
                        label: format!("CASC:{root}\\{candidate}（空文件静音占位）"),
                    });
                }
                let safe_key = cache_key
                    .chars()
                    .map(|character| {
                        if character.is_ascii_alphanumeric() || matches!(character, '-' | '_') {
                            character
                        } else {
                            '_'
                        }
                    })
                    .collect::<String>();
                let path = cache_directory.join(format!("{safe_key}.flac"));
                write_file(&path, bytes)?;
                return Ok(ResolvedAudioSource {
                    path: Some(path),
                    label: format!("CASC:{root}\\{candidate}"),
                });
            }
        }
    }
    Err(format!("在 Mod 与 D2R CASC 中都找不到声音资源 {filename}"))
}

#[cfg(test)]
fn write_marker_flac(
    path: &Path,
    marker: TelemetryMarker,
    source_audio: Option<&Path>,
    config: MarkerConfig,
) -> Result<f32, String> {
    write_marker_flac_with_source_gain(path, marker, source_audio, 1.0, config)
}

fn write_marker_flac_with_source_gain(
    path: &Path,
    marker: TelemetryMarker,
    source_audio: Option<&Path>,
    source_gain: f32,
    config: MarkerConfig,
) -> Result<f32, String> {
    if !source_gain.is_finite() || !(0.0..=1.0).contains(&source_gain) {
        return Err(format!("源音频增益必须位于 0-1，收到 {source_gain}"));
    }
    let (mut samples, mut sample_rate, channels, bits_per_sample) =
        if let Some(source) = source_audio {
            decode_flac(source)?
        } else {
            let frames = 48_000 / 3;
            (vec![0i32; frames * 2], 48_000, 2, 16)
        };
    if source_audio.is_some() && source_gain < 1.0 {
        for sample in &mut samples {
            *sample = (*sample as f64 * source_gain as f64).round() as i32;
        }
    }
    if sample_rate < MIN_SAMPLE_RATE {
        samples = resample_interleaved_i32(&samples, channels as usize, sample_rate, 48_000);
        sample_rate = 48_000;
    }
    let repeating = matches!(
        marker,
        TelemetryMarker::Area { .. } | TelemetryMarker::Frontend
    );
    // Half-second scene heartbeat; the host allows three intervals before departure.
    let interval = sample_rate as usize / 2 * channels as usize;
    if repeating {
        samples.resize(samples.len().div_ceil(interval).max(1) * interval, 0);
    }
    let expected_detections = if repeating {
        samples.len().div_ceil(interval)
    } else {
        1
    };
    if repeating {
        for chunk in samples.chunks_mut(interval) {
            let mut marked = chunk.to_vec();
            embed_marker(
                &mut marked,
                channels as usize,
                bits_per_sample,
                sample_rate,
                marker,
                config,
            )?;
            chunk.copy_from_slice(&marked);
        }
    } else {
        embed_marker(
            &mut samples,
            channels as usize,
            bits_per_sample,
            sample_rate,
            marker,
            config,
        )?;
    }
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|error| format!("创建音频目录失败 {}: {error}", parent.display()))?;
    }
    encode_flac(path, &samples, sample_rate, channels, bits_per_sample)?;
    let (verified, rate, verified_channels, verified_bits) = decode_flac(path)?;
    let mono = interleaved_i32_to_mono(&verified, verified_channels as usize, verified_bits)?;
    let detections = detect_markers(&mono, rate, config.detection_threshold)
        .into_iter()
        .filter(|detection| detection.marker == marker)
        .collect::<Vec<_>>();
    let verified = detections.len() == expected_detections;
    if !verified {
        return Err(format!(
            "生成的 {:?} FLAC 自检失败：应识别 {expected_detections} 次，实际识别 {} 次",
            marker,
            detections.len()
        ));
    }
    Ok(detections
        .iter()
        .map(|detection| detection.confidence)
        .fold(f32::INFINITY, f32::min))
}

fn default_output_parent(game_root: Option<&Path>, source: Option<&Path>) -> PathBuf {
    if let Some(game_root) = game_root {
        return game_root.join("mods");
    }
    source
        .and_then(Path::parent)
        .unwrap_or_else(|| Path::new("."))
        .join("D2R-Audio-Mod-Output")
}

fn asset_label(
    marker: TelemetryMarker,
    area_catalog: &[AreaCatalogEntry],
    item_catalog: &[ItemCatalogEntry],
) -> String {
    match marker {
        TelemetryMarker::Rune { rune_number } => {
            let rune = rune_data::get_rune_name(rune_number).unwrap_or("未知符文");
            format!("#{rune_number:02} {rune}")
        }
        TelemetryMarker::Item { item_id } => item_catalog
            .iter()
            .find(|item| item.item_id == item_id)
            .map(|item| format!("{} ({})", item.name, item.code))
            .unwrap_or_else(|| format!("物品 #{item_id}")),
        TelemetryMarker::Area { area_id } => area_catalog
            .iter()
            .find(|area| area.area_id == area_id)
            .map(|area| format!("{} (Area {area_id})", area.scene_name))
            .unwrap_or_else(|| format!("Area {area_id}")),
        TelemetryMarker::Frontend => "主界面".to_string(),
        TelemetryMarker::Hostile => "敌对提示".to_string(),
    }
}

fn audio_feature_fingerprint(request: &BuildAudioModRequest) -> String {
    let mut categories = normalize_tracked_categories(&request.tracked_categories);
    categories.sort();
    let coverage = if request.area_coverage == AudioAreaCoverage::None {
        "none"
    } else {
        "all_areas"
    };
    let gain = request.gain_db.unwrap_or(MarkerConfig::default().gain_db);
    format!(
        "audio-v{AUDIO_TELEMETRY_FEATURE_RECIPE_VERSION};protocol={PROTOCOL_VERSION};areas={coverage};track={};gain_mdb={}",
        categories.join(","),
        (gain * 1_000.0).round() as i32
    )
}

fn audio_feature_group(fingerprint: String, reused_from_source: bool) -> ModFeatureGroup {
    ModFeatureGroup {
        id: AUDIO_TELEMETRY_FEATURE_ID.to_string(),
        recipe_version: AUDIO_TELEMETRY_FEATURE_RECIPE_VERSION,
        fingerprint,
        reused_from_source,
    }
}

fn room_tools_feature_group(reused_from_source: bool) -> ModFeatureGroup {
    ModFeatureGroup {
        id: IN_GAME_ROOM_TOOLS_FEATURE_ID.to_string(),
        recipe_version: IN_GAME_ROOM_TOOLS_FEATURE_RECIPE_VERSION,
        fingerprint: format!("room-tools-v{IN_GAME_ROOM_TOOLS_FEATURE_RECIPE_VERSION}"),
        reused_from_source,
    }
}

fn auto_exit_on_death_fingerprint() -> String {
    format!(
        "auto-exit-on-death-v{AUTO_EXIT_ON_DEATH_FEATURE_RECIPE_VERSION};trigger_ms={};commit_ms={}",
        (AUTO_EXIT_ON_DEATH_TRIGGER_DELAY * 1_000.0).round() as u32,
        (AUTO_EXIT_ON_DEATH_COMMIT_DELAY * 1_000.0).round() as u32
    )
}

fn auto_exit_on_death_group_is_current(group: &ModFeatureGroup) -> bool {
    if group.id != AUTO_EXIT_ON_DEATH_FEATURE_ID
        || group.recipe_version != AUTO_EXIT_ON_DEATH_FEATURE_RECIPE_VERSION
    {
        return false;
    }
    let fingerprint = auto_exit_on_death_fingerprint();
    group.fingerprint == fingerprint
        // Accept the short-lived stateful r1 fingerprints and normalize them on the next build.
        || group.fingerprint == format!("{fingerprint};enabled=1")
        || group.fingerprint == format!("{fingerprint};enabled=0")
}

fn auto_exit_on_death_feature_group(reused_from_source: bool) -> ModFeatureGroup {
    ModFeatureGroup {
        id: AUTO_EXIT_ON_DEATH_FEATURE_ID.to_string(),
        recipe_version: AUTO_EXIT_ON_DEATH_FEATURE_RECIPE_VERSION,
        fingerprint: auto_exit_on_death_fingerprint(),
        reused_from_source,
    }
}

fn source_auto_exit_on_death_enabled(
    report: Option<&BuildAudioModReport>,
    mpq_directory: &Path,
) -> Option<bool> {
    let group = report?
        .feature_groups
        .iter()
        .find(|group| group.id == AUTO_EXIT_ON_DEATH_FEATURE_ID)?;
    if !auto_exit_on_death_group_is_current(group) {
        return None;
    }
    if auto_exit_on_death_layouts_are_current(mpq_directory, true) {
        Some(true)
    } else if auto_exit_on_death_layouts_are_current(mpq_directory, false) {
        Some(false)
    } else {
        None
    }
}

fn routed_pause_button_count(node: &serde_json::Value) -> Option<usize> {
    let accepts_esc = node.pointer("/fields/acceptsEscKeyEverywhere");
    let is_button = node.get("type").and_then(serde_json::Value::as_str) == Some("ButtonWidget");
    let returns_to_game =
        is_button && node.get("name").and_then(serde_json::Value::as_str) == Some("ReturnToGame");
    if (is_button || accepts_esc.is_some())
        && accepts_esc.and_then(serde_json::Value::as_bool) != Some(returns_to_game)
    {
        return None;
    }
    if returns_to_game
        && node
            .pointer("/fields/onClickMessage")
            .and_then(serde_json::Value::as_str)
            != Some("PanelManager:OpenPanel:D2RHubPauseReturnToGame")
    {
        return None;
    }
    let mut routed = 0;
    if node.get("type").and_then(serde_json::Value::as_str) == Some("ButtonWidget") {
        let name = node.get("name").and_then(serde_json::Value::as_str);
        if ![
            Some(KEYBOARD_GATEWAY_HUB),
            Some(KEYBOARD_CREATE_GATEWAY),
            Some(KEYBOARD_JOIN_GATEWAY),
        ]
        .contains(&name)
        {
            if node
                .pointer("/fields/navigation/left/name")
                .and_then(serde_json::Value::as_str)
                != Some(KEYBOARD_CREATE_GATEWAY)
                || node
                    .pointer("/fields/navigation/right/name")
                    .and_then(serde_json::Value::as_str)
                    != Some(KEYBOARD_JOIN_GATEWAY)
            {
                return None;
            }
            routed += 1;
        }
    }

    if let Some(children) = node.get("children") {
        for child in children.as_array()? {
            routed += routed_pause_button_count(child)?;
        }
    }
    Some(routed)
}

fn pause_keyboard_gateway_layout_is_current(document: &serde_json::Value) -> bool {
    if find_layout_node(document, "ReturnToGame")
        .and_then(|node| node.get("type"))
        .and_then(serde_json::Value::as_str)
        != Some("ButtonWidget")
    {
        return false;
    }
    if document
        .pointer("/fields/defaultWidget")
        .and_then(serde_json::Value::as_str)
        != Some(KEYBOARD_GATEWAY_HUB)
    {
        return false;
    }

    let Some(hub) = find_layout_node(document, KEYBOARD_GATEWAY_HUB) else {
        return false;
    };
    if hub
        .pointer("/fields/acceptsReturnKey")
        .and_then(serde_json::Value::as_bool)
        != Some(false)
        || hub
            .pointer("/fields/navigation/left/name")
            .and_then(serde_json::Value::as_str)
            != Some(KEYBOARD_CREATE_GATEWAY)
        || hub
            .pointer("/fields/navigation/right/name")
            .and_then(serde_json::Value::as_str)
            != Some(KEYBOARD_JOIN_GATEWAY)
    {
        return false;
    }

    for (name, action, select_direction, back_direction) in [
        (
            KEYBOARD_CREATE_GATEWAY,
            "PanelManager:OpenPanel:D2RHubKeyboardOpenCreate",
            "left",
            "right",
        ),
        (
            KEYBOARD_JOIN_GATEWAY,
            "PanelManager:OpenPanel:D2RHubKeyboardOpenJoin",
            "right",
            "left",
        ),
    ] {
        let Some(gateway) = find_layout_node(document, name) else {
            return false;
        };
        if gateway
            .pointer("/fields/acceptsReturnKey")
            .and_then(serde_json::Value::as_bool)
            != Some(true)
            || gateway
                .pointer("/fields/onClickMessage")
                .and_then(serde_json::Value::as_str)
                != Some(action)
            || gateway
                .pointer(&format!("/fields/navigation/{select_direction}/name"))
                .and_then(serde_json::Value::as_str)
                != Some(name)
            || gateway
                .pointer(&format!("/fields/navigation/{back_direction}/name"))
                .and_then(serde_json::Value::as_str)
                != Some(KEYBOARD_GATEWAY_HUB)
        {
            return false;
        }
    }

    routed_pause_button_count(document).is_some_and(|count| count > 0)
}

fn read_source_room_tool_layout(
    mpq_directory: &Path,
    relative_path: &str,
) -> Option<serde_json::Value> {
    read_utf8(&mpq_directory.join(relative_path))
        .ok()
        .and_then(|text| parse_json_value(&text).ok())
}

fn layout_has_direct_child_message(
    document: &serde_json::Value,
    field: &str,
    expected: &str,
) -> bool {
    document
        .get("children")
        .and_then(serde_json::Value::as_array)
        .is_some_and(|children| {
            children.iter().any(|child| {
                child
                    .get("fields")
                    .and_then(|fields| fields.get(field))
                    .and_then(serde_json::Value::as_str)
                    == Some(expected)
            })
        })
}

fn layout_has_direct_timed_message(
    document: &serde_json::Value,
    expected: &str,
    expected_time: f64,
) -> bool {
    document
        .get("children")
        .and_then(serde_json::Value::as_array)
        .is_some_and(|children| {
            children.iter().any(|child| {
                let fields = child.get("fields");
                fields
                    .and_then(|value| value.get("message"))
                    .and_then(serde_json::Value::as_str)
                    == Some(expected)
                    && fields
                        .and_then(|value| value.get("time"))
                        .and_then(serde_json::Value::as_f64)
                        .is_some_and(|time| (time - expected_time).abs() < f64::EPSILON)
            })
        })
}

fn layout_field_value_count(document: &serde_json::Value, expected: &str) -> usize {
    let own = document
        .get("fields")
        .and_then(serde_json::Value::as_object)
        .map_or(0, |fields| {
            fields
                .values()
                .filter(|value| value.as_str() == Some(expected))
                .count()
        });
    own + document
        .get("children")
        .and_then(serde_json::Value::as_array)
        .map_or(0, |children| {
            children
                .iter()
                .map(|child| layout_field_value_count(child, expected))
                .sum()
        })
}

fn source_room_tool_layouts_are_current(mpq_directory: &Path) -> Option<()> {
    let return_helper = read_source_room_tool_layout(
        mpq_directory,
        &format!("{UI_LAYOUTS_DIRECTORY}/D2RHubPauseReturnToGamehd.json"),
    )?;
    if !layout_has_direct_timed_message(
        &return_helper,
        "PanelManager:ClosePanel:D2RHubQuickRecreateEscArm",
        0.001,
    ) || !layout_has_direct_timed_message(&return_helper, "PausePanelMessage:Close", 0.005)
    {
        return None;
    }
    let lobby = read_source_room_tool_layout(mpq_directory, LOBBY_BACKGROUND_LAYOUT)?;
    if find_layout_node(&lobby, LOBBY_RETURN_HINT)? != &lobby_return_hint_widget() {
        return None;
    }
    let hud = read_source_room_tool_layout(mpq_directory, HUD_WARNINGS_LAYOUT)?;
    if layout_field_value_count(&hud, "PanelManager:ClosePanel:D2RHubQuickRecreateEscArm") != 0 {
        return None;
    }
    let toolbar_open = layout_has_direct_child_message(
        &hud,
        "message",
        "PanelManager:OpenPanel:D2RHubRoomToolbar",
    );
    let toolbar_closed = layout_has_direct_child_message(
        &hud,
        "message",
        "PanelManager:ClosePanel:D2RHubRoomToolbar",
    );
    if toolbar_open || !toolbar_closed {
        return None;
    }

    let esc_arm = read_source_room_tool_layout(
        mpq_directory,
        &format!("{UI_LAYOUTS_DIRECTORY}/D2RHubQuickRecreateEscArmhd.json"),
    )?;
    if esc_arm != quick_recreate_esc_arm_layout() {
        return None;
    }
    let toolbar = read_source_room_tool_layout(
        mpq_directory,
        &format!("{UI_LAYOUTS_DIRECTORY}/D2RHubRoomToolbarhd.json"),
    )?;
    if toolbar
        .pointer("/fields/rect/x")
        .and_then(serde_json::Value::as_i64)
        != Some(-9999)
        || toolbar
            .pointer("/fields/rect/y")
            .and_then(serde_json::Value::as_i64)
            != Some(-9999)
    {
        return None;
    }
    for action in [
        "PanelManager:OpenPanel:D2RHubQuickRecreateArm",
        "PanelManager:OpenPanel:D2RHubOpenCreateGame",
        "PanelManager:OpenPanel:D2RHubOpenJoinGame",
    ] {
        if !layout_has_direct_child_message(&toolbar, "onClickMessage", action) {
            return None;
        }
    }
    for (name, expected_x) in [
        ("D2RHubNextGame", ROOM_TOOL_NEXT_X),
        ("D2RHubCreateGame", ROOM_TOOL_CREATE_X),
        ("D2RHubJoinGame", ROOM_TOOL_JOIN_X),
    ] {
        let button = find_layout_node(&toolbar, name)?;
        if button
            .pointer("/fields/rect/x")
            .and_then(serde_json::Value::as_i64)
            != Some(expected_x)
            || button
                .pointer("/fields/rect/y")
                .and_then(serde_json::Value::as_i64)
                != Some(ROOM_TOOL_BUTTON_Y)
            || button
                .pointer("/fields/rect/scale")
                .and_then(serde_json::Value::as_f64)
                .is_none_or(|scale| (scale - ROOM_TOOL_BUTTON_SCALE).abs() > f64::EPSILON)
        {
            return None;
        }
    }
    let next_game = find_layout_node(&toolbar, "D2RHubNextGame")?;
    if next_game
        .pointer("/fields/tooltipString")
        .and_then(serde_json::Value::as_str)
        .is_none_or(|tooltip| tooltip.is_empty() || tooltip.starts_with('@'))
        || next_game
            .pointer("/fields/tooltipOffset/y")
            .and_then(serde_json::Value::as_i64)
            != Some(ROOM_TOOL_TOOLTIP_OFFSET_Y)
    {
        return None;
    }

    let arm = read_source_room_tool_layout(
        mpq_directory,
        &format!("{UI_LAYOUTS_DIRECTORY}/D2RHubQuickRecreateArmhd.json"),
    )?;
    let armed_next = find_layout_node(&arm, "D2RHubArmedNextGame")?;
    if arm.get("type").and_then(serde_json::Value::as_str) != Some("TooltipsPanel")
        || !layout_has_direct_child_message(
            &arm,
            "onClickMessage",
            "PanelManager:OpenPanel:D2RHubQuickRecreate",
        )
        || !layout_has_direct_timed_message(
            &arm,
            "PanelManager:ClosePanel:D2RHubQuickRecreateArm",
            QUICK_RECREATE_DOUBLE_CLICK_WINDOW_SECONDS,
        )
        || armed_next
            .pointer("/fields/rect/x")
            .and_then(serde_json::Value::as_i64)
            != Some(ROOM_TOOL_NEXT_X)
        || armed_next
            .pointer("/fields/rect/y")
            .and_then(serde_json::Value::as_i64)
            != Some(ROOM_TOOL_BUTTON_Y)
        || armed_next
            .pointer("/fields/rect/scale")
            .and_then(serde_json::Value::as_f64)
            .is_none_or(|scale| (scale - ROOM_TOOL_BUTTON_SCALE).abs() > f64::EPSILON)
    {
        return None;
    }

    let quick_recreate = read_source_room_tool_layout(
        mpq_directory,
        &format!("{UI_LAYOUTS_DIRECTORY}/D2RHubQuickRecreatehd.json"),
    )?;
    if !layout_has_direct_timed_message(
        &quick_recreate,
        "PanelManager:OpenPanel:PauseLayoutGarden",
        ROOM_TRANSITION_OPEN_PAUSE_DELAY_SECONDS,
    ) || !layout_has_direct_timed_message(
        &quick_recreate,
        "PausePanelMessage:ExitGame",
        ROOM_TRANSITION_EXIT_DELAY_SECONDS,
    ) || !layout_has_direct_timed_message(
        &quick_recreate,
        "CharacterSelect:LoadCharacter:2",
        ROOM_TRANSITION_COMMIT_DELAY_SECONDS,
    ) || !layout_has_direct_timed_message(
        &quick_recreate,
        "PanelManager:ClosePanel:D2RHubQuickRecreate",
        ROOM_TRANSITION_CLOSE_DELAY_SECONDS,
    ) {
        return None;
    }
    let quick_messages = quick_recreate.get("children")?.as_array()?;
    let exit_index = quick_messages.iter().position(|child| {
        child
            .pointer("/fields/message")
            .and_then(serde_json::Value::as_str)
            == Some("PausePanelMessage:ExitGame")
    })?;
    let load_index = quick_messages.iter().position(|child| {
        child
            .pointer("/fields/message")
            .and_then(serde_json::Value::as_str)
            == Some("CharacterSelect:LoadCharacter:2")
    })?;
    if exit_index >= load_index
        || [
            "D2RHubQuickRecreateConfirmhd.json",
            "D2RHubQuickRecreateConfirm.json",
        ]
        .iter()
        .any(|name| mpq_directory.join(UI_LAYOUTS_DIRECTORY).join(name).exists())
    {
        return None;
    }

    {
        let (file_name, native_message) =
            ("D2RHubCommitCreateGamehd.json", "CreateGame:CreateGame");
        let commit = read_source_room_tool_layout(
            mpq_directory,
            &format!("{UI_LAYOUTS_DIRECTORY}/{file_name}"),
        )?;
        if !layout_has_direct_timed_message(
            &commit,
            "PanelManager:OpenPanel:PauseLayoutGarden",
            ROOM_TRANSITION_OPEN_PAUSE_DELAY_SECONDS,
        ) || !layout_has_direct_timed_message(
            &commit,
            "PausePanelMessage:ExitGame",
            ROOM_TRANSITION_EXIT_DELAY_SECONDS,
        ) || !layout_has_direct_timed_message(
            &commit,
            native_message,
            ROOM_SUBMISSION_DELAY_SECONDS,
        ) || !layout_has_direct_timed_message(
            &commit,
            &format!(
                "PanelManager:ClosePanel:{}",
                file_name.trim_end_matches("hd.json")
            ),
            ROOM_SUBMISSION_DELAY_SECONDS,
        ) {
            return None;
        }
        let messages = commit.get("children")?.as_array()?;
        let exit_index = messages.iter().position(|child| {
            child
                .pointer("/fields/message")
                .and_then(serde_json::Value::as_str)
                == Some("PausePanelMessage:ExitGame")
        })?;
        let submit_index = messages.iter().position(|child| {
            child
                .pointer("/fields/message")
                .and_then(serde_json::Value::as_str)
                == Some(native_message)
        })?;
        if exit_index >= submit_index {
            return None;
        }
        let close_index = messages.iter().position(|child| {
            child
                .pointer("/fields/message")
                .and_then(serde_json::Value::as_str)
                == Some(
                    format!(
                        "PanelManager:ClosePanel:{}",
                        file_name.trim_end_matches("hd.json")
                    )
                    .as_str(),
                )
        })?;
        if submit_index >= close_index {
            return None;
        }
    }

    for (file_name, panel_name, native_panel, opposite_panel) in [
        (
            "D2RHubOpenCreateGamehd.json",
            "D2RHubOpenCreateGame",
            IN_GAME_CREATE_FORM,
            IN_GAME_JOIN_FORM,
        ),
        (
            "D2RHubOpenJoinGamehd.json",
            "D2RHubOpenJoinGame",
            IN_GAME_JOIN_FORM,
            IN_GAME_CREATE_FORM,
        ),
    ] {
        let opener = read_source_room_tool_layout(
            mpq_directory,
            &format!("{UI_LAYOUTS_DIRECTORY}/{file_name}"),
        )?;
        if opener.get("fields").is_some()
            || !layout_has_direct_timed_message(
                &opener,
                &format!("PanelManager:TogglePanel:{native_panel}"),
                0.1,
            )
            || !layout_has_direct_timed_message(
                &opener,
                &format!("PanelManager:ClosePanel:{opposite_panel}"),
                0.1,
            )
            || !layout_has_direct_timed_message(
                &opener,
                &format!("PanelManager:ClosePanel:{panel_name}"),
                0.1,
            )
        {
            return None;
        }
    }

    for relative_path in PAUSE_LAYOUTS {
        let pause = read_source_room_tool_layout(mpq_directory, relative_path)?;
        if !pause_keyboard_gateway_layout_is_current(&pause) {
            return None;
        }
    }

    for (file_name, panel_name, native_panel, opposite_panel) in [
        (
            "D2RHubKeyboardOpenCreatehd.json",
            "D2RHubKeyboardOpenCreate",
            IN_GAME_CREATE_FORM,
            IN_GAME_JOIN_FORM,
        ),
        (
            "D2RHubKeyboardOpenJoinhd.json",
            "D2RHubKeyboardOpenJoin",
            IN_GAME_JOIN_FORM,
            IN_GAME_CREATE_FORM,
        ),
    ] {
        let opener = read_source_room_tool_layout(
            mpq_directory,
            &format!("{UI_LAYOUTS_DIRECTORY}/{file_name}"),
        )?;
        if !layout_has_direct_timed_message(&opener, "PausePanelMessage:Close", 0.005)
            || !layout_has_direct_timed_message(
                &opener,
                &format!("PanelManager:TogglePanel:{native_panel}"),
                0.1,
            )
            || !layout_has_direct_timed_message(
                &opener,
                &format!("PanelManager:ClosePanel:{opposite_panel}"),
                0.1,
            )
            || !layout_has_direct_timed_message(
                &opener,
                &format!("PanelManager:ClosePanel:{panel_name}"),
                0.1,
            )
        {
            return None;
        }
    }

    for (file_name, primary_input, input_names, close_action, native_submit, routed_submit) in [
        (
            "creategamepanelhd.json",
            "GameNameInput",
            &["GameNameInput", "PasswordInput", "DescriptionInput"][..],
            "PanelManager:ClosePanel:CreateGamePanel",
            "CreateGame:CreateGame",
            "PanelManager:OpenPanel:D2RHubCommitCreateGame",
        ),
        (
            "joingamepanelhd.json",
            "NameInput",
            &["NameInput", "PasswordInput"][..],
            "PanelManager:ClosePanel:JoinGamePanel",
            "JoinGame:JoinGame",
            "PanelManager:OpenPanel:D2RHubCommitJoinGame",
        ),
    ] {
        let form = read_source_room_tool_layout(
            mpq_directory,
            &format!("{UI_LAYOUTS_DIRECTORY}/{file_name}"),
        )?;
        if form
            .pointer("/fields/defaultWidget")
            .and_then(serde_json::Value::as_str)
            != Some(primary_input)
            || form
                .pointer("/fields/isDismissable")
                .and_then(serde_json::Value::as_bool)
                != Some(true)
            || form
                .pointer("/fields/acceptsEscKeyEverywhere")
                .and_then(serde_json::Value::as_bool)
                != Some(true)
            || input_names.iter().any(|input_name| {
                find_layout_node(&form, input_name).is_none_or(|node| {
                    node.pointer("/fields/imeEnabled")
                        .and_then(serde_json::Value::as_bool)
                        != Some(true)
                        || node.pointer("/fields/alwaysAcceptsKeyInput").is_some()
                })
            })
            || find_layout_node(&form, "D2RHubCloseRoomForm")
                .and_then(|node| node.pointer("/fields/onClickMessage"))
                .and_then(serde_json::Value::as_str)
                != Some(close_action)
            || layout_field_value_count(&form, native_submit) == 0
            || layout_field_value_count(&form, routed_submit) != 0
        {
            return None;
        }
        let in_game_panel = if primary_input == "NameInput" {
            IN_GAME_JOIN_FORM
        } else {
            IN_GAME_CREATE_FORM
        };
        let mut expected_in_game_form = form.clone();
        expected_in_game_form["name"] = serde_json::json!(in_game_panel);
        if primary_input != "NameInput" {
            route_room_submission_messages(
                &mut expected_in_game_form,
                native_submit,
                routed_submit,
            );
        }
        find_layout_node_mut(&mut expected_in_game_form, "D2RHubCloseRoomForm")?["fields"]
            ["onClickMessage"] =
            serde_json::json!(format!("PanelManager:ClosePanel:{in_game_panel}"));
        if in_game_panel == IN_GAME_CREATE_FORM {
            expected_in_game_form["children"]
                .as_array_mut()?
                .push(default_hell_timer_layout());
        }
        let in_game_form = read_source_room_tool_layout(
            mpq_directory,
            &format!("{UI_LAYOUTS_DIRECTORY}/{in_game_panel}hd.json"),
        )?;
        if in_game_form != expected_in_game_form {
            return None;
        }
    }

    Some(())
}

fn source_has_current_room_tools(
    report: Option<&BuildAudioModReport>,
    mpq_directory: &Path,
) -> bool {
    let expected_fingerprint = format!("room-tools-v{IN_GAME_ROOM_TOOLS_FEATURE_RECIPE_VERSION}");
    let manifest_is_current = report.is_some_and(|report| {
        report.feature_groups.iter().any(|group| {
            group.id == IN_GAME_ROOM_TOOLS_FEATURE_ID
                && group.recipe_version == IN_GAME_ROOM_TOOLS_FEATURE_RECIPE_VERSION
                && group.fingerprint == expected_fingerprint
        })
    });
    manifest_is_current && source_room_tool_layouts_are_current(mpq_directory).is_some()
}

fn source_manifest_directory(layout: &SourceLayout) -> Option<&Path> {
    layout.mpq.as_deref()?.parent()
}

fn read_source_feature_report(layout: &SourceLayout) -> Option<BuildAudioModReport> {
    let root = source_manifest_directory(layout)?;
    [MOD_MANIFEST_FILE_NAME, LEGACY_MANIFEST_FILE_NAME]
        .iter()
        .map(|name| root.join(name))
        .find(|path| path.is_file())
        .and_then(|path| std::fs::read(path).ok())
        .and_then(|bytes| {
            let mut report = serde_json::from_slice::<BuildAudioModReport>(&bytes).ok()?;
            // Older additive builds recorded the last operation even for game-only
            // origins. Only explicit null represents this case, not absent metadata.
            if report.build_mode == AudioModBuildMode::Augment
                && report.source_mod_name.is_none()
                && (MIN_SOURCE_RECIPE_VERSION..=27).contains(&report.recipe_version)
                && serde_json::from_slice::<serde_json::Value>(&bytes)
                    .ok()?
                    .get("source_mod_name")
                    .is_some_and(serde_json::Value::is_null)
            {
                report.build_mode = AudioModBuildMode::Minimal;
            }
            Some(report)
        })
        .filter(|report| {
            report.producer == "d2r-audio-mod"
                && report.recipe_version >= MIN_SOURCE_RECIPE_VERSION
                && !report.feature_groups.is_empty()
        })
}

fn audio_digest(path: &Path) -> Result<String, String> {
    use sha2::{Digest, Sha256};
    let mut hash = Sha256::new();
    let mut file = std::fs::File::open(path).map_err(|e| e.to_string())?;
    let size = std::io::copy(&mut file, &mut hash).map_err(|e| e.to_string())?;
    if size == 0 {
        return Err("声纹文件为空".into());
    }
    Ok(format!("{:x}", hash.finalize()))
}

fn verify_generated_audio(mpq: &Path, asset: &AudioModAsset) -> Result<(), String> {
    use std::path::Component;
    let relative = asset.relative_path.replace('\\', "/");
    if !Path::new(&relative)
        .components()
        .all(|c| matches!(c, Component::Normal(_)))
    {
        return Err("声纹路径无效".into());
    }
    let path = [
        "data/hd/global/sfx",
        "data/global/sfx",
        "data/hd/global/music",
        "data/global/music",
    ]
    .iter()
    .map(|root| mpq.join(root).join(&relative))
    .find(|file| file.is_file())
    .ok_or("缺少声纹文件")?;
    if let Some(expected) = &asset.sha256 {
        if audio_digest(&path)? != *expected {
            return Err("声纹文件摘要不匹配".into());
        }
        return Ok(());
    }
    // Legacy generated FLACs have a declared sample count. Verify frame CRCs
    // and reject truncation even when the last retained frame is complete.
    let mut reader = claxon::FlacReader::open(&path).map_err(|e| e.to_string())?;
    let info = reader.streaminfo();
    let mut blocks = reader.blocks();
    let mut frames = 0u64;
    let mut buffer = Vec::new();
    while let Some(block) = blocks.read_next_or_eof(buffer).map_err(|e| e.to_string())? {
        if block.channels() != info.channels {
            return Err("声纹文件声道异常".into());
        }
        frames += u64::from(block.duration());
        buffer = block.into_buffer();
    }
    if frames == 0 || info.samples.is_some_and(|expected| expected != frames) {
        return Err("声纹文件不完整".into());
    }
    Ok(())
}

fn reusable_audio_report<'a>(
    layout: Option<&SourceLayout>,
    source_report: Option<&'a BuildAudioModReport>,
    requested: Option<&str>,
) -> Result<Option<&'a BuildAudioModReport>, String> {
    let (Some(layout), Some(report)) = (layout, source_report) else {
        return Ok(None);
    };
    let Some(group) = report
        .feature_groups
        .iter()
        .find(|group| group.id == AUDIO_TELEMETRY_FEATURE_ID)
    else {
        return Ok(None);
    };
    if !matches!(
        group.recipe_version,
        9 | AUDIO_TELEMETRY_FEATURE_RECIPE_VERSION
    ) || report.protocol_version != PROTOCOL_VERSION
    {
        return Err("来源声纹配方或协议不支持直接复用，请从未经加工的原始来源重做".into());
    }
    if let Some(fingerprint) = requested {
        let requested_settings = fingerprint.split_once(';').map(|(_, rest)| rest);
        let installed_settings = group.fingerprint.split_once(';').map(|(_, rest)| rest);
        if requested_settings != installed_settings {
            return Err("更改声纹追踪类别、地区或增益需要从未经加工的原始来源重做".into());
        }
    }
    let root = source_manifest_directory(layout).ok_or("声纹来源缺少外层 Mod 目录")?;
    if !root.join(AREA_CATALOG_FILE_NAME).is_file() || !root.join(ITEM_CATALOG_FILE_NAME).is_file()
    {
        return Err("来源声纹目录不完整，请从未经加工的原始来源重做".into());
    }
    let mpq = layout.mpq.as_deref().ok_or("声纹来源缺少 MPQ 目录")?;
    for asset in report
        .rune_assets
        .iter()
        .chain(&report.item_assets)
        .chain(&report.area_assets)
        .chain(&report.terror_assets)
        .chain(&report.frontend_assets)
    {
        verify_generated_audio(mpq, asset).map_err(|e| {
            format!(
                "无法复用来源声纹 {}：{e}，请从未经加工的原始来源重做",
                asset.relative_path
            )
        })?;
    }
    Ok(Some(report))
}

fn write_mod_manifests(directory: &Path, report: &BuildAudioModReport) -> Result<(), String> {
    let bytes = serde_json::to_vec_pretty(report)
        .map_err(|error| format!("生成 D2RHub Mod 清单失败: {error}"))?;
    write_file(&directory.join(MOD_MANIFEST_FILE_NAME), &bytes)?;
    // Keep the old name as a compatibility alias for already released D2RHub versions.
    write_file(&directory.join(LEGACY_MANIFEST_FILE_NAME), bytes)
}

pub fn build(request: BuildAudioModRequest) -> Result<BuildAudioModReport, String> {
    build_with_progress(request, |_| {})
}

pub fn build_with_progress<F>(
    mut request: BuildAudioModRequest,
    mut progress: F,
) -> Result<BuildAudioModReport, String>
where
    F: FnMut(BuildProgress),
{
    request.include_esc_next_game |= request.include_hostile_auto_restart;
    progress(BuildProgress::new("validate", 2, "正在检查游戏与 Mod…"));
    if !request.include_audio_telemetry
        && !request.include_room_tools
        && !request.include_esc_next_game
        && !request.include_party_loot
        && request.nav_dir.is_none()
        && !request.include_jcy_inventory
        && !request.include_scene_shortcuts
        && !request.include_auto_exit_on_death
    {
        return Err("请至少选择一个要加工的功能组".to_string());
    }
    let tracked_categories = normalize_tracked_categories(&request.tracked_categories);
    let include_runes = tracked_categories
        .iter()
        .any(|category| category == CATEGORY_RUNES);
    let selected_items = selected_item_definitions(&tracked_categories);
    let source = non_empty_path(request.source_directory.as_deref());
    let source_layout = match request.build_mode {
        AudioModBuildMode::Minimal => None,
        AudioModBuildMode::Augment => {
            Some(find_source_layout(source.as_deref().ok_or_else(|| {
                "加工现有 Mod 模式必须选择源 Mod（建议选择其 .mpq 目录）".to_string()
            })?)?)
        }
    };
    let source_feature_report = source_layout.as_ref().and_then(read_source_feature_report);
    if let Some(group) = source_feature_report.as_ref().and_then(|report| {
        report
            .feature_groups
            .iter()
            .find(|group| group.id == hostile::ID)
    }) {
        hostile::validate_source(group)?;
        // Inherited hostility handling has the same mandatory Esc dependency
        // as an explicitly requested installation.
        request.include_esc_next_game = true;
    }
    if let Some(group) = source_feature_report.as_ref().and_then(|report| {
        report
            .feature_groups
            .iter()
            .find(|group| group.id == scene_shortcuts::ID)
    }) {
        let supported = scene_shortcuts::feature_group();
        let legacy = (group.recipe_version == 1 && group.fingerprint == "scene-shortcuts-v1;mymod-wp;select_ms=100;restart_ms=200;cleanup_ms=300;tab=2;help=1") || (group.recipe_version == 2 && group.fingerprint == "scene-shortcuts-v2;mymod-travincal;select_ms=100;restart_ms=200;cleanup_ms=300;tabs=3;tab=2;help=1;launch=immediate");
        let legacy = legacy || (group.recipe_version == 3 && group.fingerprint == "scene-shortcuts-v3;mymod-two-stage;restart_tabs=4;arrival_tabs=3;tab=2;arrival_ms=1000;launch=immediate");
        let legacy = legacy || (group.recipe_version == 4 && group.fingerprint == "scene-shortcuts-v4;mymod-two-stage;restart_tabs=4;arrival_tabs=3;tab=2;arrival_ms=1000;launch=immediate;help_only=1");
        let legacy = legacy || (group.recipe_version == 5 && group.fingerprint == "scene-shortcuts-v5;mymod-hud-direct;restart_tabs=4;arrival_tabs=3;tab=2;arrival_ms=1000;help_only=1");
        let legacy = legacy || (group.recipe_version == 6 && group.fingerprint == "scene-shortcuts-v6;mymod-exact-chain;hud=unload-then-arrival;arrival_ms=1000;help_only=1");
        if !legacy
            && (group.recipe_version != supported.recipe_version
                || group.fingerprint != supported.fingerprint)
        {
            return Err("来源场景重开模块版本不受支持，不能降级覆盖".into());
        }
    }
    if let Some(group) = source_feature_report.as_ref().and_then(|report| {
        report
            .feature_groups
            .iter()
            .find(|group| group.id == party_loot::ID)
    }) {
        let supported = party_loot::feature_group();
        let legacy = (group.recipe_version == 1
            && group.fingerprint == "party-loot-v1;native-party-row;x=80;y=20")
            || (group.recipe_version == 2
                && group.fingerprint == "party-loot-v2;native-party-row;jcy=1;launch=immediate")
            || (group.recipe_version == 3
                && group.fingerprint
                    == "party-loot-v3;native-party-row;portrait-position;launch=immediate");
        if !legacy
            && (group.recipe_version != supported.recipe_version
                || group.fingerprint != supported.fingerprint)
        {
            return Err("来源左侧拾取按钮模块版本不受支持，不能降级覆盖".into());
        }
    }
    if source_feature_report.as_ref().is_some_and(|report| {
        report
            .feature_groups
            .iter()
            .any(|g| g.id == AUDIO_TELEMETRY_FEATURE_ID && g.recipe_version < 4)
            || !report.terror_assets.is_empty()
            || (!report.frontend_assets.is_empty()
                && report.feature_groups.iter().any(|group| {
                    group.id == AUDIO_TELEMETRY_FEATURE_ID && group.recipe_version < 6
                }))
    }) {
        return Err("旧加工成品包含场景声纹，请在 Hub 使用同名重做并选择未经加工的原始源 Mod；不能把旧场景音当成干净基线继续增补".into());
    }
    let audio_fingerprint = audio_feature_fingerprint(&request);
    let inherited_audio = reusable_audio_report(
        source_layout.as_ref(),
        source_feature_report.as_ref(),
        request
            .include_audio_telemetry
            .then_some(audio_fingerprint.as_str()),
    )?;
    let reusable_audio = inherited_audio.filter(|_| request.include_audio_telemetry);
    let base_mod_name = requested_mod_name(
        request.mod_name.as_deref(),
        request.build_mode,
        source_layout.as_ref(),
    )?;
    let explicit_game_directory = non_empty_path(request.game_directory.as_deref());
    let game_root_hint = explicit_game_directory
        .as_deref()
        .into_iter()
        .chain(source.as_deref())
        .flat_map(Path::ancestors)
        .find(|candidate| is_game_storage_root(candidate))
        .map(Path::to_path_buf);
    let output_parent = request
        .output_directory
        .as_deref()
        .filter(|value| !value.trim().is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| default_output_parent(game_root_hint.as_deref(), source.as_deref()));
    let game_root = find_game_storage_root(
        explicit_game_directory.as_deref(),
        source.as_deref(),
        &output_parent,
    );
    if request.build_mode == AudioModBuildMode::Minimal && game_root.is_none() {
        return Err("创建最小 Mod 需要有效的 D2R 游戏目录（含 Steam data/.build.config 或战网 .build.info 与 Data）".to_string());
    }
    if (request.include_room_tools || request.include_esc_next_game) && game_root.is_none() {
        return Err("局内房间工具需要有效的 D2R 游戏目录（含 Steam data/.build.config 或战网 .build.info 与 Data），用于从游戏原版重建暂停菜单。".to_string());
    }
    progress(BuildProgress::new("game_data", 8, "正在读取游戏资源…"));
    let casc_storage_path = game_root
        .as_deref()
        .map(crate::casc_path::CascStoragePath::prepare)
        .transpose()?;
    let storage = casc_storage_path
        .as_ref()
        .map(|path| crate::game_storage::Storage::open(path.as_path()))
        .transpose()
        .map_err(|error| {
            format!(
                "打开 D2R CASC 失败 {}: {error}",
                game_root
                    .as_deref()
                    .unwrap_or_else(|| Path::new("?"))
                    .display()
            )
        })?;
    let mod_name = available_mod_name(&output_parent, &base_mod_name);
    let final_mod_directory = output_parent.join(&mod_name);
    let staging = StagingDirectory::create(&output_parent, &mod_name)?;
    if let Some(source_mpq) = source_layout
        .as_ref()
        .and_then(|layout| layout.mpq.as_ref())
    {
        let canonical_source = std::fs::canonicalize(source_mpq)
            .map_err(|error| format!("解析源 Mod 目录失败 {}: {error}", source_mpq.display()))?;
        if staging.path.starts_with(&canonical_source) {
            return Err("输出目录不能位于源 .mpq 内部，避免递归复制".to_string());
        }
    }
    let staging_mod_directory = staging.path.clone();
    let mpq_directory = staging_mod_directory.join(format!("{mod_name}.mpq"));
    let final_mpq_directory = final_mod_directory.join(format!("{mod_name}.mpq"));
    // The operation can be augment even when the original baseline is the game.
    // Persist the baseline so a later clean rebuild never uses this output as its source.
    let report_build_mode = source_feature_report
        .as_ref()
        .map_or(request.build_mode, |report| report.build_mode);
    let source_mod_name = match source_feature_report.as_ref() {
        Some(report) => report.source_mod_name.clone(),
        None if request.build_mode == AudioModBuildMode::Augment => {
            inferred_source_mod_name(request.source_directory.as_deref())
        }
        None => None,
    };
    let copying_mpq = source_layout
        .as_ref()
        .is_some_and(|layout| layout.mpq.is_some());
    let source_mod_copied = copying_mpq && report_build_mode == AudioModBuildMode::Augment;
    progress(BuildProgress::new(
        "baseline",
        15,
        if copying_mpq {
            "正在复制现有 Mod，原文件不会被修改…"
        } else if request.build_mode == AudioModBuildMode::Augment {
            "正在读取现有数据表，原文件不会被修改…"
        } else {
            "正在创建纯净识别 Mod…"
        },
    ));
    let layout = match request.build_mode {
        AudioModBuildMode::Augment => {
            let layout = source_layout.ok_or_else(|| "缺少源 Mod 布局".to_string())?;
            if let Some(source_mpq) = &layout.mpq {
                copy_directory(source_mpq, &mpq_directory)?;
            } else {
                std::fs::create_dir_all(&mpq_directory)
                    .map_err(|error| format!("创建 Mod 目录失败: {error}"))?;
            }
            layout
        }
        AudioModBuildMode::Minimal if !request.include_audio_telemetry => {
            std::fs::create_dir_all(&mpq_directory)
                .map_err(|error| format!("创建 Mod 目录失败: {error}"))?;
            layout_from_mpq(mpq_directory.clone())
        }
        AudioModBuildMode::Minimal => extract_minimal_baseline(
            storage
                .as_ref()
                .ok_or_else(|| "创建最小 Mod 时 D2R CASC 未打开".to_string())?,
            &mpq_directory,
        )?,
    };

    let source_excel_directory = if report_build_mode == AudioModBuildMode::Minimal {
        format!(
            "CASC:{}:data/global/excel",
            game_root
                .as_deref()
                .unwrap_or_else(|| Path::new("?"))
                .display()
        )
    } else {
        layout.excel.to_string_lossy().into_owned()
    };
    let navigation = if let Some(dir) = &request.nav_dir {
        progress(BuildProgress::new(
            "navigation",
            22,
            "正在检查 D2RNav 导航与怪物标记…",
        ));
        Some(navigation::prepare(dir)?)
    } else {
        None
    };
    let inventory = jcy_inventory::prepare(
        &mpq_directory,
        storage.as_ref(),
        request.include_jcy_inventory,
        source_feature_report.as_ref().and_then(|report| {
            report
                .feature_groups
                .iter()
                .find(|group| group.id == jcy_inventory::ID)
        }),
        request.inventory_preset.as_deref(),
    )?;

    if let Some(reused) = reusable_audio.as_ref() {
        progress(BuildProgress::new(
            "reuse",
            40,
            "声纹版本与参数未变化，正在复用已有声纹…",
        ));
        let mut compatibility = vec![AudioModCompatibility {
            target: "声纹识别功能组".to_string(),
            action: "reuse_verified_feature_group".to_string(),
            detail: "配方版本、协议、覆盖范围、跟踪类别、增益、目录与全部声纹文件均一致；没有重新编码或覆盖声纹。".to_string(),
        }];
        compatibility.extend(inventory.as_ref().map(|(_, entry)| entry.clone()));
        let source_has_room_tools =
            source_has_current_room_tools(source_feature_report.as_ref(), &mpq_directory);
        let source_auto_exit_on_death_enabled =
            source_auto_exit_on_death_enabled(source_feature_report.as_ref(), &mpq_directory);
        let room_tools_installed = if request.include_room_tools {
            install_in_game_room_tools(&mpq_directory, storage.as_ref(), &mut compatibility)?
        } else {
            false
        };
        let room_tools_available = room_tools_installed || source_has_room_tools;
        let esc_next_game_available = request.include_esc_next_game
            || source_feature_report.as_ref().is_some_and(|report| {
                report
                    .feature_groups
                    .iter()
                    .any(|group| group.id == ESC_NEXT_GAME_FEATURE_ID)
            });
        if esc_next_game_available {
            install_esc_next_game(&mpq_directory, storage.as_ref(), room_tools_available)?;
        }
        let scene_shortcuts_available = request.include_scene_shortcuts
            || source_feature_report.as_ref().is_some_and(|report| {
                report
                    .feature_groups
                    .iter()
                    .any(|group| group.id == scene_shortcuts::ID)
            });
        if scene_shortcuts_available {
            scene_shortcuts::install(&mpq_directory, storage.as_ref(), &mut compatibility)?;
        }
        let party_loot_available = request.include_party_loot
            || source_feature_report.as_ref().is_some_and(|report| {
                report
                    .feature_groups
                    .iter()
                    .any(|group| group.id == party_loot::ID)
            });
        if party_loot_available {
            party_loot::install(&mpq_directory, storage.as_ref(), &mut compatibility)?;
        }
        if request.include_room_tools && !room_tools_available {
            return Err("局内房间工具安装失败：没有找到可安全复用的完整游戏 UI 布局".to_string());
        }
        let auto_exit_on_death_installed = if request.include_auto_exit_on_death
            && source_auto_exit_on_death_enabled.is_none()
        {
            install_auto_exit_on_death(&mpq_directory, storage.as_ref(), true, &mut compatibility)?
        } else {
            false
        };
        let auto_exit_on_death_enabled = source_auto_exit_on_death_enabled
            .or_else(|| auto_exit_on_death_installed.then_some(true));
        let auto_exit_on_death_available = auto_exit_on_death_enabled.is_some();
        if request.include_auto_exit_on_death && !auto_exit_on_death_available {
            return Err("死亡后自动退出安装失败：没有找到可安全复用的完整死亡界面布局".to_string());
        }
        let source_root = source_manifest_directory(&layout)
            .ok_or_else(|| "声纹来源缺少外层 Mod 目录".to_string())?;
        for catalog in [AREA_CATALOG_FILE_NAME, ITEM_CATALOG_FILE_NAME] {
            let source_catalog = source_root.join(catalog);
            std::fs::copy(&source_catalog, staging_mod_directory.join(catalog)).map_err(
                |error| format!("复用声纹目录失败 {}: {error}", source_catalog.display()),
            )?;
        }
        let modinfo_path = mpq_directory.join("modinfo.json");
        let mut modinfo = if modinfo_path.is_file() {
            parse_json_value(&read_utf8(&modinfo_path)?)
                .map_err(|error| format!("解析源 Mod modinfo.json 失败: {error}"))?
        } else {
            serde_json::json!({})
        };
        let object = modinfo
            .as_object_mut()
            .ok_or_else(|| "源 Mod modinfo.json 必须是 JSON 对象".to_string())?;
        object.insert("name".to_string(), serde_json::json!(mod_name.clone()));
        object
            .entry("savepath".to_string())
            .or_insert_with(|| serde_json::json!("../"));
        object.insert(
            "audio_telemetry_protocol".to_string(),
            serde_json::json!(PROTOCOL_VERSION),
        );
        write_file(
            &modinfo_path,
            serde_json::to_vec_pretty(&modinfo)
                .map_err(|error| format!("生成 modinfo.json 失败: {error}"))?,
        )?;
        let mut capabilities = reused.capabilities.clone();
        capabilities.retain(|value| !value.starts_with("in_game_room_tools_v"));
        if room_tools_available
            && !capabilities
                .iter()
                .any(|value| value == IN_GAME_ROOM_TOOLS_CAPABILITY)
        {
            capabilities.push(IN_GAME_ROOM_TOOLS_CAPABILITY.to_string());
        }
        if auto_exit_on_death_available
            && !capabilities
                .iter()
                .any(|value| value == AUTO_EXIT_ON_DEATH_CAPABILITY)
        {
            capabilities.push(AUTO_EXIT_ON_DEATH_CAPABILITY.to_string());
        }
        let mut feature_groups = source_feature_report
            .as_ref()
            .map(|report| report.feature_groups.clone())
            .unwrap_or_default();
        feature_groups.retain(|group| {
            group.id != IN_GAME_ROOM_TOOLS_FEATURE_ID && group.id != AUTO_EXIT_ON_DEATH_FEATURE_ID
        });
        for group in &mut feature_groups {
            group.reused_from_source = true;
        }
        if room_tools_available {
            feature_groups.push(room_tools_feature_group(
                !room_tools_installed && source_has_room_tools,
            ));
        }
        if auto_exit_on_death_available {
            feature_groups.push(auto_exit_on_death_feature_group(
                !auto_exit_on_death_installed && source_auto_exit_on_death_enabled.is_some(),
            ));
        }
        feature_groups.retain(|group| group.id != ESC_NEXT_GAME_FEATURE_ID);
        capabilities.retain(|capability| capability != ESC_NEXT_GAME_CAPABILITY);
        if esc_next_game_available {
            feature_groups.push(esc_next_game_feature_group());
            capabilities.push(ESC_NEXT_GAME_CAPABILITY.to_string());
        }
        feature_groups.retain(|group| group.id != scene_shortcuts::ID);
        capabilities.retain(|value| value != scene_shortcuts::ID);
        if scene_shortcuts_available {
            feature_groups.push(scene_shortcuts::feature_group());
            capabilities.push(scene_shortcuts::ID.into());
        }
        navigation::record(&navigation, &mut feature_groups, &mut capabilities);
        if let Some((group, _)) = &inventory {
            feature_groups.retain(|existing| existing.id != jcy_inventory::ID);
            feature_groups.push(group.clone());
            capabilities.retain(|id| id != jcy_inventory::ID);
            capabilities.push(jcy_inventory::ID.into());
        }
        feature_groups.retain(|group| group.id != party_loot::ID);
        capabilities.retain(|value| value != party_loot::ID);
        if party_loot_available {
            feature_groups.push(party_loot::feature_group());
            capabilities.push(party_loot::ID.into());
        }

        let report = BuildAudioModReport {
            manifest_format: "d2r-audio-telemetry-mod".to_string(),
            producer: "d2r-audio-mod".to_string(),
            producer_version: env!("CARGO_PKG_VERSION").to_string(),
            recipe_version: AUDIO_MOD_RECIPE_VERSION,
            capabilities,
            feature_groups,
            generated_at_unix: SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_secs(),
            protocol_version: PROTOCOL_VERSION,
            build_mode: report_build_mode,
            area_coverage: reused.area_coverage,
            mod_name: mod_name.clone(),
            mod_directory: final_mod_directory.to_string_lossy().into_owned(),
            mpq_directory: final_mpq_directory.to_string_lossy().into_owned(),
            source_excel_directory,
            source_mod_copied,
            source_mod_name,
            sound_environment_source: reused.sound_environment_source.clone(),
            launch_arguments: format!("-mod {mod_name} -txt"),
            rune_assets: reused.rune_assets.clone(),
            item_assets: reused.item_assets.clone(),
            area_assets: reused.area_assets.clone(),
            terror_assets: reused.terror_assets.clone(),
            frontend_assets: reused.frontend_assets.clone(),
            area_catalog: reused.area_catalog.clone(),
            compatibility,
            notes: vec![format!(
                "声纹组版本和参数均未变化，已原样复用；局内房间工具：{}；死亡自动退房：{}。",
                if room_tools_available {
                    "已包含"
                } else {
                    "未选择"
                },
                match auto_exit_on_death_enabled {
                    Some(true) => "已安装并启用",
                    Some(false) => "已安装但停用",
                    None => "未安装",
                }
            )],
        };
        let mut report = report;
        if request.include_hostile_auto_restart
            || report.feature_groups.iter().any(|g| g.id == hostile::ID)
        {
            hostile::install(&mpq_directory, storage.as_ref())?;
            report.feature_groups.retain(|g| g.id != hostile::ID);
            report.feature_groups.push(hostile::feature_group());
            report.capabilities.retain(|c| c != hostile::ID);
            report.capabilities.push(hostile::ID.into());
            if !request.include_audio_telemetry {
                report
                    .notes
                    .retain(|note| !note.contains("产物不包含声纹文件"));
            }
            report.notes.push("已安装独立敌对提示音与双击 Esc 下一局；无需场景、掉落识别。开启游戏声音后，由 Hub 的敌对自动重开设置控制执行范围。".into());
        }
        navigation::finish(navigation, storage.as_ref(), &mpq_directory, &mut report)?;
        write_mod_manifests(&staging_mod_directory, &report)?;
        write_file(
            &staging_mod_directory.join("README-安装与测试.txt"),
            format!(
                "D2RHub Mod 加工器\r\n\r\n启动参数：{}\r\n\r\n已有声纹已经过完整核对并直接复用，本次没有重新生成声纹。\r\n死亡自动退房：{}。\r\n",
                report.launch_arguments,
                match auto_exit_on_death_enabled {
                    Some(true) => "已安装并启用",
                    Some(false) => "已安装但停用",
                    None => "未安装",
                }
            ),
        )?;
        progress(BuildProgress::new("finish", 98, "正在完成 Mod…"));
        staging.commit(&final_mod_directory)?;
        progress(BuildProgress::new("complete", 100, "Mod 已准备完成"));
        return Ok(report);
    }

    if !request.include_audio_telemetry {
        progress(BuildProgress::new(
            "ui_features",
            45,
            "正在安装所选界面功能…",
        ));
        let mut compatibility = Vec::new();
        compatibility.extend(inventory.as_ref().map(|(_, entry)| entry.clone()));
        let source_has_room_tools =
            source_has_current_room_tools(source_feature_report.as_ref(), &mpq_directory);
        let source_auto_exit_on_death_enabled =
            source_auto_exit_on_death_enabled(source_feature_report.as_ref(), &mpq_directory);
        let room_tools_installed = if request.include_room_tools {
            install_in_game_room_tools(&mpq_directory, storage.as_ref(), &mut compatibility)?
        } else {
            false
        };
        let room_tools_available = room_tools_installed || source_has_room_tools;
        let esc_next_game_available = request.include_esc_next_game
            || source_feature_report.as_ref().is_some_and(|report| {
                report
                    .feature_groups
                    .iter()
                    .any(|group| group.id == ESC_NEXT_GAME_FEATURE_ID)
            });
        if esc_next_game_available {
            install_esc_next_game(&mpq_directory, storage.as_ref(), room_tools_available)?;
        }
        let scene_shortcuts_available = request.include_scene_shortcuts
            || source_feature_report.as_ref().is_some_and(|report| {
                report
                    .feature_groups
                    .iter()
                    .any(|group| group.id == scene_shortcuts::ID)
            });
        if scene_shortcuts_available {
            scene_shortcuts::install(&mpq_directory, storage.as_ref(), &mut compatibility)?;
        }
        let party_loot_available = request.include_party_loot
            || source_feature_report.as_ref().is_some_and(|report| {
                report
                    .feature_groups
                    .iter()
                    .any(|group| group.id == party_loot::ID)
            });
        if party_loot_available {
            party_loot::install(&mpq_directory, storage.as_ref(), &mut compatibility)?;
        }
        if request.include_room_tools && !room_tools_available {
            return Err("局内房间工具安装失败：没有找到可安全复用的完整游戏 UI 布局".to_string());
        }
        let auto_exit_on_death_installed = if request.include_auto_exit_on_death
            && source_auto_exit_on_death_enabled.is_none()
        {
            install_auto_exit_on_death(&mpq_directory, storage.as_ref(), true, &mut compatibility)?
        } else {
            false
        };
        let auto_exit_on_death_enabled = source_auto_exit_on_death_enabled
            .or_else(|| auto_exit_on_death_installed.then_some(true));
        let auto_exit_on_death_available = auto_exit_on_death_enabled.is_some();
        if request.include_auto_exit_on_death && !auto_exit_on_death_available {
            return Err("死亡后自动退出安装失败：没有找到可安全复用的完整死亡界面布局".to_string());
        }

        let preserved_audio = inherited_audio;
        if let (Some(source_root), Some(_)) =
            (source_manifest_directory(&layout), preserved_audio.as_ref())
        {
            for catalog in [AREA_CATALOG_FILE_NAME, ITEM_CATALOG_FILE_NAME] {
                let source_catalog = source_root.join(catalog);
                if source_catalog.is_file() {
                    std::fs::copy(&source_catalog, staging_mod_directory.join(catalog)).map_err(
                        |error| format!("复用声纹目录失败 {}: {error}", source_catalog.display()),
                    )?;
                }
            }
        }

        let modinfo_path = mpq_directory.join("modinfo.json");
        let mut modinfo = if modinfo_path.is_file() {
            parse_json_value(&read_utf8(&modinfo_path)?)
                .map_err(|error| format!("解析源 Mod modinfo.json 失败: {error}"))?
        } else {
            serde_json::json!({})
        };
        let object = modinfo
            .as_object_mut()
            .ok_or_else(|| "源 Mod modinfo.json 必须是 JSON 对象".to_string())?;
        object.insert("name".to_string(), serde_json::json!(mod_name));
        object
            .entry("savepath".to_string())
            .or_insert_with(|| serde_json::json!("../"));
        if preserved_audio.is_some() {
            object.insert(
                "audio_telemetry_protocol".to_string(),
                serde_json::json!(PROTOCOL_VERSION),
            );
        } else {
            object.remove("audio_telemetry_protocol");
        }
        write_file(
            &modinfo_path,
            serde_json::to_vec_pretty(&modinfo)
                .map_err(|error| format!("生成 modinfo.json 失败: {error}"))?,
        )?;

        let mut capabilities = source_feature_report
            .as_ref()
            .map(|report| report.capabilities.clone())
            .unwrap_or_default();
        capabilities.retain(|value| !value.starts_with("in_game_room_tools_v"));
        if room_tools_available
            && !capabilities
                .iter()
                .any(|value| value == IN_GAME_ROOM_TOOLS_CAPABILITY)
        {
            capabilities.push(IN_GAME_ROOM_TOOLS_CAPABILITY.to_string());
        }
        if auto_exit_on_death_available
            && !capabilities
                .iter()
                .any(|value| value == AUTO_EXIT_ON_DEATH_CAPABILITY)
        {
            capabilities.push(AUTO_EXIT_ON_DEATH_CAPABILITY.to_string());
        }
        let mut feature_groups = source_feature_report
            .as_ref()
            .map(|report| {
                report
                    .feature_groups
                    .iter()
                    .cloned()
                    .map(|mut group| {
                        group.reused_from_source = true;
                        group
                    })
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        feature_groups.retain(|group| {
            group.id != IN_GAME_ROOM_TOOLS_FEATURE_ID && group.id != AUTO_EXIT_ON_DEATH_FEATURE_ID
        });
        if room_tools_available {
            feature_groups.push(room_tools_feature_group(
                !room_tools_installed && source_has_room_tools,
            ));
        }
        if auto_exit_on_death_available {
            feature_groups.push(auto_exit_on_death_feature_group(
                !auto_exit_on_death_installed && source_auto_exit_on_death_enabled.is_some(),
            ));
        }
        if preserved_audio.is_none() {
            feature_groups.retain(|group| group.id != AUDIO_TELEMETRY_FEATURE_ID);
            capabilities.retain(|value| {
                value != TERROR_IMMEDIATE_ENTRY_CAPABILITY
                    && value != AREA_ENTRY_PROBE_CAPABILITY
                    && value != TERROR_ZONE_STATE_CAPABILITY
            });
        }
        let preserved = preserved_audio;
        feature_groups.retain(|group| group.id != ESC_NEXT_GAME_FEATURE_ID);
        capabilities.retain(|capability| capability != ESC_NEXT_GAME_CAPABILITY);
        if esc_next_game_available {
            feature_groups.push(esc_next_game_feature_group());
            capabilities.push(ESC_NEXT_GAME_CAPABILITY.to_string());
        }
        feature_groups.retain(|group| group.id != scene_shortcuts::ID);
        capabilities.retain(|value| value != scene_shortcuts::ID);
        if scene_shortcuts_available {
            feature_groups.push(scene_shortcuts::feature_group());
            capabilities.push(scene_shortcuts::ID.into());
        }
        navigation::record(&navigation, &mut feature_groups, &mut capabilities);
        if let Some((group, _)) = &inventory {
            feature_groups.retain(|existing| existing.id != jcy_inventory::ID);
            feature_groups.push(group.clone());
            capabilities.retain(|id| id != jcy_inventory::ID);
            capabilities.push(jcy_inventory::ID.into());
        }
        feature_groups.retain(|group| group.id != party_loot::ID);
        capabilities.retain(|value| value != party_loot::ID);
        if party_loot_available {
            feature_groups.push(party_loot::feature_group());
            capabilities.push(party_loot::ID.into());
        }

        let report = BuildAudioModReport {
            manifest_format: "d2r-audio-telemetry-mod".to_string(),
            producer: "d2r-audio-mod".to_string(),
            producer_version: env!("CARGO_PKG_VERSION").to_string(),
            recipe_version: AUDIO_MOD_RECIPE_VERSION,
            capabilities,
            feature_groups,
            generated_at_unix: SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_secs(),
            protocol_version: PROTOCOL_VERSION,
            build_mode: report_build_mode,
            area_coverage: preserved
                .map(|report| report.area_coverage)
                .unwrap_or(request.area_coverage),
            mod_name: mod_name.clone(),
            mod_directory: final_mod_directory.to_string_lossy().into_owned(),
            mpq_directory: final_mpq_directory.to_string_lossy().into_owned(),
            source_excel_directory,
            source_mod_copied,
            source_mod_name,
            sound_environment_source: preserved
                .map(|report| report.sound_environment_source.clone())
                .unwrap_or_default(),
            launch_arguments: format!("-mod {mod_name} -txt"),
            rune_assets: preserved
                .map(|report| report.rune_assets.clone())
                .unwrap_or_default(),
            item_assets: preserved
                .map(|report| report.item_assets.clone())
                .unwrap_or_default(),
            area_assets: preserved
                .map(|report| report.area_assets.clone())
                .unwrap_or_default(),
            terror_assets: preserved
                .map(|report| report.terror_assets.clone())
                .unwrap_or_default(),
            frontend_assets: preserved
                .map(|report| report.frontend_assets.clone())
                .unwrap_or_default(),
            area_catalog: preserved
                .map(|report| report.area_catalog.clone())
                .unwrap_or_default(),
            compatibility,
            notes: vec![format!(
                "本次未生成声纹；局内房间工具：{}；死亡后自动退出：{}。{}",
                if room_tools_available {
                    "已包含"
                } else {
                    "未选择"
                },
                match auto_exit_on_death_enabled {
                    Some(true) => "已安装并启用",
                    Some(false) => "已安装但停用",
                    None => "未选择",
                },
                if preserved.is_some() {
                    "源 Mod 已验证的声纹文件与目录已原样复用。"
                } else {
                    "产物不包含声纹文件或识别目录。"
                }
            )],
        };
        let mut report = report;
        if request.include_hostile_auto_restart
            || report.feature_groups.iter().any(|g| g.id == hostile::ID)
        {
            hostile::install(&mpq_directory, storage.as_ref())?;
            report.feature_groups.retain(|g| g.id != hostile::ID);
            report.feature_groups.push(hostile::feature_group());
            report.capabilities.retain(|c| c != hostile::ID);
            report.capabilities.push(hostile::ID.into());
            if !request.include_audio_telemetry {
                report
                    .notes
                    .retain(|note| !note.contains("产物不包含声纹文件"));
            }
            report.notes.push("已安装独立敌对提示音与双击 Esc 下一局；无需场景、掉落识别。开启游戏声音后，由 Hub 的敌对自动重开设置控制执行范围。".into());
        }
        navigation::finish(navigation, storage.as_ref(), &mpq_directory, &mut report)?;
        write_mod_manifests(&staging_mod_directory, &report)?;
        write_file(
            &staging_mod_directory.join("README-安装与测试.txt"),
            format!(
                "D2RHub Mod 加工器\r\n\r\n启动参数：{}\r\n\r\n局内房间工具：{}。\r\n死亡后自动退出：{}。该功能只在死亡判定后离开当前游戏，不能避免死亡或挽救专家模式角色。\r\n{}\r\n",
                report.launch_arguments,
                if room_tools_available { "已安装" } else { "未安装" },
                match auto_exit_on_death_enabled {
                    Some(true) => "已安装并启用",
                    Some(false) => "已安装但停用",
                    None => "未安装",
                },
                if preserved.is_some() {
                    "源 Mod 已有且未变化的声纹功能已直接复用。"
                } else {
                    "本次未加工声纹识别功能。"
                }
            ),
        )?;
        progress(BuildProgress::new("finish", 98, "正在完成 Mod…"));
        staging.commit(&final_mod_directory)?;
        progress(BuildProgress::new("complete", 100, "Mod 已准备完成"));
        return Ok(report);
    }
    let excel_output = mpq_directory.join("data/global/excel");

    let misc_baseline =
        read_excel_with_game_fallback(&layout, storage.as_ref(), game_root.as_deref(), "misc.txt")?;
    let sounds_baseline = read_excel_with_game_fallback(
        &layout,
        storage.as_ref(),
        game_root.as_deref(),
        "sounds.txt",
    )?;
    let levels_baseline = read_excel_with_game_fallback(
        &layout,
        storage.as_ref(),
        game_root.as_deref(),
        "levels.txt",
    )?;
    let misc = TsvTable::parse("misc.txt", &misc_baseline.text)?;
    let sounds = TsvTable::parse("sounds.txt", &sounds_baseline.text)?;
    let levels = TsvTable::parse("levels.txt", &levels_baseline.text)?;
    let area_localization = load_area_localization(&mpq_directory, storage.as_ref())?;
    let areas: Vec<_> = collect_areas_localized(&levels, &area_localization)?
        .into_iter()
        .filter(|area| area.kind == LocationKind::Town || is_timed_scene(area.area_id))
        .collect();
    let sound_environment_baseline = read_excel_with_game_fallback(
        &layout,
        storage.as_ref(),
        game_root.as_deref(),
        "soundenviron.txt",
    )?;
    let environments = TsvTable::parse("soundenviron.txt", &sound_environment_baseline.text)?;
    let area_ambience_sources = if request.area_coverage == AudioAreaCoverage::None {
        Default::default()
    } else {
        collect_area_ambience_sources(&levels, &environments, &sounds, &areas)?
    };
    progress(BuildProgress::new(
        "areas",
        28,
        "正在准备主城、主界面和计次场景声纹…",
    ));
    let casc_cache = staging_mod_directory.join(".audio-telemetry-casc-cache");
    validate_misc(&misc, include_runes, &selected_items)?;
    let mut compatibility = vec![AudioModCompatibility {
        target: if request.build_mode == AudioModBuildMode::Minimal {
            "Mod 基线".to_string()
        } else {
            "现有 Mod".to_string()
        },
        action: if request.build_mode == AudioModBuildMode::Minimal {
            "create_from_game".to_string()
        } else {
            "copy_without_overwrite".to_string()
        },
        detail: if request.build_mode == AudioModBuildMode::Minimal {
            format!(
                "从 {} 的本机 CASC 提取必要表格与所选世界物品实体；不依赖第三方 Mod。",
                game_root
                    .as_deref()
                    .unwrap_or_else(|| Path::new("?"))
                    .display()
            )
        } else {
            "源 Mod 未被修改；加工结果写入新的组合 Mod 目录。".to_string()
        },
    }];
    compatibility.extend(inventory.as_ref().map(|(_, entry)| entry.clone()));
    let source_has_room_tools =
        source_has_current_room_tools(source_feature_report.as_ref(), &mpq_directory);
    let source_auto_exit_on_death_enabled =
        source_auto_exit_on_death_enabled(source_feature_report.as_ref(), &mpq_directory);
    let room_tools_installed = if request.include_room_tools {
        install_in_game_room_tools(&mpq_directory, storage.as_ref(), &mut compatibility)?
    } else {
        false
    };
    let room_tools_available = room_tools_installed || source_has_room_tools;
    let esc_next_game_available = request.include_esc_next_game
        || source_feature_report.as_ref().is_some_and(|report| {
            report
                .feature_groups
                .iter()
                .any(|group| group.id == ESC_NEXT_GAME_FEATURE_ID)
        });
    if esc_next_game_available {
        install_esc_next_game(&mpq_directory, storage.as_ref(), room_tools_available)?;
    }
    let scene_shortcuts_available = request.include_scene_shortcuts
        || source_feature_report.as_ref().is_some_and(|report| {
            report
                .feature_groups
                .iter()
                .any(|group| group.id == scene_shortcuts::ID)
        });
    if scene_shortcuts_available {
        scene_shortcuts::install(&mpq_directory, storage.as_ref(), &mut compatibility)?;
    }
    let party_loot_available = request.include_party_loot
        || source_feature_report.as_ref().is_some_and(|report| {
            report
                .feature_groups
                .iter()
                .any(|group| group.id == party_loot::ID)
        });
    if party_loot_available {
        party_loot::install(&mpq_directory, storage.as_ref(), &mut compatibility)?;
    }
    let auto_exit_on_death_installed =
        if request.include_auto_exit_on_death && source_auto_exit_on_death_enabled.is_none() {
            install_auto_exit_on_death(&mpq_directory, storage.as_ref(), true, &mut compatibility)?
        } else {
            false
        };
    let auto_exit_on_death_enabled =
        source_auto_exit_on_death_enabled.or_else(|| auto_exit_on_death_installed.then_some(true));
    let auto_exit_on_death_available = auto_exit_on_death_enabled.is_some();
    if request.include_auto_exit_on_death && !auto_exit_on_death_available {
        return Err("死亡后自动退出安装失败：没有找到可安全复用的完整死亡界面布局".to_string());
    }
    if request.build_mode == AudioModBuildMode::Augment {
        for (name, baseline) in [
            ("misc.txt", &misc_baseline),
            ("sounds.txt", &sounds_baseline),
            ("levels.txt", &levels_baseline),
        ] {
            if !baseline.from_source_mod {
                compatibility.push(AudioModCompatibility {
                    target: format!("数据表 {name}"),
                    action: "use_game_baseline".to_string(),
                    detail: format!(
                        "源 Mod 未提供 {name}，已从本机 D2R 游戏数据补齐；源 Mod 中其他文件保持不变。"
                    ),
                });
            }
        }
    }
    let rune_plans = if include_runes {
        patch_rune_unit_definitions(&mpq_directory, storage.as_ref(), &mut compatibility)?
    } else {
        Vec::new()
    };
    let disabled_item_mapping = local_json_is_disabled(&mpq_directory, "data/hd/items/items.json")?;
    let needs_item_mapping = !selected_items.is_empty() || (include_runes && disabled_item_mapping);
    let (mut items_document, items_source) = if !needs_item_mapping {
        (serde_json::json!([]), "未选择扩展物品".to_string())
    } else {
        let mut tracked_codes: Vec<String> = selected_items
            .iter()
            .map(|item| item.code.to_string())
            .collect();
        if include_runes {
            tracked_codes.extend((1..=RUNE_COUNT).map(|number| format!("r{number:02}")));
        }
        read_telemetry_item_mapping(
            &mpq_directory,
            storage.as_ref(),
            &tracked_codes,
            &mut compatibility,
        )?
    };
    let baseline_items_document = if selected_items.is_empty() {
        None
    } else {
        storage
            .as_ref()
            .map(|storage| read_casc_json_asset(storage, "data/hd/items/items.json"))
            .transpose()?
    };
    let item_localization = if selected_items.is_empty() {
        HashMap::new()
    } else {
        match load_item_localization(&mpq_directory, storage.as_ref()) {
            Ok(localization) => localization,
            Err(error) => {
                compatibility.push(AudioModCompatibility {
                    target: "扩展物品名称".to_string(),
                    action: "use_builtin_fallback".to_string(),
                    detail: format!(
                        "未找到可读取的游戏物品名称表，将使用协议内置中英文名称；不影响声纹资源加工。详情：{error}"
                    ),
                });
                HashMap::new()
            }
        }
    };
    let item_plans = patch_item_unit_definitions(
        &mpq_directory,
        storage.as_ref(),
        &mut items_document,
        baseline_items_document.as_ref(),
        &selected_items,
        &item_localization,
        &mut compatibility,
    )?;
    progress(BuildProgress::new(
        "items",
        42,
        "正在准备物品实体并附加掉落声纹…",
    ));
    let item_catalog_entries = item_plans
        .iter()
        .map(|plan| plan.entry.clone())
        .collect::<Vec<_>>();
    let (mut sounds, mut definitions) =
        patch_sounds(sounds, &rune_plans, &item_plans, &mut compatibility)?;

    if request.area_coverage != AudioAreaCoverage::None {
        if areas.iter().any(|area| area.area_id == TRAVINCAL_AREA_ID) {
            inherit_travincal_area_ambience(&mpq_directory, storage.as_ref())?;
        }
        let first_area_index = sounds.max_number("*Index")? + 1;
        let area_template = sounds
            .row_by("Sound", "wilderness_day_2_hd")
            .or_else(|_| sounds.row_by("Sound", "scene_wilderness_day"))
            .or_else(|_| {
                let ambient_index = sounds.column("IsAmbientScene")?;
                sounds
                    .rows
                    .iter()
                    .find(|row| row[ambient_index] == "1")
                    .cloned()
                    .ok_or_else(|| "sounds.txt 中找不到持续环境音模板".to_string())
            })?;

        for (next_index, area) in (first_area_index..).zip(&areas) {
            let marker = TelemetryMarker::Area {
                area_id: area.area_id,
            };
            let sound = format!("audio_telemetry_a{}", area.area_id);
            let relative_path = format!("audio_telemetry\\areas\\a{}.flac", area.area_id);
            let ambience = area_ambience_sources
                .get(&area.area_id)
                .ok_or_else(|| format!("Area {} 缺少已解析的持续环境音", area.area_id))?;
            let mut row = area_template.clone();
            sounds.set(&mut row, "Sound", &sound)?;
            sounds.set(&mut row, "*Index", next_index.to_string())?;
            sounds.set(&mut row, "FileName", &relative_path)?;
            configure_sound_row(&sounds, &mut row, SoundRole::RuneGroundHeartbeat);
            for column in ["Loop", "Stream", "IsAmbientScene"] {
                set_if_present(&sounds, &mut row, column, "1");
            }
            set_if_present(&sounds, &mut row, "Fade In", "0");
            sounds.rows.push(row);
            definitions.push(SoundDefinition {
                marker,
                group: SoundAssetGroup::Area,
                sound,
                relative_path,
                source_filename: Some(ambience.filename.clone()),
                source_gain: ambience.source_gain,
                output_root: "data/hd/global/sfx",
            });
        }
    }
    // JCY opens LobbyBackgroundPanel even from character select. Its scene is a
    // different preset from the vanilla act selection background.
    let mut has_frontend_emitter = false;
    for (frontend_path, position) in [
        (
            "data/hd/env/preset/ui/frontendact2.json",
            [50.0, 4.0, 483.0],
        ),
        ("data/hd/env/preset/ui/lobby.json", [50.0, 0.0, 100.0]),
    ] {
        let frontend_local = mpq_directory.join(frontend_path);
        let text = if frontend_local.is_file() {
            read_utf8(&frontend_local)?
        } else {
            let Some(game) = storage.as_ref() else {
                continue;
            };
            match game.read(&casc_path(frontend_path)) {
                Ok(bytes) => {
                    String::from_utf8(bytes).map_err(|e| format!("{frontend_path}: {e}"))?
                }
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
                Err(e) => return Err(format!("{frontend_path}: {e}")),
            }
        };
        {
            // Lightweight Mods intentionally blank this preset to remove scenery.
            // Add only the audio entity; never restore the original heavy background.
            let mut preset = if text.trim_start_matches('\u{feff}').trim().is_empty() {
                serde_json::json!({"type":"Preset","name":"preset","dependencies":{},"entities":[],"terrain":{},"biomeFilename":"","perTileBiomeOverrides":[],"specialTiles":{}})
            } else {
                parse_json_value(&text)
                    .map_err(|error| format!("解析主界面资源 {frontend_path} 失败: {error}"))?
            };
            let entities = preset
                .get_mut("entities")
                .and_then(serde_json::Value::as_array_mut)
                .ok_or("主界面背景缺少 entities")?;
            entities.retain(|entity| entity["name"] != "D2RHubFrontendAudio");
            entities.push(serde_json::json!({"type":"Entity","name":"D2RHubFrontendAudio","id":3900182871u32,"components":[
            {"type":"AudioEmitterComponent","name":"D2RHubFrontendEmitter","audioId":"d2rhub_frontend_state","randomDelay":{"x":0.0,"y":0.0},"forceNoRandom":true},
            {"type":"TransformDefinitionComponent","name":"D2RHubFrontendPosition","position":{"x":position[0],"y":position[1],"z":position[2]},"orientation":{"x":0.0,"y":0.0,"z":0.0,"w":1.0},"scale":{"x":1.0,"y":1.0,"z":1.0},"inheritOnlyPosition":false}
        ]}));
            has_frontend_emitter = true;
            write_file(
                &frontend_local,
                serde_json::to_vec_pretty(&preset).map_err(|error| error.to_string())?,
            )?;
        }
    }
    if has_frontend_emitter {
        let mut row = sounds.row_by("Sound", "scene_wilderness_day")?;
        configure_sound_row(&sounds, &mut row, SoundRole::RuneGroundHeartbeat);
        let index = sounds.max_number("*Index")? + 1;
        sounds.set(&mut row, "Sound", "d2rhub_frontend_state")?;
        sounds.set(&mut row, "*Index", index.to_string())?;
        sounds.set(&mut row, "FileName", "audio_telemetry/frontend/state.flac")?;
        for (field, value) in [
            ("Redirect", ""),
            ("Channel", "sfx/ambient/scene-2d_hd"),
            ("IsMusic", "0"),
            ("Music Vol", "0"),
            ("IsAmbientScene", "1"),
            ("Defer Inst", "0"),
            ("Loop", "1"),
            ("Stream", "1"),
            ("Is2D", "1"),
            ("Volume Min", "255"),
            ("Volume Max", "255"),
            ("Fade In", "0"),
            ("Fade Out", "0"),
        ] {
            set_if_present(&sounds, &mut row, field, value);
        }
        sounds.rows.push(row);
        definitions.push(SoundDefinition {
            marker: TelemetryMarker::Frontend,
            group: SoundAssetGroup::Frontend,
            sound: "d2rhub_frontend_state".into(),
            relative_path: "audio_telemetry/frontend/state.flac".into(),
            source_filename: None,
            source_gain: 1.0,
            output_root: "data/hd/global/sfx",
        });
    }
    let (environments, levels) = if request.area_coverage == AudioAreaCoverage::None {
        (environments, levels)
    } else {
        patch_sound_environ_and_levels(environments, levels, &areas)?
    };
    for (file, base, content) in [
        ("levels.txt", &levels_baseline, levels.to_text()),
        (
            "soundenviron.txt",
            &sound_environment_baseline,
            environments.to_text(),
        ),
        ("misc.txt", &misc_baseline, misc.to_text()),
        ("sounds.txt", &sounds_baseline, sounds.to_text()),
    ] {
        composition::write_table(&excel_output.join(file), &base.text, &content)?;
    }
    if needs_item_mapping {
        write_file(
            &mpq_directory.join("data/hd/items/items.json"),
            serde_json::to_vec_pretty(&items_document)
                .map_err(|error| format!("序列化 items.json 失败: {error}"))?,
        )?;
    }
    let config = MarkerConfig {
        gain_db: request.gain_db.unwrap_or(MarkerConfig::default().gain_db),
        ..MarkerConfig::default()
    }
    .validate()?;
    let mut rune_assets = reusable_audio
        .as_ref()
        .map(|report| report.rune_assets.clone())
        .unwrap_or_default();
    let mut item_assets = reusable_audio
        .as_ref()
        .map(|report| report.item_assets.clone())
        .unwrap_or_default();
    let mut area_assets = reusable_audio
        .as_ref()
        .map(|report| report.area_assets.clone())
        .unwrap_or_default();
    let terror_assets = Vec::new();
    let mut frontend_assets = reusable_audio
        .as_ref()
        .map(|report| report.frontend_assets.clone())
        .unwrap_or_default();
    let definition_count = definitions.len().max(1);
    if reusable_audio.is_none() {
        for (definition_index, definition) in definitions.into_iter().enumerate() {
            if definition_index == 0 || definition_index % 16 == 0 {
                let percent = 46 + ((definition_index * 42) / definition_count) as u8;
                progress(BuildProgress::new(
                    "audio",
                    percent,
                    format!(
                        "正在加工声纹资源（{}/{definition_count}）…",
                        definition_index + 1
                    ),
                ));
            }
            let marker = definition.marker;
            let group = definition.group;
            let resolved_source = definition
                .source_filename
                .as_deref()
                .map(|filename| {
                    resolve_audio_source(
                        &mpq_directory,
                        storage.as_ref(),
                        filename,
                        &casc_cache,
                        &format!("{}-{}", marker_sort_key(marker), definition.sound),
                    )
                })
                .transpose()?;
            let source_audio = resolved_source
                .as_ref()
                .and_then(|source| source.path.as_deref());
            let output_path = mpq_directory
                .join(definition.output_root)
                .join(definition.relative_path.replace('\\', "/"));
            let marker_config = if matches!(
                marker,
                TelemetryMarker::Area { .. } | TelemetryMarker::Frontend
            ) {
                MarkerConfig {
                    gain_db: config.gain_db.min(-40.0),
                    ..config
                }
            } else {
                config
            };
            let confidence = write_marker_flac_with_source_gain(
                &output_path,
                marker,
                source_audio,
                definition.source_gain,
                marker_config,
            )?;
            let asset = AudioModAsset {
                marker,
                label: asset_label(marker, &areas, &item_catalog_entries),
                sound: definition.sound,
                relative_path: definition.relative_path,
                sha256: Some(audio_digest(&output_path)?),
                source_audio: resolved_source.as_ref().map(|source| source.label.clone()),
                preserved_source_audio: source_audio.is_some(),
                confidence,
            };
            match group {
                SoundAssetGroup::Rune => rune_assets.push(asset),
                SoundAssetGroup::Item => item_assets.push(asset),
                SoundAssetGroup::Area => area_assets.push(asset),
                SoundAssetGroup::Frontend => frontend_assets.push(asset),
            }
        }
    } else {
        progress(BuildProgress::new(
            "audio",
            88,
            "声纹参数与配方未变化，正在直接复用已有声纹…",
        ));
        compatibility.push(AudioModCompatibility {
            target: "声纹识别功能组".to_string(),
            action: "reuse_verified_feature_group".to_string(),
            detail: "源 Mod 的声纹配方版本、覆盖范围、跟踪类别、增益参数、目录和全部声纹文件均已核对一致；本次没有重新编码或覆盖声纹文件。".to_string(),
        });
    }
    if casc_cache.is_dir() {
        std::fs::remove_dir_all(&casc_cache).map_err(|error| {
            format!("清理 CASC 环境音缓存失败 {}: {error}", casc_cache.display())
        })?;
    }

    progress(BuildProgress::new(
        "catalogs",
        90,
        "正在生成识别清单并自检…",
    ));

    let modinfo_path = mpq_directory.join("modinfo.json");
    let mut modinfo = if modinfo_path.is_file() {
        parse_json_value(&read_utf8(&modinfo_path)?)
            .map_err(|error| format!("解析源 Mod modinfo.json 失败: {error}"))?
    } else {
        serde_json::json!({})
    };
    let modinfo_object = modinfo
        .as_object_mut()
        .ok_or_else(|| "源 Mod modinfo.json 必须是 JSON 对象".to_string())?;
    modinfo_object.insert(
        "name".to_string(),
        serde_json::Value::String(mod_name.clone()),
    );
    if request.build_mode == AudioModBuildMode::Minimal {
        modinfo_object.insert(
            "author".to_string(),
            serde_json::Value::String("D2R Audio Telemetry".to_string()),
        );
    }
    modinfo_object
        .entry("savepath".to_string())
        .or_insert_with(|| serde_json::Value::String("../".to_string()));
    modinfo_object.insert(
        "audio_telemetry_protocol".to_string(),
        serde_json::json!(PROTOCOL_VERSION),
    );
    write_file(
        &modinfo_path,
        serde_json::to_vec_pretty(&modinfo)
            .map_err(|error| format!("生成 modinfo.json 失败: {error}"))?,
    )?;
    let catalog_file = AreaCatalogFile {
        protocol_version: PROTOCOL_VERSION,
        source_levels: if request.build_mode == AudioModBuildMode::Minimal {
            format!(
                "CASC:{}:data/global/excel/levels.txt",
                game_root
                    .as_deref()
                    .unwrap_or_else(|| Path::new("?"))
                    .display()
            )
        } else {
            levels_baseline.source.clone()
        },
        areas: areas.clone(),
    };
    let catalog_json = serde_json::to_vec_pretty(&catalog_file)
        .map_err(|error| format!("生成地图声纹目录失败: {error}"))?;
    write_file(
        &staging_mod_directory.join(AREA_CATALOG_FILE_NAME),
        &catalog_json,
    )?;
    let item_catalog_file = build_item_catalog_file(items_source, item_catalog_entries.clone());
    let item_catalog_json = serde_json::to_vec_pretty(&item_catalog_file)
        .map_err(|error| format!("生成物品声纹目录失败: {error}"))?;
    write_file(
        &staging_mod_directory.join(ITEM_CATALOG_FILE_NAME),
        &item_catalog_json,
    )?;

    let area_count = areas.len();
    let mut capabilities = source_feature_report
        .as_ref()
        .map(|report| report.capabilities.clone())
        .unwrap_or_default();
    capabilities.retain(|capability| {
        capability != TERROR_IMMEDIATE_ENTRY_CAPABILITY
            && capability != AREA_ENTRY_PROBE_CAPABILITY
            && capability != TERROR_ZONE_STATE_CAPABILITY
            && capability != IN_GAME_ROOM_TOOLS_CAPABILITY
            && capability != AUTO_EXIT_ON_DEATH_CAPABILITY
    });
    capabilities.push("ocr_scene_catalog_v1".into());
    if room_tools_available {
        capabilities.push(IN_GAME_ROOM_TOOLS_CAPABILITY.to_string());
    }
    if auto_exit_on_death_available {
        capabilities.push(AUTO_EXIT_ON_DEATH_CAPABILITY.to_string());
    }
    let mut feature_groups = source_feature_report
        .as_ref()
        .map(|report| report.feature_groups.clone())
        .unwrap_or_default();
    feature_groups.retain(|group| {
        group.id != AUDIO_TELEMETRY_FEATURE_ID
            && group.id != IN_GAME_ROOM_TOOLS_FEATURE_ID
            && group.id != AUTO_EXIT_ON_DEATH_FEATURE_ID
    });
    feature_groups.push(audio_feature_group(
        audio_fingerprint.clone(),
        reusable_audio.is_some(),
    ));
    if room_tools_available {
        feature_groups.push(room_tools_feature_group(
            !room_tools_installed && source_has_room_tools,
        ));
    }
    if auto_exit_on_death_available {
        feature_groups.push(auto_exit_on_death_feature_group(
            !auto_exit_on_death_installed && source_auto_exit_on_death_enabled.is_some(),
        ));
    }
    feature_groups.retain(|group| group.id != ESC_NEXT_GAME_FEATURE_ID);
    capabilities.retain(|capability| capability != ESC_NEXT_GAME_CAPABILITY);
    if esc_next_game_available {
        feature_groups.push(esc_next_game_feature_group());
        capabilities.push(ESC_NEXT_GAME_CAPABILITY.to_string());
    }
    feature_groups.retain(|group| group.id != scene_shortcuts::ID);
    capabilities.retain(|value| value != scene_shortcuts::ID);
    if scene_shortcuts_available {
        feature_groups.push(scene_shortcuts::feature_group());
        capabilities.push(scene_shortcuts::ID.into());
    }
    navigation::record(&navigation, &mut feature_groups, &mut capabilities);
    if let Some((group, _)) = &inventory {
        feature_groups.retain(|existing| existing.id != jcy_inventory::ID);
        feature_groups.push(group.clone());
        capabilities.retain(|id| id != jcy_inventory::ID);
        capabilities.push(jcy_inventory::ID.into());
    }
    feature_groups.retain(|group| group.id != party_loot::ID);
    capabilities.retain(|value| value != party_loot::ID);
    if party_loot_available {
        feature_groups.push(party_loot::feature_group());
        capabilities.push(party_loot::ID.into());
    }

    let report = BuildAudioModReport {
        manifest_format: "d2r-audio-telemetry-mod".to_string(),
        producer: "d2r-audio-mod".to_string(),
        producer_version: env!("CARGO_PKG_VERSION").to_string(),
        recipe_version: AUDIO_MOD_RECIPE_VERSION,
        capabilities,
        feature_groups,
        generated_at_unix: SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs(),
        protocol_version: PROTOCOL_VERSION,
        build_mode: report_build_mode,
        area_coverage: request.area_coverage,
        mod_name: mod_name.clone(),
        mod_directory: final_mod_directory.to_string_lossy().to_string(),
        mpq_directory: final_mpq_directory.to_string_lossy().to_string(),
        source_excel_directory: if report_build_mode == AudioModBuildMode::Minimal
            || (misc_baseline.from_source_mod
            && sounds_baseline.from_source_mod
            && levels_baseline.from_source_mod)
        {
            source_excel_directory
        } else {
            format!(
                "mixed:misc.txt={};sounds.txt={};levels.txt={}",
                misc_baseline.source, sounds_baseline.source, levels_baseline.source
            )
        },
        source_mod_copied,
        source_mod_name,
        sound_environment_source: "mapped area ambience + OCR fallback".into(),
        launch_arguments: format!("-mod {mod_name} -txt"),
        rune_assets,
        item_assets,
        area_assets,
        terror_assets,
        frontend_assets,
        area_catalog: areas,
        compatibility,
        notes: vec![
            format!(
                "已按选择加工 {} 个符文与 {} 个扩展物品；每个目标均克隆原实体与 Flippy ↔ Ground 状态机，并同步复制其普通/低配背包 sprite，在独立 items.json 映射下保留原模型、物品图标、动画、VFX、依赖和转场。",
                if include_runes { RUNE_COUNT } else { 0 },
                item_catalog_entries.len()
            ),
            "misc.txt 的 dropsound 与 usesound 均保持原值；背包/仓库不进入地面状态。"
                .to_string(),
            format!("地区声纹与 OCR 共用名称目录（{} 项）；恐惧区域由紫色提示像素判定。",area_count),
            "v7 掉落和敌对提示声纹保持独立；地区声纹优先，OCR 兜底；TZ 状态由紫色提示像素确认。".into(),
            if room_tools_available {
                "局内右上角的 0.30 倍紧凑工具栏可在确认后开始下一局，或按 MDK 原始消息链打开创建/加入；自动流程使用 PausePanel 的 Esc+左/右两次+确认安全入口。自动填写在表单聚焦后用 F13 调用原生 CfgChat 文本态，Tab 切换密码并提交，全程不移动鼠标或点击 HWND。".to_string()
            } else {
                "本次没有可安全复用的完整游戏 UI 布局，未追加局内房间工具。".to_string()
            },
            if auto_exit_on_death_enabled == Some(true) {
                "死亡弹窗保留源布局，仅追加 10ms 具名入口；独立退出面板再等待 100ms 后离开当前游戏。该功能发生在死亡判定后，不能避免死亡。".to_string()
            } else if auto_exit_on_death_enabled == Some(false) {
                "死亡自动退房能力已安装但当前停用；死亡界面没有启动定时器，可在 D2RHub 的具体 Mod 条目中直接启用。".to_string()
            } else {
                "本次未安装死亡后自动退出。".to_string()
            },
        ],
    };
    let mut report = report;
    if request.include_hostile_auto_restart
        || report.feature_groups.iter().any(|g| g.id == hostile::ID)
    {
        hostile::install(&mpq_directory, storage.as_ref())?;
        report.feature_groups.retain(|g| g.id != hostile::ID);
        report.feature_groups.push(hostile::feature_group());
        report.capabilities.retain(|c| c != hostile::ID);
        report.capabilities.push(hostile::ID.into());
        if !request.include_audio_telemetry {
            report
                .notes
                .retain(|note| !note.contains("产物不包含声纹文件"));
        }
        report.notes.push("已安装独立敌对提示音与双击 Esc 下一局；无需场景、掉落识别。开启游戏声音后，由 Hub 的敌对自动重开设置控制执行范围。".into());
    }
    navigation::finish(navigation, storage.as_ref(), &mpq_directory, &mut report)?;
    write_mod_manifests(&staging_mod_directory, &report)?;
    write_file(
        &staging_mod_directory.join("README-安装与测试.txt"),
        format!(
            "D2R 音频遥测 Mod 工具\r\n\r\n启动参数：{}\r\n\r\n1. 输出目录是独立组合 Mod，源 Mod 没有被修改。\r\n2. 在你的启动器中启用上面的 -mod/-txt；本工具不会修改账号或启动器配置。\r\n3. Mod 只播放 v7 协议声纹；接收、统计由兼容软件独立完成。\r\n4. 所选掉落只加工世界实体的 Flippy 音频入口，背包/仓库 usesound 与 misc.txt dropsound 保持原值。\r\n5. 原实体与状态机从源 Mod 或本机游戏克隆，并同步复制其普通/低配背包 sprite；原模型、物品图标、动画、VFX、依赖和转场保留，原入口已有声音时保留原声并混入声纹。\r\n6. 主界面条目使用独立文件，不修改恐惧区域复用的 options_hd.flac。\r\n7. 本次地图覆盖：{}；掉落覆盖：{} 个符文、{} 个扩展物品。\r\n8. 游戏“音效”通道必须非静音；若仅依赖主界面音乐兜底，音乐通道也不能完全静音。\r\n9. 声纹只能区分基础物品代码，不能区分共享同一代码的词缀、品质或鉴定结果。\r\n10. {}\r\n11. 死亡后自动退出：{}；它不能避免死亡或挽救专家模式角色。\r\n",
            report.launch_arguments,
            if report.area_coverage == AudioAreaCoverage::AllAreas { "全部区域" } else { "女伯爵路线" },
            report.rune_assets.len(),
            report.item_assets.len(),
            if room_tools_available {
                "进入在线游戏后，右上角紧凑工具栏可在二次确认后开始下一局；自动创建/加入使用 Esc+左/右两次+确认的安全入口。自动填写在原生表单聚焦后以 F13 调用 D2R 原生 CfgChat 文本态，Tab 切换密码并提交；不会激活窗口、移动鼠标、点击 HWND 或使用剪贴板，可用 Esc 或面板关闭按钮退出。"
            } else {
                "本次未追加局内房间工具；加工现有 Mod 时请同时提供有效的 D2R 游戏目录。"
            },
            match auto_exit_on_death_enabled {
                Some(true) => "已安装并启用",
                Some(false) => "已安装但停用",
                None => "未安装",
            }
        ),
    )?;
    progress(BuildProgress::new("finish", 98, "正在完成 Mod…"));
    staging.commit(&final_mod_directory)?;
    progress(BuildProgress::new("complete", 100, "Mod 已准备完成"));
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn room_submission_delays_preserve_exit_and_quick_recreate_timing() {
        for (create, message) in [
            (true, "CreateGame:CreateGame"),
            (false, "JoinGame:JoinGame"),
        ] {
            let layout = room_submission_layout(create);
            assert!(layout_has_direct_timed_message(
                &layout,
                "PausePanelMessage:ExitGame",
                0.05
            ));
            assert!(layout_has_direct_timed_message(&layout, message, 0.05));
            let steps: Vec<_> = layout["children"]
                .as_array()
                .unwrap()
                .iter()
                .filter(|child| {
                    matches!(
                        child["name"].as_str(),
                        Some(
                            "D2RHubRoomSubmissionExitGame"
                                | "D2RHubRoomSubmissionCommit"
                                | "D2RHubRoomSubmissionClose"
                        )
                    )
                })
                .map(|child| {
                    (
                        child["name"].as_str().unwrap(),
                        child["fields"]["time"].as_f64().unwrap(),
                    )
                })
                .collect();
            assert_eq!(
                steps,
                vec![
                    ("D2RHubRoomSubmissionExitGame", 0.05),
                    ("D2RHubRoomSubmissionCommit", 0.05),
                    ("D2RHubRoomSubmissionClose", 0.05)
                ]
            );
            assert_eq!(
                layout_field_value_count(
                    &layout,
                    &format!(
                        "PanelManager:ClosePanel:{}",
                        layout["name"].as_str().unwrap()
                    )
                ),
                1
            );
        }
        let quick = quick_recreate_layout();
        assert!(layout_has_direct_timed_message(
            &quick,
            "CharacterSelect:LoadCharacter:2",
            0.05
        ));
    }

    fn write_room_tool_baseline(mpq: &Path) {
        let layouts = mpq.join(UI_LAYOUTS_DIRECTORY);
        write_file(
            &layouts.join("HudWarningshd.json"),
            br#"{ type: 'HUDWarningsPanel', name: 'HUDWarnings', fields: { priority: -100 }, children: [] }"#,
        )
        .unwrap();
        for pause_layout in ["pauselayouthd.json", "pauselayoutgardenhd.json"] {
            write_file(
                &layouts.join(pause_layout),
                br#"{
                    type: 'PausePanel', name: 'PauseLayout',
                    fields: { priority: 9001, defaultWidget: 'ReturnToGame' },
                    children: [{ type: 'ButtonWidget', name: 'ReturnToGame', fields: { acceptsReturnKey: true, onClickMessage: 'PausePanelMessage:Close' } }],
                }"#,
            )
            .unwrap();
        }
        write_file(
            &layouts.join("creategamepanelhd.json"),
            br#"{
                type: 'CreateGamePanel', name: 'CreateGamePanel',
                fields: { defaultWidget: 'GameNameInput' },
                children: [
                    { type: 'TextBoxWidget', name: 'CreateFields', children: [
                        { type: 'TextBoxWidget', name: 'GameNameInput', fields: { imeEnabled: true } },
                        { type: 'TextBoxWidget', name: 'PasswordInput', fields: { imeEnabled: true } },
                        { type: 'TextBoxWidget', name: 'DescriptionInput', fields: { imeEnabled: true } },
                    ] },
                    { type: 'ButtonWidget', name: 'CreateGameButton', fields: { onClickMessage: 'CreateGame:CreateGame' } },
                ],
            }"#,
        )
        .unwrap();
        write_file(
            &layouts.join("joingamepanelhd.json"),
            br#"{
                type: 'JoinGamePanel', name: 'JoinGamePanel',
                fields: { defaultWidget: 'NameInput' },
                children: [
                    { type: 'TextBoxWidget', name: 'NameInput', fields: { imeEnabled: true } },
                    { type: 'TextBoxWidget', name: 'PasswordInput', fields: { imeEnabled: true } },
                    { type: 'TextBoxWidget', name: 'SearchInput', fields: { imeEnabled: true } },
                    { type: 'ButtonWidget', name: 'JoinButton', fields: { rect: { x: 330, y: 1080 }, onClickMessage: 'JoinGame:JoinGame' } },
                ],
            }"#,
        )
        .unwrap();
    }

    #[test]
    fn esc_removes_legacy_hud_cleanup_and_keeps_pause_timeout() {
        let root = std::env::temp_dir().join(format!("d2rhub-esc-hud-{}", uuid::Uuid::new_v4()));
        write_room_tool_baseline(&root);
        let custom = serde_json::json!({"type":"TimerWidget","name":"ExistingLauncher","fields":{"time":0.1,"message":"PanelManager:OpenPanel:ExistingPanel"}});
        let mut hud = read_local_or_casc_json(&root, None, HUD_WARNINGS_LAYOUT).unwrap();
        hud["children"] = serde_json::json!([custom, close_esc_arm_timer()]);
        write_json_layout(&root, HUD_WARNINGS_LAYOUT, &hud).unwrap();
        for _ in 0..2 {
            install_esc_next_game(&root, None, true).unwrap();
            let hud = read_local_or_casc_json(&root, None, HUD_WARNINGS_LAYOUT).unwrap();
            assert_eq!(hud["children"], serde_json::json!([custom]));
            for path in PAUSE_LAYOUTS {
                let pause = read_local_or_casc_json(&root, None, path).unwrap();
                assert_eq!(
                    layout_field_value_count(
                        &pause,
                        "PanelManager:OpenPanel:D2RHubQuickRecreateEscArm"
                    ),
                    1
                );
                assert!(layout_has_direct_timed_message(
                    &pause,
                    "PanelManager:ClosePanel:D2RHubQuickRecreateEscArm",
                    0.5
                ));
            }
        }
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn empty_sound_reference_is_silence_without_game_fallback() {
        let source = resolve_audio_source(
            Path::new("not-used"),
            None,
            "",
            Path::new("not-used"),
            "silent",
        )
        .unwrap();
        assert!(source.path.is_none());
    }

    #[test]
    fn joining_submits_native_message_without_exit_or_commit_controller() {
        let root =
            std::env::temp_dir().join(format!("d2rhub-direct-join-{}", uuid::Uuid::new_v4()));
        write_room_tool_baseline(&root);
        let path = "data/global/ui/layouts/joingamepanelhd.json";
        let mut form = read_local_or_casc_json(&root, None, path).unwrap();
        for name in ["NameInput", "PasswordInput"] {
            find_layout_node_mut(&mut form, name).unwrap()["fields"]["onReturnInputMessage"] =
                serde_json::json!("JoinGame:JoinGame");
        }
        write_json_layout(&root, path, &form).unwrap();
        patch_room_form_layout(&root, None, path, "NameInput").unwrap();
        let joined = read_local_or_casc_json(
            &root,
            None,
            "data/global/ui/layouts/D2RHubInGameJoinGamehd.json",
        )
        .unwrap();
        assert_eq!(layout_field_value_count(&joined, "JoinGame:JoinGame"), 3);
        assert_eq!(
            layout_field_value_count(&joined, "PausePanelMessage:ExitGame"),
            0
        );
        assert_eq!(
            layout_field_value_count(&joined, "PanelManager:OpenPanel:D2RHubCommitJoinGame"),
            0
        );
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn default_hell_is_only_added_once_to_in_game_create_form() {
        let root =
            std::env::temp_dir().join(format!("d2rhub-default-hell-{}", uuid::Uuid::new_v4()));
        write_room_tool_baseline(&root);
        for _ in 0..2 {
            for (file, input) in [
                ("creategamepanelhd.json", "GameNameInput"),
                ("joingamepanelhd.json", "NameInput"),
            ] {
                patch_room_form_layout(
                    &root,
                    None,
                    &format!("{UI_LAYOUTS_DIRECTORY}/{file}"),
                    input,
                )
                .unwrap();
            }
            for file in [
                "creategamepanelhd.json",
                "joingamepanelhd.json",
                "D2RHubInGameJoinGamehd.json",
            ] {
                let form =
                    read_local_or_casc_json(&root, None, &format!("{UI_LAYOUTS_DIRECTORY}/{file}"))
                        .unwrap();
                assert!(find_layout_node(&form, "D2RHubDefaultHell").is_none());
            }
            let form = read_local_or_casc_json(
                &root,
                None,
                &format!("{UI_LAYOUTS_DIRECTORY}/D2RHubInGameCreateGamehd.json"),
            )
            .unwrap();
            assert_eq!(form["fields"]["defaultWidget"], "GameNameInput");
            assert_eq!(
                form["children"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .filter(|child| child["name"] == "D2RHubDefaultHell")
                    .count(),
                1
            );
            assert_eq!(
                find_layout_node(&form, "D2RHubDefaultHell").unwrap(),
                &serde_json::json!({
                    "type": "TimerWidget", "name": "D2RHubDefaultHell",
                    "fields": {"time": 0.05, "message": "CreateGame:SetDifficulty:2"}
                })
            );
            assert!(
                layout_field_value_count(&form, "PanelManager:OpenPanel:D2RHubCommitCreateGame")
                    > 0
            );
            assert_eq!(layout_field_value_count(&form, "CreateGame:CreateGame"), 0);
        }
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    #[ignore = "requires D2RHUB_AUDIO_GAME_ROOT"]
    fn room_tools_can_be_built_without_audio_telemetry() {
        let root =
            std::env::temp_dir().join(format!("d2rhub-room-only-build-{}", uuid::Uuid::new_v4()));
        let source = root.join("plain.mpq");
        let output = root.join("mods");
        write_room_tool_baseline(&source);

        let report = build(BuildAudioModRequest {
            build_mode: AudioModBuildMode::Augment,
            source_directory: Some(source.to_string_lossy().into_owned()),
            game_directory: Some(std::env::var("D2RHUB_AUDIO_GAME_ROOT").unwrap()),
            area_coverage: AudioAreaCoverage::AllAreas,
            tracked_categories: default_tracked_categories(),
            output_directory: Some(output.to_string_lossy().into_owned()),
            mod_name: Some("RoomToolsOnly".to_string()),
            sound_environment_file: None,
            gain_db: None,
            include_audio_telemetry: false,
            include_room_tools: true,
            include_esc_next_game: false,
            include_scene_shortcuts: false,
            include_party_loot: false,
            include_jcy_inventory: false,
            nav_dir: None,
            inventory_preset: None,
            include_hostile_auto_restart: false,
            include_auto_exit_on_death: false,
        })
        .unwrap();

        assert_eq!(report.feature_groups.len(), 1);
        assert_eq!(report.feature_groups[0].id, IN_GAME_ROOM_TOOLS_FEATURE_ID);
        assert!(report.rune_assets.is_empty());
        assert!(!output
            .join("RoomToolsOnly")
            .join(AREA_CATALOG_FILE_NAME)
            .exists());
        assert!(output
            .join("RoomToolsOnly")
            .join(MOD_MANIFEST_FILE_NAME)
            .is_file());
        assert!(output
            .join("RoomToolsOnly/RoomToolsOnly.mpq")
            .join(UI_LAYOUTS_DIRECTORY)
            .join("D2RHubRoomToolbarhd.json")
            .is_file());
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn lightweight_travincal_presets_are_preserved_byte_for_byte() {
        let root = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
        let path = root.join(TRAVINCAL_PRESET);
        for bytes in [
            b"".as_slice(),
            br#"{"type":"Preset","name":"preset","dependencies":{"models":[]},"specialTiles":{}}"#,
        ] {
            write_file(&path, bytes).unwrap();
            inherit_travincal_area_ambience(&root, None).unwrap();
            assert_eq!(std::fs::read(&path).unwrap(), bytes);
        }
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn auto_exit_on_death_is_opt_in_preserves_the_modal_and_normalizes_legacy_timers() {
        let root = std::env::temp_dir().join(format!(
            "d2rhub-death-exit-only-build-{}",
            uuid::Uuid::new_v4()
        ));
        let source = root.join("plain.mpq");
        let output = root.join("mods");
        let layouts = source.join(UI_LAYOUTS_DIRECTORY);
        write_file(
            &layouts.join("youdiedmodalhd.json"),
            br#"{
                type: 'YouDiedModal', name: 'YouDiedModal',
                fields: { drawTint: true, isDismissable: false },
                children: [
                    { type: 'TextBoxWidget', name: 'MainText', fields: { rect: { y: 700 } } },
                    { type: 'TimerWidget', name: 'autoexit', fields: {
                        time: 0.01, message: 'PanelManager:OpenPanel:exitgame',
                    } },
                ],
            }"#,
        )
        .unwrap();

        let report = build(BuildAudioModRequest {
            build_mode: AudioModBuildMode::Augment,
            source_directory: Some(source.to_string_lossy().into_owned()),
            game_directory: None,
            area_coverage: AudioAreaCoverage::AllAreas,
            tracked_categories: default_tracked_categories(),
            output_directory: Some(output.to_string_lossy().into_owned()),
            mod_name: Some("DeathExitOnly".to_string()),
            sound_environment_file: None,
            gain_db: None,
            include_audio_telemetry: false,
            include_room_tools: false,
            include_esc_next_game: false,
            include_scene_shortcuts: false,
            include_party_loot: false,
            include_jcy_inventory: false,
            nav_dir: None,
            inventory_preset: None,
            include_hostile_auto_restart: false,
            include_auto_exit_on_death: true,
        })
        .unwrap();

        assert_eq!(
            report.feature_groups,
            vec![auto_exit_on_death_feature_group(false)]
        );
        assert!(report.rune_assets.is_empty());
        let output_mpq = output.join("DeathExitOnly/DeathExitOnly.mpq");
        let death_modal =
            parse_json_value(&read_utf8(&output_mpq.join(YOU_DIED_LAYOUT)).unwrap()).unwrap();
        assert!(find_layout_node(&death_modal, "MainText").is_some());
        assert!(find_layout_node(&death_modal, "autoexit").is_none());
        let launcher = find_layout_node(&death_modal, AUTO_EXIT_ON_DEATH_LAUNCHER).unwrap();
        assert_eq!(
            launcher
                .pointer("/fields/message")
                .and_then(serde_json::Value::as_str),
            Some("PanelManager:OpenPanel:D2RHubAutoExitOnDeath")
        );
        let exit_panel = parse_json_value(
            &read_utf8(&output_mpq.join(format!(
                "{UI_LAYOUTS_DIRECTORY}/{AUTO_EXIT_ON_DEATH_PANEL}hd.json"
            )))
            .unwrap(),
        )
        .unwrap();
        assert_eq!(
            exit_panel.get("type").and_then(serde_json::Value::as_str),
            Some("PausePanel")
        );
        assert_eq!(
            find_layout_node(&exit_panel, "D2RHubAutoExitOnDeathCommit")
                .and_then(|node| node.pointer("/fields/message"))
                .and_then(serde_json::Value::as_str),
            Some("PausePanelMessage:ExitGame")
        );
        assert!(!output_mpq
            .join(format!("{UI_LAYOUTS_DIRECTORY}/exitgamehd.json"))
            .exists());

        install_auto_exit_on_death(&output_mpq, None, true, &mut Vec::new()).unwrap();
        let installed_twice =
            parse_json_value(&read_utf8(&output_mpq.join(YOU_DIED_LAYOUT)).unwrap()).unwrap();
        let launcher_count = installed_twice
            .get("children")
            .and_then(serde_json::Value::as_array)
            .unwrap()
            .iter()
            .filter(|child| {
                child.get("name").and_then(serde_json::Value::as_str)
                    == Some(AUTO_EXIT_ON_DEATH_LAUNCHER)
            })
            .count();
        assert_eq!(launcher_count, 1);

        // Activation is runtime Mod configuration, not a processing parameter. Once a source owns
        // the capability, later additive processing preserves the source layout state.
        install_auto_exit_on_death(&output_mpq, None, false, &mut Vec::new()).unwrap();
        assert!(auto_exit_on_death_layouts_are_current(&output_mpq, false));

        let disabled_output = root.join("disabled-mods");
        let disabled = build(BuildAudioModRequest {
            build_mode: AudioModBuildMode::Augment,
            source_directory: Some(output.join("DeathExitOnly").to_string_lossy().into_owned()),
            game_directory: None,
            area_coverage: AudioAreaCoverage::AllAreas,
            tracked_categories: default_tracked_categories(),
            output_directory: Some(disabled_output.to_string_lossy().into_owned()),
            mod_name: Some("DeathExitDisabled".to_string()),
            sound_environment_file: None,
            gain_db: None,
            include_audio_telemetry: false,
            include_room_tools: false,
            include_esc_next_game: false,
            include_scene_shortcuts: false,
            include_party_loot: false,
            include_jcy_inventory: false,
            nav_dir: None,
            inventory_preset: None,
            include_hostile_auto_restart: false,
            include_auto_exit_on_death: true,
        })
        .unwrap();
        assert_eq!(
            disabled.feature_groups,
            vec![auto_exit_on_death_feature_group(true)]
        );
        let disabled_mpq = disabled_output.join("DeathExitDisabled/DeathExitDisabled.mpq");
        assert!(auto_exit_on_death_layouts_are_current(&disabled_mpq, false));
        let disabled_modal =
            parse_json_value(&read_utf8(&disabled_mpq.join(YOU_DIED_LAYOUT)).unwrap()).unwrap();
        assert!(find_layout_node(&disabled_modal, AUTO_EXIT_ON_DEATH_LAUNCHER).is_none());
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    #[ignore = "requires D2RHUB_AUDIO_GAME_ROOT"]
    fn adding_room_tools_reuses_an_unchanged_audio_group() {
        let root =
            std::env::temp_dir().join(format!("d2rhub-audio-reuse-build-{}", uuid::Uuid::new_v4()));
        let source_root = root.join("AudioFirst");
        let source_mpq = source_root.join("AudioFirst.mpq");
        let output = root.join("mods");
        write_room_tool_baseline(&source_mpq);
        let relative_path = "audio_telemetry\\runes\\r01.flac";
        let source_flac = source_mpq
            .join("data/hd/global/sfx")
            .join(relative_path.replace('\\', "/"));
        write_marker_flac(
            &source_flac,
            TelemetryMarker::Rune { rune_number: 1 },
            None,
            MarkerConfig::default(),
        )
        .unwrap();
        let original = std::fs::read(&source_flac).unwrap();
        write_file(
            &source_root.join(AREA_CATALOG_FILE_NAME),
            br#"{"protocol_version":7,"source_levels":"fixture","areas":[]}"#,
        )
        .unwrap();
        write_file(
            &source_root.join(ITEM_CATALOG_FILE_NAME),
            br#"{"protocol_version":7,"source":"fixture","items":[]}"#,
        )
        .unwrap();
        let audio_group = audio_feature_group("fixture-audio-fingerprint".to_string(), false);
        let source_report = BuildAudioModReport {
            manifest_format: "d2r-audio-telemetry-mod".to_string(),
            producer: "d2r-audio-mod".to_string(),
            producer_version: env!("CARGO_PKG_VERSION").to_string(),
            recipe_version: AUDIO_MOD_RECIPE_VERSION,
            capabilities: vec![
                TERROR_IMMEDIATE_ENTRY_CAPABILITY.to_string(),
                "future_feature_capability_v1".to_string(),
            ],
            feature_groups: vec![
                audio_group,
                ModFeatureGroup {
                    id: "future_feature".to_string(),
                    recipe_version: 3,
                    fingerprint: "future-v3;fixture=true".to_string(),
                    reused_from_source: false,
                },
            ],
            generated_at_unix: 1,
            protocol_version: PROTOCOL_VERSION,
            build_mode: AudioModBuildMode::Minimal,
            area_coverage: AudioAreaCoverage::AllAreas,
            mod_name: "AudioFirst".to_string(),
            mod_directory: source_root.to_string_lossy().into_owned(),
            mpq_directory: source_mpq.to_string_lossy().into_owned(),
            source_excel_directory: String::new(),
            source_mod_copied: false,
            source_mod_name: None,
            sound_environment_source: "fixture".to_string(),
            launch_arguments: "-mod AudioFirst -txt".to_string(),
            rune_assets: vec![AudioModAsset {
                marker: TelemetryMarker::Rune { rune_number: 1 },
                label: "El".to_string(),
                sound: "fixture".to_string(),
                relative_path: relative_path.to_string(),
                sha256: None,
                source_audio: None,
                preserved_source_audio: false,
                confidence: 1.0,
            }],
            item_assets: Vec::new(),
            area_assets: Vec::new(),
            terror_assets: Vec::new(),
            frontend_assets: Vec::new(),
            area_catalog: Vec::new(),
            compatibility: Vec::new(),
            notes: Vec::new(),
        };
        write_mod_manifests(&source_root, &source_report).unwrap();

        let report = build(BuildAudioModRequest {
            build_mode: AudioModBuildMode::Augment,
            source_directory: Some(source_root.to_string_lossy().into_owned()),
            game_directory: Some(std::env::var("D2RHUB_AUDIO_GAME_ROOT").unwrap()),
            area_coverage: AudioAreaCoverage::AllAreas,
            tracked_categories: default_tracked_categories(),
            output_directory: Some(output.to_string_lossy().into_owned()),
            mod_name: Some("AudioAndRooms".to_string()),
            sound_environment_file: None,
            gain_db: None,
            include_audio_telemetry: false,
            include_room_tools: true,
            include_esc_next_game: true,
            include_scene_shortcuts: false,
            include_party_loot: false,
            include_jcy_inventory: false,
            nav_dir: None,
            inventory_preset: None,
            include_hostile_auto_restart: false,
            include_auto_exit_on_death: false,
        })
        .unwrap();

        assert!(report
            .feature_groups
            .iter()
            .any(|group| { group.id == AUDIO_TELEMETRY_FEATURE_ID && group.reused_from_source }));
        assert!(report
            .feature_groups
            .iter()
            .any(|group| group.id == IN_GAME_ROOM_TOOLS_FEATURE_ID));
        assert!(report.feature_groups.iter().any(|group| {
            group.id == "future_feature" && group.recipe_version == 3 && group.reused_from_source
        }));
        assert!(report
            .capabilities
            .iter()
            .any(|capability| capability == "future_feature_capability_v1"));
        let output_flac = output
            .join("AudioAndRooms/AudioAndRooms.mpq/data/hd/global/sfx")
            .join(relative_path.replace('\\', "/"));
        assert_eq!(std::fs::read(output_flac).unwrap(), original);
        assert!(output
            .join("AudioAndRooms")
            .join(AREA_CATALOG_FILE_NAME)
            .is_file());
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn room_tools_reject_missing_native_storage_before_modifying_source() {
        let root = std::env::temp_dir().join(format!(
            "d2rhub-room-native-required-{}",
            uuid::Uuid::new_v4()
        ));
        write_room_tool_baseline(&root);
        let hud_path = root.join(HUD_WARNINGS_LAYOUT);
        let before = std::fs::read(&hud_path).unwrap();
        let error = install_in_game_room_tools(&root, None, &mut Vec::new()).unwrap_err();
        assert!(error.contains("游戏原版"));
        assert_eq!(std::fs::read(hud_path).unwrap(), before);
        assert!(!root
            .join(UI_LAYOUTS_DIRECTORY)
            .join("D2RHubRoomToolbarhd.json")
            .exists());
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    #[ignore = "requires D2RHUB_AUDIO_GAME_ROOT"]
    fn installs_room_tools_without_replacing_existing_hud_content() {
        let game = std::env::var("D2RHUB_AUDIO_GAME_ROOT").unwrap();
        let alias = crate::casc_path::CascStoragePath::prepare(Path::new(&game)).unwrap();
        let storage = crate::game_storage::Storage::open(alias.as_path()).unwrap();
        let root =
            std::env::temp_dir().join(format!("d2rhub-room-tools-test-{}", uuid::Uuid::new_v4()));
        write_room_tool_baseline(&root);
        let mut hud = read_local_or_casc_json(&root, None, HUD_WARNINGS_LAYOUT).unwrap();
        let custom = serde_json::json!({"type":"TimerWidget","name":"ExistingLauncher","fields":{"time":0.1,"message":"PanelManager:OpenPanel:ExistingPanel"}});
        hud["children"].as_array_mut().unwrap().push(custom.clone());
        hud["children"]
            .as_array_mut()
            .unwrap()
            .push(close_esc_arm_timer());
        write_json_layout(&root, HUD_WARNINGS_LAYOUT, &hud).unwrap();
        let mut compatibility = Vec::new();
        for _ in 0..2 {
            install_in_game_room_tools(&root, Some(&storage), &mut compatibility).unwrap();
            let hud = read_local_or_casc_json(&root, None, HUD_WARNINGS_LAYOUT).unwrap();
            let children = hud["children"].as_array().unwrap();
            assert!(children.contains(&custom));
            assert_eq!(
                layout_field_value_count(&hud, "PanelManager:ClosePanel:D2RHubQuickRecreateEscArm"),
                0
            );
            assert_eq!(
                children
                    .iter()
                    .filter(|c| c["name"] == "D2RHubRoomToolbarLauncher")
                    .count(),
                1
            );
            assert_eq!(
                find_layout_node(&hud, "D2RHubRoomToolbarLauncher").unwrap()["fields"]["message"],
                "PanelManager:ClosePanel:D2RHubRoomToolbar"
            );
            for path in PAUSE_LAYOUTS {
                let pause = read_local_or_casc_json(&root, None, path).unwrap();
                assert!(pause_keyboard_gateway_layout_is_current(&pause));
            }
            for (file, button, message) in [
                (
                    "creategamepanelhd.json",
                    "CreateGameButton",
                    "CreateGame:CreateGame",
                ),
                ("joingamepanelhd.json", "JoinButton", "JoinGame:JoinGame"),
            ] {
                let lobby =
                    read_local_or_casc_json(&root, None, &format!("{UI_LAYOUTS_DIRECTORY}/{file}"))
                        .unwrap();
                assert_eq!(
                    find_layout_node(&lobby, button).unwrap()["fields"]["onClickMessage"],
                    message
                );
            }
            assert!(root
                .join(UI_LAYOUTS_DIRECTORY)
                .join("D2RHubInGameCreateGamehd.json")
                .is_file());
            assert!(root
                .join(UI_LAYOUTS_DIRECTORY)
                .join("D2RHubInGameJoinGamehd.json")
                .is_file());
        }
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn records_a_stable_source_mod_hint() {
        assert_eq!(
            inferred_source_mod_name(Some(r"C:\Games\D2R\mods\jcy")),
            Some("jcy".to_string())
        );
        assert_eq!(
            inferred_source_mod_name(Some(r"C:\Games\D2R\mods\jcy\jcy.mpq")),
            Some("jcy".to_string())
        );
        assert_eq!(inferred_source_mod_name(None), None);
    }

    #[test]
    fn existing_output_names_receive_a_non_destructive_suffix() {
        let root =
            std::env::temp_dir().join(format!("d2rhub-audio-output-name-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(root.join("example")).unwrap();
        std::fs::create_dir_all(root.join("example-2")).unwrap();

        assert_eq!(available_mod_name(&root, "fresh"), "fresh");
        assert_eq!(available_mod_name(&root, "example"), "example-3");

        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn validates_explicit_mod_names_without_rewriting_them() {
        assert_eq!(
            requested_mod_name(Some("MyAudio-Mod_2"), AudioModBuildMode::Minimal, None).unwrap(),
            "MyAudio-Mod_2"
        );
        for invalid in ["", "bad name", "../escape", "中文名", "CON", "COM1"] {
            assert!(
                requested_mod_name(Some(invalid), AudioModBuildMode::Minimal, None).is_err(),
                "unexpectedly accepted {invalid:?}"
            );
        }
    }

    #[test]
    fn accepts_commented_json5_area_localization() {
        let root = std::env::temp_dir().join(format!(
            "d2rhub-audio-level-localization-{}",
            uuid::Uuid::new_v4()
        ));
        let path = root.join("data/local/lng/strings/levels.json");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(
            &path,
            "\u{feff}// levels with map level\n[{ Key: 'Black Marsh', enUS: 'Black Marsh', zhCN: '黑色荒地', },]",
        )
        .unwrap();

        let localization = load_area_localization(&root, None).unwrap();
        assert_eq!(
            localization.get("black marsh"),
            Some(&("黑色荒地".to_string(), "Black Marsh".to_string()))
        );
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn treats_an_empty_mod_flac_as_silence_without_restoring_game_audio() {
        let root =
            std::env::temp_dir().join(format!("d2rhub-audio-empty-flac-{}", uuid::Uuid::new_v4()));
        let source = root.join("data/hd/global/sfx/ambient/scene.flac");
        std::fs::create_dir_all(source.parent().unwrap()).unwrap();
        std::fs::write(&source, []).unwrap();

        let resolved = resolve_audio_source(
            &root,
            None,
            "ambient\\scene.flac",
            &root.join("cache"),
            "area-6",
        )
        .unwrap();
        assert!(resolved.path.is_none());
        assert!(resolved.label.contains("空文件静音占位"));

        let tagged = root.join("tagged.flac");
        write_marker_flac(
            &tagged,
            TelemetryMarker::Rune { rune_number: 6 },
            resolved.path.as_deref(),
            MarkerConfig::default(),
        )
        .unwrap();
        let (samples, sample_rate, channels, _) = decode_flac(&tagged).unwrap();
        assert!(samples.len() < sample_rate as usize * channels as usize);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn accepts_an_outer_mod_directory_with_partial_excel_overrides() {
        let root =
            std::env::temp_dir().join(format!("d2rhub-audio-layout-{}", uuid::Uuid::new_v4()));
        let outer = root.join("hongye");
        let mpq = outer.join("hongye.mpq");
        let excel = mpq.join("data/global/excel");
        std::fs::create_dir_all(&excel).unwrap();
        std::fs::write(excel.join("misc.txt"), "name\tcode\n").unwrap();

        let layout = find_source_layout(&outer).unwrap();
        assert_eq!(layout.mpq.as_deref(), Some(mpq.as_path()));
        assert_eq!(layout.excel, excel);

        std::fs::remove_dir_all(root).unwrap();
    }

    fn death_exit_request(source: &Path, output: &Path, name: &str) -> BuildAudioModRequest {
        serde_json::from_value(serde_json::json!({
            "source_directory": source,
            "output_directory": output,
            "mod_name": name,
            "include_audio_telemetry": false,
            "include_room_tools": false,
            "include_auto_exit_on_death": true,
        }))
        .unwrap()
    }

    #[test]
    fn outer_mod_and_backup_prefer_the_correct_mpq_over_loose_tables() {
        let root = std::env::temp_dir().join(format!("layout-{}", uuid::Uuid::new_v4()));
        let output = root.join("output");
        for name in [
            "Control",
            "Excel",
            "Notes",
            "Both",
            "Foo_backup_0123456789abcdef0123456789abcdef",
        ] {
            let source = root.join(name);
            let original = name.split("_backup_").next().unwrap();
            let mpq = source.join(format!("{original}.mpq"));
            let marker = "data/global/ui/custom-marker.txt";
            write_file(&mpq.join(marker), b"source").unwrap();
            write_file(
                &mpq.join("modinfo.json"),
                br#"{author:'original',savepath:'custom/'}"#,
            )
            .unwrap();
            write_file(&mpq.join(YOU_DIED_LAYOUT), b"{children:[]}").unwrap();
            match name {
                "Notes" => write_file(&source.join("levels.txt"), b"notes").unwrap(),
                "Both" => std::fs::create_dir_all(source.join("data/global/excel")).unwrap(),
                _ if name.contains("_backup_") => {
                    std::fs::create_dir_all(source.join("Other.mpq")).unwrap();
                }
                _ => {}
            }
            let report = build(death_exit_request(&source, &output, name)).unwrap();
            let staged = Path::new(&report.mpq_directory);
            assert!(report.source_mod_copied);
            assert_eq!(report.source_mod_name.as_deref(), Some(name));
            assert_eq!(std::fs::read(staged.join(marker)).unwrap(), b"source");
            assert!(!staged.join(format!("{original}.mpq")).exists());
            let info = parse_json_value(&read_utf8(&staged.join("modinfo.json")).unwrap()).unwrap();
            assert_eq!(info["author"], "original");
            assert_eq!(info["savepath"], "custom/");
        }
        let bare = root.join("tables");
        write_file(&bare.join("levels.txt"), b"table").unwrap();
        let layout = find_source_layout(&bare).unwrap();
        assert!(layout.mpq.is_none());
        assert_eq!(layout.excel, bare);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn additive_build_keeps_r26_disabled_death_exit_and_original_lineage() {
        let root = std::env::temp_dir().join(format!("origin-{}", uuid::Uuid::new_v4()));
        let source = root.join("Plain");
        write_file(
            &source.join("Plain.mpq").join(YOU_DIED_LAYOUT),
            b"{children:[]}",
        )
        .unwrap();
        let mut first = build(death_exit_request(&source, &root.join("initial"), "Demo")).unwrap();
        let first_mpq = Path::new(&first.mpq_directory);
        install_auto_exit_on_death(first_mpq, None, false, &mut Vec::new()).unwrap();
        first.recipe_version = 26;
        for (case, mode, external) in [
            ("external", AudioModBuildMode::Augment, true),
            ("game", AudioModBuildMode::Minimal, false),
            ("legacy", AudioModBuildMode::Augment, false),
        ] {
            first.build_mode = mode;
            first.source_mod_copied = mode == AudioModBuildMode::Augment;
            first.source_mod_name = external.then(|| "Plain".into());
            first.source_excel_directory = first_mpq
                .join("data/global/excel")
                .to_string_lossy()
                .into_owned();
            write_mod_manifests(Path::new(&first.mod_directory), &first).unwrap();
            let mut input = PathBuf::from(&first.mod_directory);
            for step in ["one", "two"] {
                let report = build(death_exit_request(
                    &input,
                    &root.join(case).join(step),
                    "Demo",
                ))
                .unwrap();
                assert!(auto_exit_on_death_layouts_are_current(
                    Path::new(&report.mpq_directory),
                    false
                ));
                assert_eq!(
                    report.feature_groups,
                    [auto_exit_on_death_feature_group(true)]
                );
                assert_eq!(report.source_mod_name, first.source_mod_name);
                assert_eq!(report.source_mod_copied, external);
                assert_eq!(
                    report.build_mode,
                    if external {
                        AudioModBuildMode::Augment
                    } else {
                        AudioModBuildMode::Minimal
                    }
                );
                if !external {
                    assert!(report.source_excel_directory.starts_with("CASC:"));
                }
                input = PathBuf::from(report.mod_directory);
            }
        }
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn reads_each_table_from_the_mod_or_fallback_independently() {
        let root =
            std::env::temp_dir().join(format!("d2rhub-audio-table-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&root).unwrap();
        let local = root.join("misc.txt");
        std::fs::write(&local, "mod-version").unwrap();

        let local_result = read_text_with_fallback(&local, "CASC:misc.txt".to_string(), || {
            panic!("fallback must not run when the Mod provides the table")
        })
        .unwrap();
        assert_eq!(local_result.text, "mod-version");
        assert!(local_result.from_source_mod);

        let missing = root.join("levels.txt");
        let fallback_result =
            read_text_with_fallback(&missing, "CASC:levels.txt".to_string(), || {
                Ok("game-version".to_string())
            })
            .unwrap();
        assert_eq!(fallback_result.text, "game-version");
        assert_eq!(fallback_result.source, "CASC:levels.txt");
        assert!(!fallback_result.from_source_mod);

        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn decodes_common_source_mod_table_encodings() {
        assert_eq!(
            decode_excel_text(b"\xef\xbb\xbfName\tCode\n").unwrap(),
            "Name\tCode\n"
        );

        let utf16_le = [
            0xff, 0xfe, b'N', 0, b'a', 0, b'm', 0, b'e', 0, b'\t', 0, b'C', 0, b'o', 0, b'd', 0,
            b'e', 0, b'\n', 0,
        ];
        assert_eq!(decode_excel_text(&utf16_le).unwrap(), "Name\tCode\n");

        let utf16_be_without_bom = [
            0, b'N', 0, b'a', 0, b'm', 0, b'e', 0, b'\t', 0, b'C', 0, b'o', 0, b'd', 0, b'e', 0,
            b'\n',
        ];
        assert_eq!(
            decode_excel_text(&utf16_be_without_bom).unwrap(),
            "Name\tCode\n"
        );

        let gbk = [
            0xc3, 0xfb, 0xb3, 0xc6, b'\t', 0xb4, 0xfa, 0xc2, 0xeb, b'\n', 0xb7, 0xfb, 0xce, 0xc4,
            b'\t', 0xff, b'c', b'1', b'1', b'\n',
        ];
        assert_eq!(decode_excel_text(&gbk).unwrap(), "名称\t代码\n符文\tÿc11\n");

        assert_eq!(
            decode_excel_text(b"name\tcode\n\xffc1Unique\tabc\n").unwrap(),
            "name\tcode\nÿc1Unique\tabc\n"
        );
    }

    #[test]
    fn disabled_json_is_distinct_from_valid_or_malformed_content() {
        for text in [
            "",
            " \r\n\t",
            "\u{feff}  ",
            "// disabled",
            "/* disabled */\n// intentionally blank",
        ] {
            assert!(is_disabled_json(text), "{text:?}");
        }
        for text in [
            "{}",
            "[]",
            "null",
            "// comment\n{}",
            "/* unfinished",
            "{bad",
            "\"//\"",
        ] {
            assert!(!is_disabled_json(text), "{text:?}");
        }
    }

    #[test]
    fn disabled_entity_keeps_motion_but_not_visual_dependencies() {
        let baseline = serde_json::json!({
            "type": "UnitDefinition", "name": "rune",
            "dependencies": {"models": [{"path": "old.model"}], "textures": [{"path": "old.texture"}]},
            "entities": [
                {"id": 10, "components": [
                    {"type": "UnitRootComponent", "state_machine_filename": "motion.json", "onCreateEventName": "VFX"},
                    {"type": "SkeletonDefinitionComponent", "filename": "motion.skeleton"},
                    {"type": "TransformDefinitionComponent", "position": {"x": 1}},
                    {"type": "DefinitionPreloadComponent", "filename": "old.json"},
                    {"type": "ModelDefinitionComponent", "filename": "old.model"}
                ]},
                {"id": 11, "components": [{"type": "VfxDefinitionComponent"}]}
            ]
        });
        let entity = disabled_entity_from_baseline(baseline).unwrap();
        assert_eq!(entity["entities"].as_array().unwrap().len(), 1);
        assert_eq!(
            entity["entities"][0]["components"]
                .as_array()
                .unwrap()
                .len(),
            3
        );
        assert_eq!(
            entity["entities"][0]["components"][0]["onCreateEventName"],
            ""
        );
        assert_eq!(entity["dependencies"]["models"], serde_json::json!([]));
        assert_eq!(entity["dependencies"]["textures"], serde_json::json!([]));
        assert_eq!(
            entity["dependencies"]["skeletons"][0]["path"],
            "motion.skeleton"
        );
        assert_eq!(entity["dependencies"]["json"][0]["path"], "motion.json");
        assert_eq!(entity["entities"][0]["components"][2]["position"]["x"], 1);
    }

    #[test]
    fn state_dependency_patch_preserves_custom_fields_and_supports_reduced_entities() {
        let mut entity = serde_json::json!({"name": "custom", "dependencies": {
            "models": [{"path": "custom.model"}],
            "json": [{"path": "DATA\\old.json", "custom": 7}, {"path": "keep.json"}, {"path": "data/old.json"}]
        }});
        redirect_state_machine_dependency(&mut entity, "data/old.json", "private.json").unwrap();
        assert_eq!(
            entity["dependencies"]["json"][0],
            serde_json::json!({"path": "private.json", "custom": 7})
        );
        assert_eq!(entity["dependencies"]["json"][1]["path"], "keep.json");
        assert_eq!(entity["dependencies"]["json"][2]["path"], "private.json");
        assert_eq!(entity["dependencies"]["models"][0]["path"], "custom.model");
        let mut reduced = serde_json::json!({"name": "reduced"});
        redirect_state_machine_dependency(&mut reduced, "old.json", "private.json").unwrap();
        redirect_state_machine_dependency(&mut reduced, "old.json", "private.json").unwrap();
        assert_eq!(reduced["name"], "reduced");
        assert_eq!(reduced["dependencies"]["json"].as_array().unwrap().len(), 1);
        let mut malformed = serde_json::json!({"dependencies": {"json": "invalid"}});
        assert!(redirect_state_machine_dependency(&mut malformed, "old", "new").is_err());
    }

    #[test]
    fn telemetry_reader_preserves_json5_and_does_not_hide_malformed_overrides() {
        let root = std::env::temp_dir().join(format!("d2r-disabled-json-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&root).unwrap();
        let path = root.join("asset.json");
        std::fs::write(&path, "{custom: 42, /* preserved */ entities: [],}").unwrap();
        let (document, source) =
            read_telemetry_json_asset(&root, None, "asset.json", TelemetryJsonKind::Entity)
                .unwrap();
        assert_eq!(document["custom"], 42);
        assert_eq!(source, "Mod:asset.json");
        std::fs::write(&path, "{broken").unwrap();
        assert!(
            read_telemetry_json_asset(&root, None, "asset.json", TelemetryJsonKind::Entity)
                .unwrap_err()
                .contains("解析 JSON 资源失败")
        );
        std::fs::write(&path, "\u{feff} /* disabled */").unwrap();
        assert!(
            read_telemetry_json_asset(&root, None, "asset.json", TelemetryJsonKind::Entity)
                .unwrap_err()
                .contains("空 JSON 屏蔽")
        );
        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            "\u{feff} /* disabled */"
        );
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn disabled_state_machine_keeps_transitions_and_animation_without_original_effects() {
        let mut state = serde_json::json!({
            "dependencies": {"animations": [{"path": "motion.animation"}], "particles": [{"path": "vfx.particles"}]},
            "states": [{"stateId": 1, "audioId": "old", "enterEvents": ["vfx"], "exitEvents": ["vfx"], "animationBindings": {"hth": ["motion"]}}],
            "transitions": [{"from": 1, "settings": [{"to": 2, "custom": 3}]}]
        });
        let transitions = state["transitions"].clone();
        silence_disabled_state_machine(&mut state);
        assert_eq!(state["transitions"], transitions);
        assert_eq!(state["states"][0]["animationBindings"]["hth"][0], "motion");
        assert_eq!(state["states"][0]["audioId"], "");
        assert_eq!(state["states"][0]["enterEvents"], serde_json::json!([]));
        assert_eq!(state["dependencies"]["particles"], serde_json::json!([]));
        assert_eq!(
            state["dependencies"]["animations"][0]["path"],
            "motion.animation"
        );
    }

    #[test]
    fn reduced_rune_definitions_gain_only_the_required_state_reference() {
        let root = std::env::temp_dir().join(format!("d2r-reduced-rune-{}", uuid::Uuid::new_v4()));
        write_rune_unit_definitions(&root);
        let path = root.join("data/hd/items/misc/rune/el_rune.json");
        let mut original = parse_json_value(&read_utf8(&path).unwrap()).unwrap();
        original.as_object_mut().unwrap().remove("dependencies");
        original["custom"] = serde_json::json!({"preserve": 42});
        write_file(&path, serde_json::to_vec(&original).unwrap()).unwrap();
        let shared_state =
            root.join("data/hd/items/dropped_items/dropped_items_helms_flip_ne.json");
        let before = std::fs::read(&shared_state).unwrap();
        let plans = patch_rune_unit_definitions(&root, None, &mut Vec::new()).unwrap();
        assert_eq!(plans.len(), RUNE_COUNT as usize);
        let output = parse_json_value(&read_utf8(&path).unwrap()).unwrap();
        assert_eq!(output["custom"], original["custom"]);
        assert_eq!(output["entities"][0]["id"], original["entities"][0]["id"]);
        assert_eq!(output["dependencies"]["json"].as_array().unwrap().len(), 1);
        assert_eq!(std::fs::read(&shared_state).unwrap(), before);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn disabled_motion_is_not_restored_to_a_shared_path() {
        let root =
            std::env::temp_dir().join(format!("d2r-disabled-motion-{}", uuid::Uuid::new_v4()));
        let path = root.join("data/motion.skeleton");
        write_file(&path, b"").unwrap();
        let mut document = serde_json::json!({"filename": "data/motion.skeleton"});
        let error = restore_disabled_motion_dependencies(&mut document, &root, None).unwrap_err();
        assert!(error.contains("被清空"));
        assert_eq!(std::fs::metadata(&path).unwrap().len(), 0);
        write_file(&path, b"custom motion").unwrap();
        restore_disabled_motion_dependencies(&mut document, &root, None).unwrap();
        assert_eq!(document["filename"], "data/motion.skeleton");
        assert_eq!(std::fs::read(&path).unwrap(), b"custom motion");
        std::fs::remove_dir_all(root).unwrap();
    }

    fn write_rune_unit_definitions(mpq: &Path) {
        let directory = mpq.join("data/hd/items/misc/rune");
        std::fs::create_dir_all(&directory).unwrap();
        let state_machine_path =
            mpq.join("data/hd/items/dropped_items/dropped_items_helms_flip_ne.json");
        std::fs::create_dir_all(state_machine_path.parent().unwrap()).unwrap();
        let state_machine = serde_json::json!({
            "dependencies": {
                "particles": [{ "path": "data/hd/vfx2/custom-preserved.particles" }],
                "models": [],
                "skeletons": [],
                "animations": [{ "path": "data/hd/items/dropped_items/animation/dropped_items_helms_flip_ne.animation" }],
                "textures": [],
                "physics": [],
                "json": [],
                "variantdata": [],
                "objecteffects": [],
                "other": []
            },
            "type": "AnimationStateMachine",
            "name": "dropped_items_helms_flip_ne",
            "unitType": "UNIT_OBJECT",
            "animations": [{
                "type": "AnimationItem",
                "name": "preserved_animation",
                "filename": "data/hd/items/dropped_items/animation/dropped_items_helms_flip_ne.animation"
            }],
            "states": [{
                "type": "AnimationState",
                "name": "AnimationState",
                "_name": "Flippy",
                "audioId": "",
                "stateId": 1,
                "customPreservedField": 42
            }, {
                "type": "AnimationState",
                "name": "AnimationState001",
                "_name": "Ground",
                "audioId": "",
                "stateId": 2
            }],
            "transitions": [{
                "from": 1,
                "settings": [{ "to": 2, "crossfadeSeconds": 0.2 }]
            }, {
                "from": 2,
                "settings": [{ "to": 1, "crossfadeSeconds": 0.2 }]
            }]
        });
        std::fs::write(
            state_machine_path,
            serde_json::to_vec_pretty(&state_machine).unwrap(),
        )
        .unwrap();
        for (index, name) in rune_data::RUNE_NAMES_EN.iter().enumerate() {
            let document = serde_json::json!({
                "dependencies": {
                    "json": [{
                        "path": "data/hd/items/dropped_items/dropped_items_helms_flip_ne.json"
                    }]
                },
                "type": "UnitDefinition",
                "name": format!("{}_rune", name.to_ascii_lowercase()),
                "entities": [{
                    "type": "Entity",
                    "name": "entity_root",
                    "id": 1000 + index,
                    "components": [{
                        "type": "UnitRootComponent",
                        "name": "component_root",
                        "state_machine_filename": "data/hd/items/dropped_items/dropped_items_helms_flip_ne.json"
                    }]
                }]
            });
            std::fs::write(
                directory.join(format!("{}_rune.json", name.to_ascii_lowercase())),
                serde_json::to_vec_pretty(&document).unwrap(),
            )
            .unwrap();
        }
    }

    #[test]
    #[ignore = "requires D2RHUB_AUDIO_GAME_ROOT"]
    fn adapts_disabled_assets_from_game_storage() {
        let storage =
            crate::game_storage::Storage::open(std::env::var("D2RHUB_AUDIO_GAME_ROOT").unwrap())
                .unwrap();
        let root = std::env::temp_dir().join(format!("d2r-disabled-real-{}", uuid::Uuid::new_v4()));
        let relative = "data/hd/items/misc/rune/el_rune.json";
        let baseline = read_casc_json_asset(&storage, relative).unwrap();
        let components = baseline["entities"][0]["components"].as_array().unwrap();
        let skeleton = components
            .iter()
            .find(|c| c["type"] == "SkeletonDefinitionComponent")
            .unwrap()["filename"]
            .as_str()
            .unwrap();
        let state = components
            .iter()
            .find(|c| c["type"] == "UnitRootComponent")
            .unwrap()["state_machine_filename"]
            .as_str()
            .unwrap();
        write_file(&root.join(relative), Vec::new()).unwrap();
        write_file(&root.join(skeleton), Vec::new()).unwrap();
        write_file(&root.join(state), Vec::new()).unwrap();
        let (entity, source) =
            read_telemetry_json_asset(&root, Some(&storage), relative, TelemetryJsonKind::Entity)
                .unwrap();
        assert!(source.starts_with("DisabledMod:"));
        assert_eq!(entity["dependencies"]["models"], serde_json::json!([]));
        let private_skeleton = entity["dependencies"]["skeletons"][0]["path"]
            .as_str()
            .unwrap();
        assert!(private_skeleton.starts_with("data/hd/items/audio_telemetry/motion/"));
        assert!(
            std::fs::metadata(root.join(private_skeleton))
                .unwrap()
                .len()
                > 0
        );
        assert_eq!(std::fs::metadata(root.join(skeleton)).unwrap().len(), 0);
        let (state_machine, _) = read_telemetry_json_asset(
            &root,
            Some(&storage),
            state,
            TelemetryJsonKind::StateMachine,
        )
        .unwrap();
        assert!(state_transition_exists(&state_machine, 1, 2));
        assert!(state_transition_exists(&state_machine, 2, 1));
        assert_eq!(std::fs::metadata(root.join(state)).unwrap().len(), 0);
        let plural = "data/hd/items/misc/runes/el_rune.json";
        write_file(&root.join(plural), b"\xef\xbb\xbf // disabled").unwrap();
        assert!(read_telemetry_json_asset(
            &root,
            Some(&storage),
            plural,
            TelemetryJsonKind::Entity
        )
        .is_ok());
        write_file(&root.join("data/hd/items/items.json"), Vec::new()).unwrap();
        let (mapping, _) = read_telemetry_item_mapping(
            &root,
            Some(&storage),
            &["r01".to_string()],
            &mut Vec::new(),
        )
        .unwrap();
        assert_eq!(mapping.as_array().unwrap().len(), 1);
        assert!(item_asset(&mapping, "r01").is_some());
        assert!(item_asset(&mapping, "r02").is_none());
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn generates_only_drop_sounds_and_preserves_scene_rows() {
        let sounds=TsvTable::parse("sounds","Sound\t*Index\tRedirect\tFileName\tLoop\nitem_rune_hd\t1\t\titem/rune.flac\t0\nscene_wilderness_day\t2\t\tambient/scene.flac\t1\nmusic_options\t3\t\tcommon/options.flac\t1\ndesecrated_enter\t4\tmissing_optional_target\tquest/enter.flac\t0\n").unwrap();
        let before = sounds.clone();
        let plans = (1..=RUNE_COUNT)
            .map(|rune_number| RuneStatePlan {
                rune_number,
                original_audio_id: None,
            })
            .collect::<Vec<_>>();
        let (after, definitions) = patch_sounds(sounds, &plans, &[], &mut Vec::new()).unwrap();
        assert_eq!(definitions.len(), 33);
        assert!(definitions.iter().all(|v| matches!(
            v.marker,
            TelemetryMarker::Rune { .. } | TelemetryMarker::Item { .. }
        )));
        for name in ["scene_wilderness_day", "music_options", "desecrated_enter"] {
            assert_eq!(
                before.row_by("Sound", name).unwrap(),
                after.row_by("Sound", name).unwrap()
            );
        }
        assert!(after.row_by("Sound", "audio_telemetry_a1").is_err());
        assert!(after
            .row_by("Sound", "audio_telemetry_tz_probe_hd")
            .is_err());
    }

    #[test]
    fn generated_marker_flac_self_verifies() {
        let root = std::env::temp_dir().join(format!("d2rhub-audio-v5-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&root).unwrap();
        let path = root.join("a137.flac");
        let confidence = write_marker_flac(
            &path,
            TelemetryMarker::Rune { rune_number: 33 },
            None,
            MarkerConfig::default(),
        )
        .unwrap();
        assert!(path.is_file());
        assert!(confidence > 0.7);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn cloned_item_assets_include_inventory_sprite_variants() {
        let root = std::env::temp_dir().join(format!(
            "d2rhub-audio-item-sprites-{}",
            uuid::Uuid::new_v4()
        ));
        let source = root.join("data/hd/global/ui/items/misc/jewel/jewel1.sprite");
        let lowend = root.join("data/hd/global/ui/items/misc/jewel/jewel1.lowend.sprite");
        write_file(&source, b"hd-sprite").unwrap();
        write_file(&lowend, b"lowend-sprite").unwrap();

        let copied = copy_item_ui_sprites(
            &root,
            None,
            &["jewel/jewel"],
            "audio_telemetry/items/i39_jew",
        )
        .unwrap();
        assert_eq!(copied, 2);
        assert_eq!(
            std::fs::read(
                root.join("data/hd/global/ui/items/misc/audio_telemetry/items/i39_jew1.sprite")
            )
            .unwrap(),
            b"hd-sprite"
        );
        assert_eq!(
            std::fs::read(
                root.join(
                    "data/hd/global/ui/items/misc/audio_telemetry/items/i39_jew1.lowend.sprite"
                )
            )
            .unwrap(),
            b"lowend-sprite"
        );
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn explicit_item_overrides_cannot_fall_back_to_visible_baselines() {
        let root = std::env::temp_dir().join(format!("d2r-item-override-{}", uuid::Uuid::new_v4()));
        let preferred = root.join("data/hd/items/misc/custom.json");
        write_file(
            &root.join("data/hd/items/custom.json"),
            b"{\"visible\":true}",
        )
        .unwrap();
        write_file(
            &root.join("data/hd/items/misc/baseline.json"),
            b"{\"visible\":true}",
        )
        .unwrap();
        for contents in ["{broken", "/* intentionally disabled */"] {
            write_file(&preferred, contents.as_bytes()).unwrap();
            assert!(read_item_entity_asset(&root, None, "custom").is_err());
            assert!(resolve_item_entity_asset(&root, None, "custom", Some("baseline")).is_err());
            assert_eq!(read_utf8(&preferred).unwrap(), contents);
        }
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn item_entity_resolution_falls_back_by_item_code_mapping() {
        let root = std::env::temp_dir().join(format!(
            "d2rhub-audio-item-entity-fallback-{}",
            uuid::Uuid::new_v4()
        ));
        let baseline = root.join("data/hd/items/misc/key/base_key.json");
        write_file(&baseline, br#"{"entities":[]}"#).unwrap();

        let resolved =
            resolve_item_entity_asset(&root, None, "key/custom_icon_only", Some("key/base_key"))
                .unwrap();

        assert_eq!(resolved.asset, "key/base_key");
        assert!(resolved.used_baseline_mapping);
        assert!(resolved.preferred_error.is_some());
        assert_eq!(resolved.document["entities"], serde_json::json!([]));
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn item_sprite_resolution_uses_each_candidates_available_variant() {
        let root = std::env::temp_dir().join(format!(
            "d2rhub-audio-item-sprite-fallback-{}",
            uuid::Uuid::new_v4()
        ));
        let preferred = root.join("data/hd/global/ui/items/misc/key/custom_icon_only.sprite");
        let baseline = root.join("data/hd/global/ui/items/misc/key/base_key.lowend.sprite");
        write_file(&preferred, b"custom-hd-sprite").unwrap();
        write_file(&baseline, b"baseline-lowend-sprite").unwrap();

        let copied = copy_item_ui_sprites(
            &root,
            None,
            &["key/custom_icon_only", "key/base_key"],
            "audio_telemetry/items/i43_key",
        )
        .unwrap();

        assert_eq!(copied, 2);
        let target = root.join("data/hd/global/ui/items/misc/audio_telemetry/items");
        assert_eq!(
            std::fs::read(target.join("i43_key.sprite")).unwrap(),
            b"custom-hd-sprite"
        );
        assert_eq!(
            std::fs::read(target.join("i43_key.lowend.sprite")).unwrap(),
            b"baseline-lowend-sprite"
        );
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn failed_build_removes_only_its_transaction_directory() {
        let root = std::env::temp_dir().join(format!("d2rhub-audio-fail-{}", uuid::Uuid::new_v4()));
        let source = root.join("broken.mpq");
        let excel = source.join("data/global/excel");
        let output = root.join("mods");
        std::fs::create_dir_all(&excel).unwrap();
        std::fs::write(
            excel.join("misc.txt"),
            "name\tcode\tdropsound\nEl Rune\tr01\titem_rune_hd\n",
        )
        .unwrap();
        std::fs::write(
            excel.join("sounds.txt"),
            "Sound\t*Index\tRedirect\tFileName\tIsAmbientScene\tVolume Max\nitem_rune_hd\t1\t\titem\\rune.flac\t0\t200\nscene_wilderness_day\t2\t\tambient\\scene.flac\t1\t200\n",
        )
        .unwrap();
        std::fs::write(
            excel.join("levels.txt"),
            "Name\tId\tSoundEnv\tLevelName\nAct 1 - Town\t1\t1\tRogue Encampment\nAct 1 - Wilderness 5\t6\t2\tBlack Marsh\nAct 1 - Crypt 1\t20\t2\tForgotten Tower\nAct 1 - Crypt 2\t21\t2\tTower Cellar Level 1\nAct 1 - Crypt 3\t22\t2\tTower Cellar Level 2\nAct 1 - Crypt 4\t23\t2\tTower Cellar Level 3\nAct 1 - Crypt 5\t24\t2\tTower Cellar Level 4\nAct 1 - Crypt 6\t25\t2\tTower Cellar Level 5\n",
        )
        .unwrap();
        std::fs::write(
            excel.join("soundenviron.txt"),
            "Handle\tIndex\tDay Ambience\tHD Day Ambience\tNight Ambience\tHD Night Ambience\nTown\t1\tscene_wilderness_day\tscene_wilderness_day\tscene_wilderness_day\tscene_wilderness_day\nWild\t2\tscene_wilderness_day\tscene_wilderness_day\tscene_wilderness_day\tscene_wilderness_day\n",
        )
        .unwrap();
        let error = build(BuildAudioModRequest {
            build_mode: AudioModBuildMode::Augment,
            area_coverage: AudioAreaCoverage::CountessRoute,
            tracked_categories: vec![CATEGORY_RUNES.to_string()],
            source_directory: Some(source.to_string_lossy().to_string()),
            game_directory: None,
            output_directory: Some(output.to_string_lossy().to_string()),
            mod_name: None,
            sound_environment_file: None,
            gain_db: None,
            include_audio_telemetry: true,
            include_room_tools: false,
            include_esc_next_game: false,
            include_scene_shortcuts: false,
            include_party_loot: false,
            include_jcy_inventory: false,
            nav_dir: None,
            inventory_preset: None,
            include_hostile_auto_restart: false,
            include_auto_exit_on_death: false,
        })
        .unwrap_err();
        assert!(error.contains("r02"), "{error}");
        assert!(!output.join("broken-AudioTelemetry").exists());
        assert_eq!(std::fs::read_dir(&output).unwrap().count(), 0);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn builds_a_complete_mod_with_silent_rune_heartbeats() {
        let root = std::env::temp_dir().join(format!("d2rhub-audio-mod-{}", uuid::Uuid::new_v4()));
        let source = root.join("jcy.mpq");
        let excel = source.join("data/global/excel");
        let output = root.join("mods");
        std::fs::create_dir_all(&excel).unwrap();

        let mut misc = "name\tcode\tdropsound\tusesound\n".to_string();
        for number in 1..=33 {
            misc.push_str(&format!(
                "Rune {number}\tr{number:02}\titem_rune_hd\titem_rune_hd\n"
            ));
        }
        std::fs::write(excel.join("misc.txt"), misc).unwrap();
        std::fs::write(
            excel.join("sounds.txt"),
            "Sound\t*Index\tRedirect\tFileName\tChannel\tIsAmbientScene\tIsAmbientEvent\tVolume Min\tVolume Max\tPitch Min\tPitch Max\tGroup Size\tGroup Weight\tLoop\tDefer Inst\tStop Inst\tCompound\tStream\tTracking\tIs2D\tHDOptOut\nitem_rune_hd\t10\t\titem\\rune.flac\tsfx/items_hd\t0\t0\t200\t200\t100\t100\t0\t0\t0\t0\t1\t0\t0\t0\t0\t0\nscene_wilderness_day\t11\t\tambient\\scene.flac\tsfx/ambient/scene-2d_hd\t1\t0\t200\t200\t100\t100\t0\t0\t1\t0\t0\t0\t1\t0\t1\t0\nmusic_options\t12\t\tcommon\\options.flac\tmusic_sd\t0\t0\t127\t127\t100\t100\t0\t0\t1\t1\t0\t0\t1\t0\t1\t0\ndesecrated_enter\t13\tdesecrated_enter_hd\tquest\\desecrated_enter.flac\tsfx/ambient/event-3d_sd\t0\t0\t255\t255\t100\t100\t0\t0\t0\t1\t0\t0\t1\t0\t0\t0\ndesecrated_enter_hd\t14\t\tquest\\desecrated_enter_hd.flac\tsfx/ambient/event-3d_hd\t0\t0\t255\t255\t100\t100\t0\t0\t0\t1\t0\t0\t1\t0\t0\t0\n",
        )
        .unwrap();
        std::fs::write(
            excel.join("levels.txt"),
            "Name\tId\tSoundEnv\tLevelName\nNull\t0\t0\tNull\nAct 1 - Town\t1\t1\tRogue Encampment\nAct 1 - Wilderness 5\t6\t2\tBlack Marsh\nAct 1 - Crypt 1\t20\t2\tForgotten Tower\nAct 1 - Crypt 2\t21\t2\tTower Cellar Level 1\nAct 1 - Crypt 3\t22\t2\tTower Cellar Level 2\nAct 1 - Crypt 4\t23\t2\tTower Cellar Level 3\nAct 1 - Crypt 5\t24\t2\tTower Cellar Level 4\nAct 1 - Crypt 6\t25\t2\tTower Cellar Level 5\nAct 3 - Travincal\t83\t2\tTravincal\nAct 4 - Diablo\t108\t2\tThe Chaos Sanctuary\n",
        )
        .unwrap();
        std::fs::write(
            excel.join("soundenviron.txt"),
            "Handle\tIndex\tDay Ambience\tHD Day Ambience\tNight Ambience\tHD Night Ambience\nTown\t1\tscene_wilderness_day\tscene_wilderness_day\tscene_wilderness_day\tscene_wilderness_day\nWild\t2\tscene_wilderness_day\tscene_wilderness_day\tscene_wilderness_day\tscene_wilderness_day\n",
        )
        .unwrap();
        write_rune_unit_definitions(&source);
        std::fs::write(
            source.join("data/hd/items/misc/rune/el_rune.json"),
            r#"{
                // Some existing Mods use the JSON5 syntax accepted by the game tools.
                dependencies: {
                    json: [{ path: 'data/hd/items/dropped_items/dropped_items_helms_flip_ne.json' }],
                },
                type: 'UnitDefinition',
                name: 'el_rune',
                entities: [{
                    type: 'Entity',
                    name: 'entity_root',
                    id: 1000,
                    components: [{
                        type: 'UnitRootComponent',
                        name: 'component_root',
                        state_machine_filename: 'data/hd/items/dropped_items/dropped_items_helms_flip_ne.json',
                    }],
                }],
            }"#,
        )
        .unwrap();
        let samples = (0..24_000)
            .map(|index| {
                ((std::f32::consts::TAU * 880.0 * index as f32 / 48_000.0).sin() * 4_000.0) as i32
            })
            .collect::<Vec<_>>();
        write_file(
            &source.join(TRAVINCAL_PRESET),
            r#"{"entities":[{"name":"temple","components":[{"type":"AudioEnvironmentOverrideComponent","overrideEnvironment":"ESOUNDENVIRON_KURAST_INDOOR_TEMPLE"},{"type":"TransformDefinitionComponent"}]}]}"#,
        )
        .unwrap();
        for name in ["frontendact2", "lobby"] {
            let frontend = source.join(format!("data/hd/env/preset/ui/{name}.json"));
            std::fs::create_dir_all(frontend.parent().unwrap()).unwrap();
            std::fs::write(
                frontend,
                if name == "frontendact2" { "" } else { r#"{"type":"Preset","entities":[{"type":"Entity","name":"OriginalBackground","id":42,"components":[]}],"dependencies":{}}"# },
            )
            .unwrap();
        }
        for source_audio in [
            source.join("data/hd/global/sfx/ambient/scene.flac"),
            source.join("data/hd/global/sfx/quest/desecrated_enter_hd.flac"),
            source.join("data/hd/global/music/common/options_hd.flac"),
            source.join("data/global/music/common/options.flac"),
        ] {
            std::fs::create_dir_all(source_audio.parent().unwrap()).unwrap();
            encode_flac(&source_audio, &samples, 48_000, 1, 16).unwrap();
        }
        std::fs::write(
            source.join("modinfo.json"),
            "{ name: 'Original Mod', author: 'Preserved Author', savepath: '../', }",
        )
        .unwrap();

        let drops_only = build(BuildAudioModRequest {
            build_mode: AudioModBuildMode::Augment,
            area_coverage: AudioAreaCoverage::None,
            tracked_categories: vec![CATEGORY_RUNES.to_string()],
            source_directory: Some(source.to_string_lossy().to_string()),
            game_directory: None,
            output_directory: Some(output.to_string_lossy().to_string()),
            mod_name: Some("Drops-Only-Test".to_string()),
            sound_environment_file: None,
            gain_db: Some(-26.0),
            include_audio_telemetry: true,
            include_room_tools: false,
            include_esc_next_game: false,
            include_scene_shortcuts: false,
            include_party_loot: false,
            include_jcy_inventory: false,
            nav_dir: None,
            inventory_preset: None,
            include_hostile_auto_restart: false,
            include_auto_exit_on_death: false,
        })
        .unwrap();
        assert!(drops_only.area_assets.is_empty());
        assert_eq!(drops_only.rune_assets.len(), 33);
        assert!(drops_only
            .feature_groups
            .iter()
            .any(|g| g.fingerprint.contains("areas=none")));
        let dropped_levels = std::fs::read_to_string(
            output.join("Drops-Only-Test/Drops-Only-Test.mpq/data/global/excel/levels.txt"),
        )
        .unwrap();
        assert!(!dropped_levels.contains("audio_telemetry"));
        let mut request =
            death_exit_request(Path::new(&drops_only.mod_directory), &output, "Rejected");
        request.area_coverage = AudioAreaCoverage::None;
        request.include_audio_telemetry = true;
        request.gain_db = Some(-26.0);
        let first_rune = Path::new(&drops_only.mpq_directory)
            .join("data/hd/global/sfx/audio_telemetry/runes/r01.flac");
        let intact = std::fs::read(&first_rune).unwrap();
        for categories in [vec!["gems".into()], vec![]] {
            request.tracked_categories = categories;
            assert!(build(request.clone()).unwrap_err().contains("追踪类别"));
            assert!(!output.join("Rejected").exists());
            assert_eq!(std::fs::read(&first_rune).unwrap(), intact);
        }
        request.tracked_categories = vec![CATEGORY_RUNES.to_string()];
        let mut legacy = drops_only.clone();
        legacy.rune_assets[0].sha256 = None;
        assert!(drops_only.rune_assets[0].sha256.is_some());
        for manifest in [&drops_only, &legacy] {
            write_mod_manifests(Path::new(&manifest.mod_directory), manifest).unwrap();
            verify_generated_audio(Path::new(&manifest.mpq_directory), &manifest.rune_assets[0])
                .unwrap();
            for invalid in [&intact[..0], &intact[..intact.len() / 2]] {
                std::fs::write(&first_rune, invalid).unwrap();
                for explicit in [true, false] {
                    request.include_audio_telemetry = explicit;
                    let error = build(request.clone()).unwrap_err();
                    assert!(
                        error.contains("r01.flac") && error.contains("重做"),
                        "{error}"
                    );
                    assert!(!output.join("Rejected").exists());
                }
            }
            std::fs::write(&first_rune, &intact).unwrap();
        }
        let report = build(BuildAudioModRequest {
            build_mode: AudioModBuildMode::Augment,
            area_coverage: AudioAreaCoverage::CountessRoute,
            tracked_categories: vec![CATEGORY_RUNES.to_string()],
            source_directory: Some(source.to_string_lossy().to_string()),
            game_directory: None,
            output_directory: Some(output.to_string_lossy().to_string()),
            mod_name: Some("Countess-Audio-Test".to_string()),
            sound_environment_file: None,
            gain_db: Some(-26.0),
            include_audio_telemetry: true,
            include_room_tools: false,
            include_esc_next_game: false,
            include_scene_shortcuts: false,
            include_party_loot: false,
            include_jcy_inventory: false,
            nav_dir: None,
            inventory_preset: None,
            include_hostile_auto_restart: false,
            include_auto_exit_on_death: false,
        })
        .unwrap();
        assert_eq!(report.rune_assets.len(), 33);
        for area_id in [83, 108] {
            assert!(report
                .area_assets
                .iter()
                .any(|asset| asset.marker == TelemetryMarker::Area { area_id }));
        }
        assert!(report.terror_assets.is_empty());
        assert!(report
            .terror_assets
            .iter()
            .all(|asset| asset.confidence > 0.7));
        assert!(!report.frontend_assets.is_empty());
        assert_eq!(
            report
                .rune_assets
                .iter()
                .filter(|asset| asset.preserved_source_audio)
                .count(),
            0
        );
        assert_eq!(report.mod_name, "Countess-Audio-Test");
        assert_eq!(report.launch_arguments, "-mod Countess-Audio-Test -txt");
        assert_eq!(report.recipe_version, AUDIO_MOD_RECIPE_VERSION);
        assert!(report
            .feature_groups
            .iter()
            .any(|group| group.id == AUDIO_TELEMETRY_FEATURE_ID));
        assert!(!report
            .feature_groups
            .iter()
            .any(|group| group.id == IN_GAME_ROOM_TOOLS_FEATURE_ID));
        let output_modinfo = serde_json::from_str::<serde_json::Value>(
            &read_utf8(&output.join("Countess-Audio-Test/Countess-Audio-Test.mpq/modinfo.json"))
                .unwrap(),
        )
        .unwrap();
        assert_eq!(output_modinfo["author"], "Preserved Author");
        assert_eq!(output_modinfo["name"], "Countess-Audio-Test");
        assert!(!report
            .capabilities
            .iter()
            .any(|value| value == TERROR_IMMEDIATE_ENTRY_CAPABILITY));
        assert_eq!(report.source_mod_name.as_deref(), Some("jcy"));
        let output_mpq = output
            .join("Countess-Audio-Test")
            .join("Countess-Audio-Test.mpq");
        let preset =
            parse_json_value(&read_utf8(&output_mpq.join(TRAVINCAL_PRESET)).unwrap()).unwrap();
        assert_eq!(
            preset["entities"][0],
            serde_json::json!({
                "name": "temple", "components": [{"type":"TransformDefinitionComponent"}]
            })
        );
        for name in ["frontendact2", "lobby"] {
            let preset = parse_json_value(
                &read_utf8(&output_mpq.join(format!("data/hd/env/preset/ui/{name}.json"))).unwrap(),
            )
            .unwrap();
            let entities = preset["entities"].as_array().unwrap();
            assert_eq!(
                entities
                    .iter()
                    .any(|entity| entity["name"] == "OriginalBackground"),
                name == "lobby"
            );
            assert_eq!(
                entities
                    .iter()
                    .filter(|entity| entity["name"] == "D2RHubFrontendAudio")
                    .count(),
                1
            );
        }
        let generated_sounds = TsvTable::parse(
            "sounds",
            &read_utf8(&output_mpq.join("data/global/excel/sounds.txt")).unwrap(),
        )
        .unwrap();
        let frontend_sound = generated_sounds
            .row_by("Sound", "d2rhub_frontend_state")
            .unwrap();
        for (field, expected) in [
            ("Defer Inst", "0"),
            ("Channel", "sfx/ambient/scene-2d_hd"),
            ("Loop", "1"),
            ("Is2D", "1"),
        ] {
            assert_eq!(
                frontend_sound[generated_sounds.column(field).unwrap()],
                expected
            );
        }
        assert!(output_mpq
            .join("data/global/excel/soundenviron.txt")
            .is_file());
        assert!(output_mpq
            .join("data/hd/global/sfx/audio_telemetry/runes/r01.flac")
            .is_file());
        assert!(!output_mpq
            .join("data/hd/global/sfx/audio_telemetry/areas/a6.flac")
            .is_file());
        let misc_output = TsvTable::parse(
            "misc",
            &read_utf8(&output_mpq.join("data/global/excel/misc.txt")).unwrap(),
        )
        .unwrap();
        assert_eq!(
            misc_output.get(&misc_output.rows[0], "dropsound"),
            Some("item_rune_hd")
        );
        assert_eq!(
            misc_output.get(&misc_output.rows[0], "usesound"),
            Some("item_rune_hd")
        );
        let el_document: serde_json::Value = serde_json::from_str(
            &read_utf8(&output_mpq.join("data/hd/items/misc/rune/el_rune.json")).unwrap(),
        )
        .unwrap();
        let unit_root = el_document["entities"][0]["components"]
            .as_array()
            .unwrap()
            .iter()
            .find(|component| component["type"] == "UnitRootComponent")
            .unwrap();
        assert_eq!(
            unit_root["state_machine_filename"],
            "data/hd/items/audio_telemetry/runes/r01_ground_heartbeat.json"
        );
        let heartbeat: serde_json::Value = serde_json::from_str(
            &read_utf8(
                &output_mpq.join("data/hd/items/audio_telemetry/runes/r01_ground_heartbeat.json"),
            )
            .unwrap(),
        )
        .unwrap();
        assert_eq!(heartbeat["states"][0]["audioId"], "audio_telemetry_r01");
        assert_eq!(heartbeat["states"][1]["audioId"], "");
        assert_eq!(heartbeat["transitions"].as_array().unwrap().len(), 2);
        assert_eq!(heartbeat["states"][0]["customPreservedField"], 42);
        assert_eq!(
            heartbeat["dependencies"]["particles"][0]["path"],
            "data/hd/vfx2/custom-preserved.particles"
        );
        assert!(output_mpq
            .join("data/hd/global/sfx/audio_telemetry/frontend/state.flac")
            .is_file());
        assert!(Path::new(&report.mod_directory)
            .join(AREA_CATALOG_FILE_NAME)
            .is_file());
        let original_rune_audio =
            std::fs::read(output_mpq.join("data/hd/global/sfx/audio_telemetry/runes/r01.flac"))
                .unwrap();
        let reuse_output = root.join("reused-mods");
        let reused = build(BuildAudioModRequest {
            build_mode: AudioModBuildMode::Augment,
            area_coverage: AudioAreaCoverage::CountessRoute,
            tracked_categories: vec![CATEGORY_RUNES.to_string()],
            source_directory: Some(report.mod_directory.clone()),
            game_directory: None,
            output_directory: Some(reuse_output.to_string_lossy().into_owned()),
            mod_name: Some("Countess-Audio-Reused".to_string()),
            sound_environment_file: None,
            gain_db: Some(-26.0),
            include_audio_telemetry: true,
            include_room_tools: false,
            include_esc_next_game: false,
            include_scene_shortcuts: false,
            include_party_loot: false,
            include_jcy_inventory: false,
            nav_dir: None,
            inventory_preset: None,
            include_hostile_auto_restart: false,
            include_auto_exit_on_death: false,
        })
        .unwrap();
        assert!(reused
            .feature_groups
            .iter()
            .any(|group| { group.id == AUDIO_TELEMETRY_FEATURE_ID && group.reused_from_source }));
        assert_eq!(
            std::fs::read(
                reuse_output.join(
                    "Countess-Audio-Reused/Countess-Audio-Reused.mpq/data/hd/global/sfx/audio_telemetry/runes/r01.flac",
                ),
            )
            .unwrap(),
            original_rune_audio
        );
        let mut old = report.clone();
        let group = old
            .feature_groups
            .iter_mut()
            .find(|g| g.id == AUDIO_TELEMETRY_FEATURE_ID)
            .unwrap();
        group.recipe_version = 9;
        group.fingerprint = group.fingerprint.replacen("audio-v10;", "audio-v9;", 1);
        write_mod_manifests(Path::new(&old.mod_directory), &old).unwrap();
        write_file(&output_mpq.join(YOU_DIED_LAYOUT), br#"{type:'YouDiedModal',name:'YouDiedModal',children:[{type:'TextBoxWidget',name:'MainText',fields:{}}]}"#).unwrap();
        let preserved = build(BuildAudioModRequest {
            build_mode: AudioModBuildMode::Augment,
            source_directory: Some(old.mod_directory.clone()),
            game_directory: None,
            area_coverage: AudioAreaCoverage::CountessRoute,
            tracked_categories: default_tracked_categories(),
            output_directory: Some(reuse_output.to_string_lossy().into_owned()),
            mod_name: Some("Audio9AndDeathExit".to_string()),
            sound_environment_file: None,
            gain_db: None,
            include_audio_telemetry: false,
            include_room_tools: false,
            include_esc_next_game: false,
            include_scene_shortcuts: false,
            include_party_loot: false,
            include_jcy_inventory: false,
            nav_dir: None,
            inventory_preset: None,
            include_hostile_auto_restart: false,
            include_auto_exit_on_death: true,
        })
        .unwrap();
        assert!(preserved
            .feature_groups
            .iter()
            .any(|g| g.id == AUDIO_TELEMETRY_FEATURE_ID
                && g.recipe_version == 9
                && g.reused_from_source));
        assert!(preserved
            .feature_groups
            .iter()
            .any(|g| g.id == AUTO_EXIT_ON_DEATH_FEATURE_ID));
        for name in [AREA_CATALOG_FILE_NAME, ITEM_CATALOG_FILE_NAME] {
            assert_eq!(
                std::fs::read(Path::new(&old.mod_directory).join(name)).unwrap(),
                std::fs::read(Path::new(&preserved.mod_directory).join(name)).unwrap()
            );
        }
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    #[ignore = "requires D2RHUB_AUDIO_REAL_MOD_SOURCE"]
    fn builds_real_source_mod_from_environment() {
        let source = std::env::var("D2RHUB_AUDIO_REAL_MOD_SOURCE").unwrap();
        let temporary_root =
            std::env::temp_dir().join(format!("d2rhub-audio-real-{}", uuid::Uuid::new_v4()));
        let output = std::env::var("D2RHUB_AUDIO_REAL_OUTPUT")
            .map(PathBuf::from)
            .unwrap_or_else(|_| temporary_root.join("mods"));
        let report = build(BuildAudioModRequest {
            build_mode: AudioModBuildMode::Augment,
            area_coverage: AudioAreaCoverage::CountessRoute,
            tracked_categories: default_tracked_categories(),
            source_directory: Some(source),
            game_directory: std::env::var("D2RHUB_AUDIO_GAME_ROOT").ok(),
            output_directory: Some(output.to_string_lossy().to_string()),
            mod_name: None,
            sound_environment_file: std::env::var("D2RHUB_AUDIO_REAL_SOUND_ENVIRON").ok(),
            gain_db: Some(-30.0),
            include_audio_telemetry: true,
            include_room_tools: true,
            include_esc_next_game: true,
            include_scene_shortcuts: false,
            include_party_loot: false,
            include_jcy_inventory: false,
            nav_dir: None,
            inventory_preset: None,
            include_hostile_auto_restart: false,
            include_auto_exit_on_death: false,
        })
        .unwrap();
        assert_eq!(report.rune_assets.len(), RUNE_COUNT as usize);
        assert_eq!(report.item_assets.len(), 50);
        assert!(!report.area_assets.is_empty());
        assert!(report
            .rune_assets
            .iter()
            .all(|asset| asset.confidence > 0.7));
        assert!(report
            .area_assets
            .iter()
            .all(|asset| asset.confidence > 0.7));
        if std::env::var_os("D2RHUB_AUDIO_REAL_OUTPUT").is_some() {
            assert!(report
                .area_assets
                .iter()
                .all(|asset| asset.preserved_source_audio));
        }
        if std::env::var_os("D2RHUB_AUDIO_REAL_OUTPUT").is_none() {
            std::fs::remove_dir_all(temporary_root).unwrap();
        }
    }

    #[test]
    #[ignore = "requires D2RHUB_AUDIO_GAME_ROOT"]
    fn builds_minimal_mod_from_game_storage() {
        let game_root = std::env::var("D2RHUB_AUDIO_GAME_ROOT").unwrap();
        let temporary_root =
            std::env::temp_dir().join(format!("d2rhub-audio-minimal-{}", uuid::Uuid::new_v4()));
        let output = temporary_root.join("mods");
        let report = build(BuildAudioModRequest {
            build_mode: AudioModBuildMode::Minimal,
            area_coverage: AudioAreaCoverage::CountessRoute,
            tracked_categories: default_tracked_categories(),
            source_directory: None,
            game_directory: Some(game_root),
            output_directory: Some(output.to_string_lossy().to_string()),
            mod_name: None,
            sound_environment_file: None,
            gain_db: Some(-30.0),
            include_audio_telemetry: true,
            include_room_tools: true,
            include_esc_next_game: true,
            include_scene_shortcuts: false,
            include_party_loot: false,
            include_jcy_inventory: false,
            nav_dir: None,
            inventory_preset: None,
            include_hostile_auto_restart: false,
            include_auto_exit_on_death: false,
        })
        .unwrap();
        assert_eq!(report.build_mode, AudioModBuildMode::Minimal);
        assert!(!report.source_mod_copied);
        assert_eq!(report.rune_assets.len(), RUNE_COUNT as usize);
        assert_eq!(report.item_assets.len(), 50);
        assert!(!report.area_assets.is_empty());
        assert!(!report.frontend_assets.is_empty());
        assert!(report
            .frontend_assets
            .iter()
            .all(|asset| asset.confidence > 0.7));
        std::fs::remove_dir_all(temporary_root).unwrap();
    }

    #[test]
    #[ignore = "requires D2RHUB_AUDIO_GAME_ROOT"]
    fn validates_ocr_area_catalog_from_storage() {
        let game_root = std::env::var("D2RHUB_AUDIO_GAME_ROOT").unwrap();
        let storage = crate::game_storage::Storage::open(&game_root).unwrap();
        let levels = TsvTable::parse(
            "levels.txt",
            &read_casc_utf8(&storage, "data/global/excel/levels.txt").unwrap(),
        )
        .unwrap();
        let _sounds = TsvTable::parse(
            "sounds.txt",
            &read_casc_utf8(&storage, "data/global/excel/sounds.txt").unwrap(),
        )
        .unwrap();
        let _environments = TsvTable::parse(
            "soundenviron.txt",
            &read_casc_utf8(&storage, "data/global/excel/soundenviron.txt").unwrap(),
        )
        .unwrap();
        let missing_mod =
            std::env::temp_dir().join(format!("d2rhub-audio-no-mod-{}", uuid::Uuid::new_v4()));
        let localization = load_area_localization(&missing_mod, Some(&storage)).unwrap();
        let areas = collect_areas_localized(&levels, &localization).unwrap();
        assert_eq!(areas.len(), 137);
        assert_eq!(
            areas
                .iter()
                .find(|area| area.area_id == 104)
                .unwrap()
                .scene_name,
            "外域荒原"
        );
    }
}
