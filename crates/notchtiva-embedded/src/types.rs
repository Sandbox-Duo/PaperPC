use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct MediaInfo {
    pub has_session: bool,
    pub app_name: String,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub is_playing: bool,
    pub can_seek: bool,
    pub position_sec: f64,
    pub duration_sec: f64,
    pub artwork_data_url: Option<String>,
    pub artwork_key: String,
    pub source: String,
}

impl MediaInfo {
    pub fn clone_for_client(&self, known_artwork_key: Option<&str>) -> Self {
        let skip_art =
            !self.artwork_key.is_empty() && known_artwork_key == Some(self.artwork_key.as_str());
        Self {
            has_session: self.has_session,
            app_name: self.app_name.clone(),
            title: self.title.clone(),
            artist: self.artist.clone(),
            album: self.album.clone(),
            is_playing: self.is_playing,
            can_seek: self.can_seek,
            position_sec: self.position_sec,
            duration_sec: self.duration_sec,
            artwork_data_url: if skip_art {
                None
            } else {
                self.artwork_data_url.clone()
            },
            artwork_key: self.artwork_key.clone(),
            source: self.source.clone(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::MediaInfo;

    #[test]
    fn clone_for_client_omits_duplicate_artwork_when_key_matches() {
        let info = MediaInfo {
            has_session: true,
            app_name: "Spotify".into(),
            title: "Song".into(),
            artist: "Artist".into(),
            album: "Album".into(),
            is_playing: true,
            can_seek: true,
            position_sec: 12.0,
            duration_sec: 180.0,
            artwork_data_url: Some("data:image/png;base64,AAAA".into()),
            artwork_key: "spotify|Song|Artist|Album".into(),
            source: "Windows SMTC".into(),
        };
        let hit = info.clone_for_client(Some("spotify|Song|Artist|Album"));
        assert!(hit.artwork_data_url.is_none());
        assert_eq!(hit.artwork_key, "spotify|Song|Artist|Album");

        let miss = info.clone_for_client(Some("spotify|Other|Artist|Album"));
        assert_eq!(
            miss.artwork_data_url.as_deref(),
            Some("data:image/png;base64,AAAA")
        );
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct AudioState {
    pub master_volume: f32,
    pub master_muted: bool,
    pub mic_muted: bool,
    pub mic_active: bool,
    pub mic_app_name: Option<String>,
    pub mic_supported: bool,
    /// Audiosrv/AudioEndpointBuilder em execução (consulta independente de WASAPI).
    pub audio_service_running: bool,
    pub audio_service_name: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct ControlsCapabilities {
    pub brightness: bool,
    pub wifi: bool,
    pub bluetooth: bool,
    pub color_picker: bool,
    pub snip: bool,
    pub keep_awake: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct ControlsState {
    pub volume: f32,
    pub muted: bool,
    pub brightness: Option<u8>,
    pub wifi_enabled: Option<bool>,
    pub bluetooth_enabled: Option<bool>,
    pub keep_awake: bool,
    pub power_mode: String,
    pub capabilities: ControlsCapabilities,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct SystemStats {
    pub cpu_percent: f32,
    pub ram_used_gb: f32,
    pub ram_total_gb: f32,
    pub ram_percent: f32,
    pub cpu_temp_c: Option<f32>,
    pub gpu_percent: Option<f32>,
    pub gpu_temp_c: Option<f32>,
    pub battery_percent: Option<u8>,
    pub battery_charging: Option<bool>,
    pub uptime_sec: u64,
    pub os_label: String,
    pub display_server: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ClipboardEntry {
    pub id: String,
    pub kind: String,
    pub preview: String,
    pub content: String,
    pub image_data_url: Option<String>,
    pub created_at_ms: u64,
    pub pinned: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ShelfFile {
    pub id: String,
    pub name: String,
    pub path: String,
    pub size_bytes: u64,
    pub mime: String,
    pub added_at_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentStatus {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub icon_key: Option<String>,
    pub status: String,
    pub detail: String,
    pub pid: Option<u32>,
    pub updated_at_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IslandHitbox {
    pub left: f64,
    pub top: f64,
    pub width: f64,
    pub height: f64,
    pub expanded: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct LanShareState {
    pub running: bool,
    pub shelf_url: Option<String>,
    pub deck_url: Option<String>,
    pub token: String,
    pub shelf_qr_svg: Option<String>,
    pub deck_qr_svg: Option<String>,
    pub paired_device: Option<String>,
    pub pending_device: Option<String>,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CursorSnapshot {
    pub inside: bool,
    pub rel_x: f64,
    pub rel_y: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GazeSnapshot {
    pub dx: f64,
    pub dy: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct BackdropFrame {
    pub supported: bool,
    pub width: u32,
    pub height: u32,
    pub avg_luma: f32,
    pub rgba_base64: String,
    pub hash: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct ScreenBounds {
    pub width: i32,
    pub height: i32,
    pub max_vertical_offset: i32,
}
