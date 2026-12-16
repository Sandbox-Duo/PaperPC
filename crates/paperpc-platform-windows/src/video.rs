//! Descodificação de vídeo MP4 com o Windows Media Foundation (Source Reader).
//!
//! Usa apenas as APIs documentadas do sistema; não injeta codecs nem processos
//! externos. Cada worker de wallpaper cria o seu próprio `Mp4Decoder` na
//! própria thread.

use std::path::{Path, PathBuf};

use paperpc_renderer::image::RgbaImage;
use windows::core::{GUID, PCWSTR, PROPVARIANT};
use windows::Win32::Media::MediaFoundation::{
    IMFAttributes, IMFMediaBuffer, IMFSourceReader, MFCreateAttributes, MFCreateMediaType,
    MFCreateSourceReaderFromURL, MFMediaType_Video, MFStartup, MFVideoFormat_AV1,
    MFVideoFormat_H264, MFVideoFormat_HEVC, MFVideoFormat_MP4V, MFVideoFormat_RGB32,
    MFVideoFormat_VP90, MFVideoFormat_WMV3, MFSTARTUP_LITE, MF_MT_DEFAULT_STRIDE, MF_MT_FRAME_RATE,
    MF_MT_FRAME_SIZE, MF_MT_MAJOR_TYPE, MF_MT_SUBTYPE, MF_PD_DURATION,
    MF_SOURCE_READERF_ENDOFSTREAM, MF_SOURCE_READER_ENABLE_VIDEO_PROCESSING,
    MF_SOURCE_READER_FIRST_VIDEO_STREAM, MF_SOURCE_READER_MEDIASOURCE, MF_VERSION,
};

#[derive(Debug, Clone, PartialEq)]
pub struct VideoMetadata {
    pub width: u32,
    pub height: u32,
    pub duration_ms: Option<u64>,
    pub source_fps: Option<f64>,
    pub codec: Option<String>,
}

/// Lê dimensões/duração/fps/códec de um vídeo suportado pelo Media Foundation.
pub fn probe_video(path: &Path) -> Result<VideoMetadata, String> {
    let path_text = path
        .to_str()
        .ok_or_else(|| "caminho de vídeo não é UTF-8 válido".to_owned())?;
    let wide: Vec<u16> = path_text.encode_utf16().chain(std::iter::once(0)).collect();
    unsafe {
        MFStartup(MF_VERSION, MFSTARTUP_LITE)
            .map_err(|error| format!("MFStartup falhou: {error}"))?;
    }
    let result = (|| -> Result<VideoMetadata, String> {
        unsafe {
            let reader = MFCreateSourceReaderFromURL(PCWSTR(wide.as_ptr()), None::<&IMFAttributes>)
                .map_err(|error| format!("MFCreateSourceReaderFromURL falhou: {error}"))?;
            let stream = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;
            let native = reader
                .GetNativeMediaType(stream, 0)
                .map_err(|error| format!("GetNativeMediaType falhou: {error}"))?;
            let packed = native
                .GetUINT64(&MF_MT_FRAME_SIZE)
                .map_err(|error| format!("dimensões do vídeo indisponíveis: {error}"))?;
            let width = (packed >> 32) as u32;
            let height = (packed & 0xFFFF_FFFF) as u32;
            let source_fps = native.GetUINT64(&MF_MT_FRAME_RATE).ok().and_then(|rate| {
                let numerator = (rate >> 32) as f64;
                let denominator = (rate & 0xFFFF_FFFF) as f64;
                (denominator > 0.0 && numerator > 0.0).then_some(numerator / denominator)
            });
            let codec = native.GetGUID(&MF_MT_SUBTYPE).ok().and_then(|subtype| {
                let name = if subtype == MFVideoFormat_H264 {
                    "H.264"
                } else if subtype == MFVideoFormat_HEVC {
                    "HEVC"
                } else if subtype == MFVideoFormat_VP90 {
                    "VP9"
                } else if subtype == MFVideoFormat_AV1 {
                    "AV1"
                } else if subtype == MFVideoFormat_WMV3 {
                    "WMV3"
                } else if subtype == MFVideoFormat_MP4V {
                    "MPEG-4"
                } else {
                    ""
                };
                (!name.is_empty()).then(|| name.to_owned())
            });
            let duration_ms = reader
                .GetPresentationAttribute(MF_SOURCE_READER_MEDIASOURCE.0 as u32, &MF_PD_DURATION)
                .ok()
                .and_then(|variant| u64::try_from(&variant).ok())
                .map(|units| units / 10_000);
            Ok(VideoMetadata {
                width,
                height,
                duration_ms,
                source_fps,
                codec,
            })
        }
    })();
    unsafe {
        let _ = windows::Win32::Media::MediaFoundation::MFShutdown();
    }
    result
}

// O leitor é mantido dentro de uma única thread de wallpaper; os objetos COM
// do Media Foundation são usados apenas nessa thread.
unsafe impl Send for Mp4Decoder {}

pub struct Mp4Decoder {
    path: PathBuf,
    reader: IMFSourceReader,
    width: u32,
    height: u32,
    stride: i32,
    eof: bool,
    started: bool,
}

impl Drop for Mp4Decoder {
    fn drop(&mut self) {
        if self.started {
            unsafe {
                let _ = windows::Win32::Media::MediaFoundation::MFShutdown();
            }
        }
    }
}

fn open_reader(path: &Path) -> Result<(IMFSourceReader, u32, u32, i32), String> {
    let path_text = path
        .to_str()
        .ok_or_else(|| "caminho de vídeo não é UTF-8 válido".to_owned())?;
    let wide: Vec<u16> = path_text.encode_utf16().chain(std::iter::once(0)).collect();
    unsafe {
        let mut attributes: Option<IMFAttributes> = None;
        MFCreateAttributes(&mut attributes, 1)
            .map_err(|error| format!("MFCreateAttributes falhou: {error}"))?;
        let attributes =
            attributes.ok_or_else(|| "MFCreateAttributes devolveu atributos nulos".to_owned())?;
        attributes
            .SetUINT32(&MF_SOURCE_READER_ENABLE_VIDEO_PROCESSING, 1)
            .map_err(|error| format!("ativar processamento de vídeo falhou: {error}"))?;
        let reader = MFCreateSourceReaderFromURL(PCWSTR(wide.as_ptr()), &attributes)
            .map_err(|error| format!("MFCreateSourceReaderFromURL falhou: {error}"))?;

        // Seleciona apenas o primeiro stream de vídeo; o áudio é tratado à parte.
        let _ = reader.SetStreamSelection(MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32, true);
        let _ = reader.SetStreamSelection(
            windows::Win32::Media::MediaFoundation::MF_SOURCE_READER_FIRST_AUDIO_STREAM.0 as u32,
            false,
        );

        let media_type =
            MFCreateMediaType().map_err(|error| format!("MFCreateMediaType falhou: {error}"))?;
        media_type
            .SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)
            .map_err(|error| format!("definir major type falhou: {error}"))?;
        media_type
            .SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_RGB32)
            .map_err(|error| format!("definir RGB32 falhou: {error}"))?;
        reader
            .SetCurrentMediaType(
                MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32,
                None,
                &media_type,
            )
            .map_err(|error| format!("definir tipo de saída RGB32 falhou: {error}"))?;

        let current = reader
            .GetCurrentMediaType(MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32)
            .map_err(|error| format!("obter tipo de vídeo falhou: {error}"))?;
        let packed = current
            .GetUINT64(&MF_MT_FRAME_SIZE)
            .map_err(|error| format!("obter dimensões do vídeo falhou: {error}"))?;
        let width = (packed >> 32) as u32;
        let height = (packed & 0xFFFF_FFFF) as u32;
        if width == 0 || height == 0 {
            return Err("vídeo com dimensões inválidas".to_owned());
        }
        let stride = current
            .GetUINT32(&MF_MT_DEFAULT_STRIDE)
            .map(|value| value as i32)
            .unwrap_or((width * 4) as i32);
        Ok((reader, width, height, stride))
    }
}

impl Mp4Decoder {
    pub fn open(path: &Path) -> Result<Self, String> {
        unsafe {
            MFStartup(MF_VERSION, MFSTARTUP_LITE)
                .map_err(|error| format!("MFStartup falhou: {error}"))?;
        }
        let opened = open_reader(path);
        match opened {
            Ok((reader, width, height, stride)) => Ok(Self {
                path: path.to_path_buf(),
                reader,
                width,
                height,
                stride,
                eof: false,
                started: true,
            }),
            Err(error) => {
                unsafe {
                    let _ = windows::Win32::Media::MediaFoundation::MFShutdown();
                }
                Err(error)
            }
        }
    }

    pub fn dimensions(&self) -> (u32, u32) {
        (self.width, self.height)
    }

    fn read_frame(&mut self) -> Result<Option<RgbaImage>, String> {
        let stream = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;
        let mut actual_stream = 0u32;
        let mut stream_flags = 0u32;
        let mut timestamp = 0i64;
        let mut sample = None;
        unsafe {
            self.reader
                .ReadSample(
                    stream,
                    0,
                    Some(&mut actual_stream),
                    Some(&mut stream_flags),
                    Some(&mut timestamp),
                    Some(&mut sample),
                )
                .map_err(|error| format!("ReadSample falhou: {error}"))?;
        }
        if stream_flags & (MF_SOURCE_READERF_ENDOFSTREAM.0 as u32) != 0 {
            self.eof = true;
            return Ok(None);
        }
        let Some(sample) = sample else {
            // Stream tick ou frame sem amostra: tenta novamente na chamada seguinte.
            return Ok(None);
        };
        let buffer: IMFMediaBuffer = unsafe {
            sample
                .ConvertToContiguousBuffer()
                .map_err(|error| format!("ConvertToContiguousBuffer falhou: {error}"))?
        };
        let mut ptr: *mut u8 = std::ptr::null_mut();
        let mut max_len = 0u32;
        let mut current_len = 0u32;
        unsafe {
            buffer
                .Lock(&mut ptr, Some(&mut max_len), Some(&mut current_len))
                .map_err(|error| format!("Lock do buffer falhou: {error}"))?;
        }
        if ptr.is_null() {
            unsafe {
                let _ = buffer.Unlock();
            }
            return Err("buffer de vídeo nulo".to_owned());
        }
        let width = self.width as usize;
        let height = self.height as usize;
        let row_bytes = width * 4;
        let available = if current_len > 0 {
            current_len as usize
        } else {
            max_len as usize
        };
        let stride = if self.stride == 0 {
            row_bytes as i32
        } else {
            self.stride
        };
        let abs_stride = stride.unsigned_abs() as usize;
        let mut pixels = vec![0u8; row_bytes * height];
        unsafe {
            let src = std::slice::from_raw_parts(ptr, available);
            for y in 0..height {
                let src_row = if stride < 0 { height - 1 - y } else { y };
                let offset = src_row * abs_stride;
                if offset + row_bytes > src.len() {
                    break;
                }
                let row = &src[offset..offset + row_bytes];
                let dst = &mut pixels[y * row_bytes..(y + 1) * row_bytes];
                for (pixel, out) in row.chunks_exact(4).zip(dst.chunks_exact_mut(4)) {
                    out[0] = pixel[2];
                    out[1] = pixel[1];
                    out[2] = pixel[0];
                    out[3] = 255;
                }
            }
            let _ = buffer.Unlock();
        }
        RgbaImage::new(self.width, self.height, pixels).map(Some)
    }

    /// Lê o próximo frame; ao chegar ao fim, reinicia o vídeo em loop.
    pub fn next_frame(&mut self) -> Result<RgbaImage, String> {
        for _ in 0..64 {
            if self.eof {
                let (reader, width, height, stride) = open_reader(&self.path)?;
                self.reader = reader;
                self.width = width;
                self.height = height;
                self.stride = stride;
                self.eof = false;
            }
            if let Some(frame) = self.read_frame()? {
                return Ok(frame);
            }
        }
        Err("não foi possível obter um frame do vídeo".to_owned())
    }
}

/// Tenta reiniciar o leitor no início do vídeo.
pub fn seek_start(reader: &IMFSourceReader) -> Result<(), String> {
    let position = PROPVARIANT::from(0i64);
    unsafe {
        reader
            .SetCurrentPosition(&GUID::zeroed(), &position)
            .map_err(|error| format!("SetCurrentPosition falhou: {error}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn open_rejects_missing_file_with_error() {
        let path = std::env::temp_dir().join("paperpc-missing-video.mp4");
        let result = Mp4Decoder::open(&path);
        assert!(result.is_err());
    }
}
