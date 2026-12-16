//! Reprodução de áudio de vídeos MP4 com o MediaPlayer WinRT do Windows.

use std::path::Path;

use windows::core::HSTRING;
use windows::Media::Core::MediaSource;
use windows::Media::Playback::MediaPlayer;
use windows::Storage::StorageFile;

pub struct VideoAudio {
    player: MediaPlayer,
}

// O player só é usado a partir da thread do worker de wallpaper.
unsafe impl Send for VideoAudio {}

impl VideoAudio {
    pub fn start(path: &Path, volume_percent: u8, enabled: bool) -> Result<Option<Self>, String> {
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
            .SetIsMuted(false)
            .map_err(|error| format!("SetIsMuted falhou: {error}"))?;
        player
            .SetSource(&source)
            .map_err(|error| format!("SetSource falhou: {error}"))?;
        player
            .Play()
            .map_err(|error| format!("Play falhou: {error}"))?;
        Ok(Some(Self { player }))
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
        let result = VideoAudio::start(Path::new("missing.mp4"), 50, false).unwrap();
        assert!(result.is_none());
    }
}
