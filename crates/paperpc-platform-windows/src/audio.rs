//! Reprodução de áudio de vídeos com o MediaPlayer WinRT do Windows.

use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use windows::core::HSTRING;
use windows::Media::Core::MediaSource;
use windows::Media::Playback::MediaPlayer;
use windows::Storage::StorageFile;

/// Controlo partilhado com a thread da UI/bandeja: mudo e volume em tempo real.
#[derive(Debug, Default)]
pub struct AudioControl {
    muted: AtomicBool,
    volume: AtomicBool,
}

impl AudioControl {
    pub fn new(volume_percent: u8, muted: bool) -> Self {
        let control = Self::default();
        control.set_volume(volume_percent);
        control.set_muted(muted);
        control
    }

    pub fn is_muted(&self) -> bool {
        self.muted.load(Ordering::Acquire)
    }

    pub fn set_muted(&self, muted: bool) {
        self.muted.store(muted, Ordering::Release);
    }

    pub fn toggle_muted(&self) -> bool {
        let previous = self.is_muted();
        self.set_muted(!previous);
        !previous
    }

    pub fn volume(&self) -> u8 {
        u8::from(self.volume.load(Ordering::Acquire))
    }

    pub fn set_volume(&self, volume_percent: u8) {
        self.volume
            .store(volume_percent.min(100) > 0, Ordering::Release);
    }
}

pub struct VideoAudio {
    player: MediaPlayer,
    control: Arc<AudioControl>,
    paused: bool,
}

// O player só é usado a partir da thread do worker de wallpaper. O controlo
// partilhado usa apenas atómicos e pode ser usado pela thread da UI/bandeja.
unsafe impl Send for VideoAudio {}

impl VideoAudio {
    pub fn start(
        path: &Path,
        volume_percent: u8,
        enabled: bool,
        control: Arc<AudioControl>,
    ) -> Result<Option<Self>, String> {
        if !enabled {
            return Ok(None);
        }
        unsafe {
            let _ = windows::Win32::System::WinRT::RoInitialize(
                windows::Win32::System::WinRT::RO_INIT_MULTITHREADED,
            );
        }
        let text = path
            .to_str()
            .ok_or_else(|| "caminho de vídeo não é UTF-8 válido".to_owned())?;
        let file = StorageFile::GetFileFromPathAsync(&HSTRING::from(text))
            .map_err(|error| format!("abrir vídeo para áudio falhou: {error}"))?
            .get()
            .map_err(|error| format!("obter ficheiro de vídeo falhou: {error}"))?;
        let source = MediaSource::CreateFromStorageFile(&file)
            .map_err(|error| format!("MediaSource falhou: {error}"))?;
        let player =
            MediaPlayer::new().map_err(|error| format!("MediaPlayer indisponível: {error}"))?;
        player
            .SetAutoPlay(false)
            .map_err(|error| format!("SetAutoPlay falhou: {error}"))?;
        player
            .SetIsLoopingEnabled(true)
            .map_err(|error| format!("SetIsLoopingEnabled falhou: {error}"))?;
        player
            .SetVolume(f64::from(volume_percent.min(100)) / 100.0)
            .map_err(|error| format!("SetVolume falhou: {error}"))?;
        player
            .SetIsMuted(control.is_muted())
            .map_err(|error| format!("SetIsMuted falhou: {error}"))?;
        player
            .SetSource(&source)
            .map_err(|error| format!("SetSource falhou: {error}"))?;
        player
            .Play()
            .map_err(|error| format!("Play falhou: {error}"))?;
        Ok(Some(Self {
            player,
            control,
            paused: false,
        }))
    }

    /// Aplica mudo/volume e pausa vindos da thread da UI/bandeja.
    pub fn apply_state(&mut self, paused: bool) {
        let muted = self.control.is_muted();
        let _ = self.player.SetIsMuted(muted || paused);
        if self.paused != paused {
            self.paused = paused;
        }
    }

    pub fn set_paused(&self, paused: bool) {
        if paused {
            let _ = self.player.Pause();
        } else {
            let _ = self.player.Play();
        }
    }

    pub fn set_volume(&self, volume_percent: u8) {
        let _ = self
            .player
            .SetVolume(f64::from(volume_percent.min(100)) / 100.0);
    }
}

impl Drop for VideoAudio {
    fn drop(&mut self) {
        let _ = self.player.Pause();
        let _ = self.player.Close();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn disabled_audio_does_not_create_player() {
        let control = Arc::new(AudioControl::new(50, false));
        let result = VideoAudio::start(Path::new("missing.mp4"), 50, false, control).unwrap();
        assert!(result.is_none());
    }

    #[test]
    fn audio_control_toggles_mute_without_losing_volume_level() {
        let control = AudioControl::new(65, false);
        assert!(!control.is_muted());
        assert!(control.toggle_muted());
        assert!(control.is_muted());
        assert!(!control.toggle_muted());
        assert!(!control.is_muted());
        control.set_volume(80);
        assert!(!control.is_muted());
    }
}
