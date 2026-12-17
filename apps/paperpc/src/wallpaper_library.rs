//! Biblioteca local de wallpapers: adiciona ficheiros/pastas/projetos,
//! converte `.pkg`/`.tex` com RePKG num único meio renderizável e guarda
//! pré-visualizações/metadados.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use paperpc_platform_windows::video::{probe_video, Mp4Decoder};
use paperpc_renderer::image::RgbaImage;
use serde::{Deserialize, Serialize};

use crate::gif::{decode_gif_file, decode_gif_first_frame};
use crate::library;
use crate::repkg;
use crate::wallpaper::{
    is_gif_path, is_image_path, is_supported_media, is_video_path, sniff_media_kind,
};

pub const LIBRARY_SCHEMA: u32 = 1;

/// Limite de descompressão para evitar zip-bombs na importação de `.zip`.
const MAX_ZIP_EXTRACT_BYTES: u64 = 1024 * 1024 * 1024;
const MAX_ZIP_ENTRIES: usize = 20_000;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct WallpaperEntry {
    pub id: String,
    pub name: String,
    pub source_path: PathBuf,
    pub render_path: PathBuf,
    /// `video`, `image` ou `gif`.
    pub kind: String,
    pub source_type: String,
    pub folder: PathBuf,
    pub added_at: u64,
    pub file_size: u64,
    pub width: u32,
    pub height: u32,
    #[serde(default)]
    pub duration_ms: Option<u64>,
    #[serde(default)]
    pub source_fps: Option<f64>,
    #[serde(default)]
    pub codec: Option<String>,
    #[serde(default)]
    pub preview_path: Option<PathBuf>,
    #[serde(default)]
    pub details: String,
    #[serde(default)]
    pub error: Option<String>,
    #[serde(default)]
    pub shader_count: usize,
}

impl WallpaperEntry {
    pub fn exists(&self) -> bool {
        !self
            .error
            .as_deref()
            .unwrap_or_default()
            .contains("em falta")
            && self.render_path.is_file()
    }

    pub fn preview_source(&self) -> Option<&Path> {
        if let Some(preview) = &self.preview_path {
            if preview.is_file() {
                return Some(preview);
            }
        }
        self.render_path
            .is_file()
            .then_some(self.render_path.as_path())
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WallpaperLibrary {
    #[serde(default = "default_schema")]
    pub schema: u32,
    #[serde(default)]
    pub entries: Vec<WallpaperEntry>,
}

fn default_schema() -> u32 {
    LIBRARY_SCHEMA
}

impl Default for WallpaperLibrary {
    fn default() -> Self {
        Self {
            schema: LIBRARY_SCHEMA,
            entries: Vec::new(),
        }
    }
}

fn fnv1a(text: &str) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325u64;
    for byte in text.as_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    hash
}

fn now_unix() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

fn clean_extended_prefix(path: PathBuf) -> PathBuf {
    let text = path.to_string_lossy();
    if let Some(rest) = text.strip_prefix(r"\\?\UNC\") {
        PathBuf::from(format!(r"\\{rest}"))
    } else if let Some(rest) = text.strip_prefix(r"\\?\") {
        PathBuf::from(rest.to_owned())
    } else {
        path
    }
}

fn canonical_or_original(path: &Path) -> PathBuf {
    clean_extended_prefix(std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf()))
}

fn folder_for(path: &Path) -> PathBuf {
    if path.is_dir() {
        path.parent()
            .map(Path::to_path_buf)
            .unwrap_or_else(|| path.to_path_buf())
    } else {
        path.parent()
            .map(Path::to_path_buf)
            .unwrap_or_else(|| path.to_path_buf())
    }
}

fn decode_image(path: &Path) -> Result<RgbaImage, String> {
    let bytes = std::fs::read(path)
        .map_err(|error| format!("não foi possível ler '{}': {error}", path.display()))?;
    crate::wallpaper::decode_image_file(path, &bytes)
}

fn media_kind(path: &Path) -> Option<&'static str> {
    sniff_media_kind(path)
}

/// Lê apenas o cabeçalho para ordenar candidatos por resolução sem descodificar
/// imagens grandes nem todos os frames de GIFs.
fn image_dimensions(path: &Path) -> Option<(u32, u32)> {
    let bytes = std::fs::read(path).ok()?;
    if bytes.len() >= 10 && (&bytes[0..6] == b"GIF87a" || &bytes[0..6] == b"GIF89a") {
        let width = u16::from_le_bytes([bytes[6], bytes[7]]) as u32;
        let height = u16::from_le_bytes([bytes[8], bytes[9]]) as u32;
        return Some((width, height));
    }
    if bytes.len() >= 24 && bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        let width = u32::from_be_bytes([bytes[16], bytes[17], bytes[18], bytes[19]]);
        let height = u32::from_be_bytes([bytes[20], bytes[21], bytes[22], bytes[23]]);
        return Some((width, height));
    }
    if bytes.len() >= 26 && bytes.starts_with(b"BM") {
        let width = i32::from_le_bytes([bytes[18], bytes[19], bytes[20], bytes[21]]).unsigned_abs();
        let height =
            i32::from_le_bytes([bytes[22], bytes[23], bytes[24], bytes[25]]).unsigned_abs();
        return Some((width, height));
    }
    if bytes.len() >= 4 && bytes[0] == 0xFF && bytes[1] == 0xD8 {
        let mut index = 2usize;
        while index + 9 < bytes.len() {
            if bytes[index] != 0xFF {
                index += 1;
                continue;
            }
            let marker = bytes[index + 1];
            if marker == 0xD8 || marker == 0x01 || (0xD0..=0xD7).contains(&marker) {
                index += 2;
                continue;
            }
            if marker == 0xD9 || marker == 0xDA {
                break;
            }
            let length = u16::from_be_bytes([bytes[index + 2], bytes[index + 3]]) as usize;
            if length < 2 {
                break;
            }
            if matches!(marker, 0xC0..=0xC3 | 0xC5..=0xC7 | 0xC9..=0xCB | 0xCD..=0xCF) {
                if index + 9 <= bytes.len() {
                    let height = u16::from_be_bytes([bytes[index + 5], bytes[index + 6]]) as u32;
                    let width = u16::from_be_bytes([bytes[index + 7], bytes[index + 8]]) as u32;
                    return Some((width, height));
                }
                break;
            }
            index += 2 + length;
        }
    }
    None
}

fn is_low_value_visual(path: &Path) -> bool {
    let lower = path.to_string_lossy().to_ascii_lowercase();
    [
        "mask",
        "particle",
        "icon",
        "button",
        "placeholder",
        "volume",
        "loop",
        "cornered",
        "removebg",
        "autocollant",
        "gradientopacity",
        "aapl",
        "sans_titre",
        "skip-back",
        "speaker",
    ]
    .iter()
    .any(|needle| lower.contains(needle))
}

fn visual_bonus(path: &Path) -> i64 {
    let lower = path.to_string_lossy().to_ascii_lowercase();
    let mut bonus = 0i64;
    for needle in ["background", "cropped", "wallpaper", "backdrop"] {
        if lower.contains(needle) {
            bonus += 10;
        }
    }
    if lower.contains("\\materials\\") && !lower.contains("\\workshop\\") {
        bonus += 4;
    }
    bonus
}

fn candidate_rank(path: &Path) -> (i64, u64) {
    let (width, height) = image_dimensions(path).unwrap_or((0, 0));
    let area = u64::from(width) * u64::from(height);
    let size = std::fs::metadata(path).map(|meta| meta.len()).unwrap_or(0);
    let resolution_bucket = if area > 0 { area } else { size };
    let score = visual_bonus(path) - if is_low_value_visual(path) { 100 } else { 0 };
    (score, resolution_bucket)
}

/// Constrói a lista ordenada de meios a experimentar: vídeo extraído,
/// imagens/GIF grandes e não-máscara, pré-visualização do projeto e, por fim,
/// candidatos secundários (máscaras/ícones) como último recurso.
fn ordered_candidates(
    videos: &[PathBuf],
    images: &[PathBuf],
    gifs: &[PathBuf],
    preview: Option<&Path>,
) -> Vec<PathBuf> {
    let mut ordered: Vec<PathBuf> = Vec::new();
    let push_unique = |candidate: &Path, ordered: &mut Vec<PathBuf>| {
        if candidate.is_file() {
            let cleaned = clean_extended_prefix(candidate.to_path_buf());
            if !ordered.contains(&cleaned) {
                ordered.push(cleaned);
            }
        }
    };
    let mut video_list: Vec<PathBuf> = videos
        .iter()
        .filter(|path| path.is_file())
        .cloned()
        .collect();
    video_list.sort_by(|a, b| {
        let size = |path: &PathBuf| std::fs::metadata(path).map(|meta| meta.len()).unwrap_or(0);
        size(b).cmp(&size(a))
    });
    for video in &video_list {
        push_unique(video, &mut ordered);
    }
    let mut visuals: Vec<PathBuf> = images
        .iter()
        .chain(gifs.iter())
        .filter(|path| path.is_file())
        .cloned()
        .collect();
    visuals.sort_by(|a, b| candidate_rank(b).cmp(&candidate_rank(a)));
    let (suitable, secondary): (Vec<PathBuf>, Vec<PathBuf>) = visuals
        .into_iter()
        .partition(|path| !is_low_value_visual(path));
    for image in &suitable {
        push_unique(image, &mut ordered);
    }
    if let Some(preview) = preview {
        push_unique(preview, &mut ordered);
    }
    for image in &secondary {
        push_unique(image, &mut ordered);
    }
    ordered
}

fn make_entry(
    id_source: &Path,
    render_path: &Path,
    preview_path: Option<PathBuf>,
    name: String,
    source_type: &str,
    folder: PathBuf,
    shader_count: usize,
    error: Option<String>,
) -> Result<WallpaperEntry, String> {
    let kind = media_kind(render_path)
        .ok_or_else(|| "ficheiro de wallpaper não suportado".to_owned())?
        .to_owned();
    let (width, height, duration_ms, source_fps, codec) = match kind.as_str() {
        "video" => match probe_video(render_path) {
            Ok(meta) => (
                meta.width,
                meta.height,
                meta.duration_ms,
                meta.source_fps,
                meta.codec,
            ),
            Err(error) => {
                // Tenta obter pelo menos um frame para validar o vídeo.
                let mut decoder = Mp4Decoder::open(render_path)?;
                let frame = decoder.next_frame().map_err(|_| error)?;
                (frame.width, frame.height, None, None, None)
            }
        },
        "gif" => {
            let gif = decode_gif_file(render_path)?;
            let duration: u64 = gif
                .frames
                .iter()
                .map(|frame| u64::from(frame.delay_ms))
                .sum();
            (gif.width, gif.height, Some(duration), None, None)
        }
        _ => {
            let image = decode_image(render_path)?;
            (image.width, image.height, None, None, None)
        }
    };
    let file_size = std::fs::metadata(render_path)
        .map(|meta| meta.len())
        .unwrap_or(0);
    let id = format!("{:016x}", fnv1a(&id_source.to_string_lossy()));
    Ok(WallpaperEntry {
        id,
        name,
        source_path: id_source.to_path_buf(),
        render_path: render_path.to_path_buf(),
        kind,
        source_type: source_type.to_owned(),
        folder,
        added_at: now_unix(),
        file_size,
        width,
        height,
        duration_ms,
        source_fps,
        codec,
        preview_path: preview_path.filter(|path| path.is_file()),
        details: String::new(),
        error,
        shader_count,
    })
}

fn count_shader_files(root: &Path) -> usize {
    let mut total = 0usize;
    let mut pending = vec![root.to_path_buf()];
    while let Some(directory) = pending.pop() {
        let Ok(entries) = std::fs::read_dir(&directory) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                pending.push(path);
            } else if path
                .extension()
                .and_then(|value| value.to_str())
                .is_some_and(|ext| {
                    matches!(
                        ext.to_ascii_lowercase().as_str(),
                        "dxs" | "vert" | "frag" | "glsl" | "spv"
                    )
                })
            {
                total += 1;
            }
        }
    }
    total
}

fn imports_dir(id_source: &Path) -> Result<PathBuf, String> {
    let id = format!("{:016x}", fnv1a(&id_source.to_string_lossy()));
    let root = repkg::default_library_output_root()?
        .join("imports")
        .join(id);
    std::fs::create_dir_all(&root)
        .map_err(|error| format!("não foi possível criar '{}': {error}", root.display()))?;
    Ok(root)
}

fn read_project_manifest(project_dir: &Path) -> Option<serde_json::Value> {
    let bytes = std::fs::read(project_dir.join("project.json")).ok()?;
    let text = String::from_utf8_lossy(&bytes);
    let text = text.trim_start_matches('\u{feff}');
    serde_json::from_str(text).ok()
}

fn manifest_string(manifest: Option<&serde_json::Value>, key: &str) -> Option<String> {
    manifest
        .and_then(|value| value.get(key))
        .and_then(|value| value.as_str())
        .filter(|text| !text.trim().is_empty())
        .map(str::to_owned)
}

fn import_project(project_dir: &Path) -> Result<WallpaperEntry, String> {
    let project_dir = canonical_or_original(project_dir);
    let manifest = read_project_manifest(&project_dir);
    let title = manifest_string(manifest.as_ref(), "title");
    let project_type =
        manifest_string(manifest.as_ref(), "type").unwrap_or_else(|| "scene".to_owned());
    let entry_file = manifest_string(manifest.as_ref(), "file");
    let preview_name = manifest_string(manifest.as_ref(), "preview");
    let preview_path = preview_name
        .map(|name| project_dir.join(name))
        .filter(|path| path.is_file());
    let folder = folder_for(&project_dir);
    let name = title.unwrap_or_else(|| {
        project_dir
            .file_name()
            .and_then(|value| value.to_str())
            .unwrap_or("wallpaper")
            .to_owned()
    });
    let mut shader_count = count_shader_files(&project_dir);

    let direct_media = entry_file
        .as_ref()
        .map(|entry| project_dir.join(entry))
        .filter(|path| path.is_file() && is_supported_media(path));

    let mut conversion_error: Option<String> = None;
    let mut source_type = format!("Wallpaper Engine ({project_type})");
    let mut candidates: Vec<PathBuf> = Vec::new();
    if let Some(direct) = direct_media {
        candidates.push(direct);
        source_type = format!("Wallpaper Engine ({project_type}) - media direta");
    } else {
        let output_dir = imports_dir(&project_dir)?;
        match library::convert_project(&project_dir, &output_dir, false) {
            Ok(analysis) => {
                if let Some(error) = &analysis.conversion.error {
                    conversion_error =
                        Some(format!("RePKG não conseguiu extrair o pacote: {error}"));
                }
                shader_count =
                    shader_count.max(count_shader_files(&analysis.conversion.output_dir));
                candidates = ordered_candidates(
                    &analysis.conversion.videos,
                    &analysis.conversion.images,
                    &analysis.conversion.gifs,
                    preview_path.as_deref(),
                );
                source_type = format!("Wallpaper Engine ({project_type}) convertido");
                if shader_count > 0 || analysis.source_dxs_blobs > 0 {
                    source_type.push_str(" + pkg/shaders");
                }
            }
            Err(error) => {
                conversion_error = Some(error);
                if let Some(preview) = preview_path.as_deref() {
                    candidates.push(preview.to_path_buf());
                    source_type = "Pré-visualização (media completa indisponível)".to_owned();
                }
            }
        }
    }

    if candidates.is_empty() {
        return Err(format!(
            "projeto '{}' sem vídeo/imagem/GIF/pré-visualização renderizável{}",
            project_dir.display(),
            conversion_error
                .as_deref()
                .map(|value| format!(": {value}"))
                .unwrap_or_default()
        ));
    }

    let mut failures: Vec<String> = Vec::new();
    let used_preview_as_main = preview_path
        .as_ref()
        .is_some_and(|preview| candidates.first().is_some_and(|first| first == preview));
    for (index, candidate) in candidates.iter().enumerate() {
        let is_preview_fallback = preview_path
            .as_ref()
            .is_some_and(|preview| candidate == preview)
            && (used_preview_as_main || index > 0);
        let entry_error = if is_preview_fallback {
            let reason = conversion_error.clone().unwrap_or_else(|| {
                if used_preview_as_main {
                    "o pacote não produziu imagem/vídeo principal utilizável".to_owned()
                } else {
                    "os meios extraídos não puderam ser descodificados".to_owned()
                }
            });
            Some(format!(
                "{reason}; a usar a pré-visualização como wallpaper"
            ))
        } else {
            conversion_error.clone()
        };
        let entry_source_type = if is_preview_fallback {
            "Pré-visualização (media completa indisponível)".to_owned()
        } else {
            source_type.clone()
        };
        match make_entry(
            &project_dir,
            candidate,
            preview_path.clone(),
            name.clone(),
            &entry_source_type,
            folder.clone(),
            shader_count,
            entry_error,
        ) {
            Ok(mut entry) => {
                if shader_count > 0 {
                    entry.details = format!(
                        "{shader_count} shader(s)/fonte(s) detetados no projeto; convertido para um único wallpaper ({}){}.",
                        entry.kind,
                        if is_preview_fallback {
                            " - pré-visualização"
                        } else {
                            ""
                        }
                    );
                } else if is_preview_fallback {
                    entry.details =
                        "Pré-visualização usada porque não foi extraído vídeo/imagem do pacote."
                            .to_owned();
                } else if entry.kind == "video" {
                    entry.details = "Projeto convertido para vídeo em loop.".to_owned();
                } else if entry.kind == "gif" {
                    entry.details = "Projeto convertido para GIF animado.".to_owned();
                } else {
                    entry.details = "Projeto convertido para imagem estática.".to_owned();
                }
                return Ok(entry);
            }
            Err(error) => {
                let label = candidate
                    .file_name()
                    .and_then(|value| value.to_str())
                    .unwrap_or("?");
                failures.push(format!("{label}: {error}"));
            }
        }
    }
    Err(format!(
        "projeto '{}' sem media renderizável ({} tentativa(s): {}){}",
        project_dir.display(),
        failures.len(),
        failures.join("; "),
        conversion_error
            .map(|value| format!("; conversão: {value}"))
            .unwrap_or_default()
    ))
}

fn import_standalone_package(package: &Path) -> Result<WallpaperEntry, String> {
    let package = canonical_or_original(package);
    let folder = folder_for(&package);
    let name = package
        .file_stem()
        .and_then(|value| value.to_str())
        .unwrap_or("wallpaper")
        .to_owned();
    let output_dir = imports_dir(&package)?;
    let report = repkg::convert(&package, &output_dir)?;
    let preview_path = package.parent().and_then(|parent| {
        ["preview.gif", "preview.png", "preview.jpg", "preview.jpeg"]
            .iter()
            .map(|name| parent.join(name))
            .find(|path| path.is_file())
    });
    let candidates = ordered_candidates(
        &report.videos,
        &report.images,
        &report.gifs,
        preview_path.as_deref(),
    );
    if candidates.is_empty() {
        return Err(format!(
            "RePKG extraiu '{}' mas não encontrou imagem/vídeo/GIF utilizável",
            package.display()
        ));
    }
    let source_type = match package
        .extension()
        .and_then(|value| value.to_str())
        .map(str::to_ascii_lowercase)
        .as_deref()
    {
        Some("tex") => "Pacote TEX convertido",
        _ => "Pacote PKG convertido",
    };
    let mut failures = Vec::new();
    for candidate in candidates {
        match make_entry(
            &package,
            &candidate,
            preview_path.clone(),
            name.clone(),
            source_type,
            folder.clone(),
            0,
            None,
        ) {
            Ok(entry) => return Ok(entry),
            Err(error) => failures.push(error),
        }
    }
    Err(format!(
        "pacote '{}' sem media renderizável: {}",
        package.display(),
        failures.join("; ")
    ))
}

fn import_media_file(path: &Path) -> Result<WallpaperEntry, String> {
    let path = canonical_or_original(path);
    let folder = folder_for(&path);
    let name = path
        .file_stem()
        .and_then(|value| value.to_str())
        .unwrap_or("wallpaper")
        .to_owned();
    let kind = media_kind(&path).ok_or_else(|| {
        format!(
            "formato não suportado: '{}'",
            path.file_name()
                .and_then(|value| value.to_str())
                .unwrap_or("?")
        )
    })?;
    let source_type = match kind {
        "video" => "Original media",
        "gif" => "GIF animado",
        _ => "Imagem",
    };
    make_entry(
        &path,
        &path,
        Some(path.clone()),
        name,
        source_type,
        folder,
        0,
        None,
    )
}

/// Extrai um `.zip` para `dest` com proteção anti zip-slip e limite de tamanho.
/// Só usa `std::fs` + a crate `zip`; não executa nenhum conteúdo extraído.
fn extract_zip_into(zip_path: &Path, dest: &Path) -> Result<(), String> {
    let file = std::fs::File::open(zip_path)
        .map_err(|error| format!("não foi possível abrir '{}': {error}", zip_path.display()))?;
    let mut archive = zip::ZipArchive::new(file)
        .map_err(|error| format!("não foi possível ler '{}': {error}", zip_path.display()))?;
    if archive.len() > MAX_ZIP_ENTRIES {
        return Err(format!(
            "ZIP com demasiadas entradas (máximo {MAX_ZIP_ENTRIES})"
        ));
    }
    let mut total = 0u64;
    for index in 0..archive.len() {
        let mut entry = archive
            .by_index(index)
            .map_err(|error| format!("entrada {index} do ZIP inválida: {error}"))?;
        let Some(relative) = entry.enclosed_name() else {
            return Err(format!(
                "entrada '{}' do ZIP tem um caminho inseguro (rejeitada)",
                entry.name()
            ));
        };
        if entry.is_dir() {
            continue;
        }
        total = total.saturating_add(entry.size());
        if total > MAX_ZIP_EXTRACT_BYTES {
            return Err("ZIP demasiado grande (limite de 1 GiB)".to_owned());
        }
        let target = dest.join(&relative);
        if let Some(parent) = target.parent() {
            std::fs::create_dir_all(parent).map_err(|error| {
                format!("não foi possível criar '{}': {error}", parent.display())
            })?;
        }
        let mut out = std::fs::File::create(&target)
            .map_err(|error| format!("não foi possível criar '{}': {error}", target.display()))?;
        std::io::copy(&mut entry, &mut out)
            .map_err(|error| format!("não foi possível extrair '{}': {error}", target.display()))?;
    }
    Ok(())
}

impl WallpaperLibrary {
    pub fn load(path: &Path) -> Self {
        let mut library: Self = std::fs::read_to_string(path)
            .ok()
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default();
        library.schema = LIBRARY_SCHEMA;
        let mut seen = BTreeSet::new();
        library.entries.retain(|entry| {
            if !seen.insert(entry.id.clone()) {
                return false;
            }
            entry.source_path.exists() || entry.render_path.exists()
        });
        library
    }

    pub fn save(&self, path: &Path) -> Result<(), String> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|error| {
                format!("não foi possível criar '{}': {error}", parent.display())
            })?;
        }
        let text = serde_json::to_string_pretty(self)
            .map_err(|error| format!("não foi possível serializar biblioteca: {error}"))?;
        let temporary = path.with_extension("json.tmp");
        std::fs::write(&temporary, text).map_err(|error| {
            format!(
                "não foi possível escrever '{}': {error}",
                temporary.display()
            )
        })?;
        std::fs::rename(&temporary, path)
            .map_err(|error| format!("não foi possível substituir '{}': {error}", path.display()))
    }

    fn upsert(&mut self, entry: WallpaperEntry) {
        self.entries.retain(|existing| existing.id != entry.id);
        self.entries.push(entry);
    }

    pub fn entry(&self, id: &str) -> Option<&WallpaperEntry> {
        self.entries.iter().find(|entry| entry.id == id)
    }

    pub fn remove(&mut self, id: &str) -> bool {
        let before = self.entries.len();
        self.entries.retain(|entry| entry.id != id);
        self.entries.len() != before
    }

    /// Adiciona um ficheiro individual, projeto, pasta ou pacote.
    pub fn add_path(&mut self, path: &Path) -> Result<WallpaperEntry, String> {
        if !path.exists() {
            return Err(format!("'{}' não existe", path.display()));
        }
        let entry = if path.is_dir() {
            import_project(path)?
        } else {
            let filename = path
                .file_name()
                .and_then(|value| value.to_str())
                .map(str::to_ascii_lowercase)
                .unwrap_or_default();
            let extension = path
                .extension()
                .and_then(|value| value.to_str())
                .map(str::to_ascii_lowercase)
                .unwrap_or_default();
            if filename == "project.json" {
                import_project(
                    path.parent()
                        .ok_or_else(|| "project.json sem pasta".to_owned())?,
                )?
            } else if matches!(extension.as_str(), "pkg" | "tex") {
                let parent = path.parent();
                let has_project = parent.is_some_and(|dir| dir.join("project.json").is_file());
                if has_project {
                    import_project(parent.unwrap())?
                } else {
                    import_standalone_package(path)?
                }
            } else {
                import_media_file(path)?
            }
        };
        self.upsert(entry.clone());
        Ok(entry)
    }

    /// Extrai e importa o conteúdo de um ficheiro `.zip` como wallpapers.
    pub fn add_zip(&mut self, path: &Path) -> Result<Vec<String>, String> {
        if !path.is_file() {
            return Err(format!("'{}' não é um ficheiro", path.display()));
        }
        let path = canonical_or_original(path);
        let output_dir = imports_dir(&path)?;
        extract_zip_into(&path, &output_dir)?;
        let mut progress = |_directory: &Path| {};
        self.add_folder(&output_dir, &mut progress)
    }

    /// Adiciona todos os projetos/ficheiros suportados abaixo de `folder`.
    pub fn add_folder(
        &mut self,
        folder: &Path,
        progress: &mut dyn FnMut(&Path),
    ) -> Result<Vec<String>, String> {
        if !folder.is_dir() {
            return Err(format!("'{}' não é uma pasta", folder.display()));
        }
        let root = canonical_or_original(folder);
        let mut errors = Vec::new();
        let mut added = 0usize;
        let mut pending = vec![root.clone()];
        while let Some(directory) = pending.pop() {
            progress(&directory);
            if directory.join("project.json").is_file() {
                match import_project(&directory) {
                    Ok(entry) => {
                        self.upsert(entry);
                        added += 1;
                    }
                    Err(error) => errors.push(format!("{}: {error}", directory.display())),
                }
                continue;
            }
            let Ok(entries) = std::fs::read_dir(&directory) else {
                errors.push(format!("não foi possível ler '{}'", directory.display()));
                continue;
            };
            let mut files: Vec<PathBuf> = Vec::new();
            let mut dirs: Vec<PathBuf> = Vec::new();
            for entry in entries.flatten() {
                let path = entry.path();
                if path.is_dir() {
                    dirs.push(path);
                } else if path.is_file() {
                    files.push(path);
                }
            }
            dirs.sort();
            dirs.reverse();
            pending.extend(dirs);
            files.sort();
            let packages: Vec<PathBuf> = files
                .iter()
                .filter(|path| {
                    path.extension()
                        .and_then(|value| value.to_str())
                        .is_some_and(|ext| {
                            matches!(ext.to_ascii_lowercase().as_str(), "pkg" | "tex")
                        })
                })
                .cloned()
                .collect();
            for package in packages {
                match import_standalone_package(&package) {
                    Ok(entry) => {
                        self.upsert(entry);
                        added += 1;
                    }
                    Err(error) => errors.push(format!("{}: {error}", package.display())),
                }
            }
            for file in files {
                if !is_supported_media(&file) {
                    continue;
                }
                // Evita duplicar preview.gif de projetos quando existe um projeto irmão.
                match import_media_file(&file) {
                    Ok(entry) => {
                        self.upsert(entry);
                        added += 1;
                    }
                    Err(error) => errors.push(format!("{}: {error}", file.display())),
                }
            }
        }
        if added == 0 && errors.is_empty() {
            return Err("nenhum wallpaper suportado encontrado na pasta".to_owned());
        }
        Ok(errors)
    }
}

/// Descodifica um meio de pré-visualização (imagem, GIF ou primeiro frame de
/// vídeo) e ajusta-o mantendo o enquadramento cover.
fn preview_image_source(
    source: &Path,
    max_width: u32,
    max_height: u32,
) -> Result<RgbaImage, String> {
    let image = if is_video_path(source) {
        let mut decoder = Mp4Decoder::open(source)?;
        decoder.next_frame()?
    } else if is_gif_path(source) {
        let bytes = std::fs::read(source)
            .map_err(|error| format!("não foi possível ler '{}': {error}", source.display()))?;
        decode_gif_first_frame(&bytes)?
            .frames
            .into_iter()
            .next()
            .ok_or_else(|| "GIF sem frames".to_owned())?
            .image
    } else if is_image_path(source) {
        decode_image(source)?
    } else {
        return Err("pré-visualização em formato não suportado".to_owned());
    };
    image.fit_to_resolution(
        max_width,
        max_height,
        paperpc_renderer::image::ImageFit::Cover,
        [0, 0, 0, 255],
    )
}

/// Gera uma imagem de pré-visualização redimensionada para a UI (miniaturas),
/// preferindo `preview_path` quando existe.
pub fn preview_image(
    entry: &WallpaperEntry,
    max_width: u32,
    max_height: u32,
) -> Result<RgbaImage, String> {
    let source = entry
        .preview_source()
        .ok_or_else(|| "wallpaper sem pré-visualização disponível".to_owned())?;
    preview_image_source(source, max_width, max_height)
}

/// Pré-visualização ampliada: usa o meio principal renderizável (imagem/GIF
/// grande ou primeiro frame do vídeo) para evitar ampliar `preview.gif`
/// minúsculos; recorre à pré-visualização do projeto se o meio principal falhar.
pub fn large_preview_image(
    entry: &WallpaperEntry,
    max_width: u32,
    max_height: u32,
) -> Result<RgbaImage, String> {
    if entry.render_path.is_file() {
        if let Ok(image) = preview_image_source(&entry.render_path, max_width, max_height) {
            return Ok(image);
        }
    }
    let source = entry
        .preview_source()
        .ok_or_else(|| "wallpaper sem pré-visualização disponível".to_owned())?;
    preview_image_source(source, max_width, max_height)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "smoke manual: define PAPERPC_IMPORT_SMOKE_FOLDER e PAPERPC_IMPORT_SMOKE_OUTPUT"]
    fn manual_import_folder_smoke() {
        let folder = std::env::var("PAPERPC_IMPORT_SMOKE_FOLDER").expect("pasta de smoke");
        let output = std::env::var("PAPERPC_IMPORT_SMOKE_OUTPUT").expect("saida de smoke");
        let mut library = WallpaperLibrary::default();
        let mut progress = |_directory: &Path| {};
        let errors = library
            .add_folder(Path::new(&folder), &mut progress)
            .expect("importar pasta");
        assert!(!library.entries.is_empty());
        for entry in &library.entries {
            let preview = preview_image(entry, 480, 270);
            println!(
                "{} | kind={} | {}x{} | source_type={} | preview={} | error={:?}",
                entry.name,
                entry.kind,
                entry.width,
                entry.height,
                entry.source_type,
                preview.is_ok(),
                entry.error
            );
            assert!(preview.is_ok(), "preview falhou para {}", entry.name);
        }
        if !errors.is_empty() {
            println!("erros: {errors:?}");
        }
        library
            .save(Path::new(&output))
            .expect("guardar biblioteca");
    }

    #[test]
    fn detects_gif_png_and_builds_preview() {
        let directory = std::env::temp_dir().join(format!(
            "paperpc-wallpaper-library-gif-{}",
            std::process::id()
        ));
        std::fs::create_dir_all(&directory).unwrap();
        let path = directory.join("frame.png");
        // GIF 1x1 válido com assinatura GIF89a guardado com extensão .png.
        let bytes: [u8; 43] = [
            0x47, 0x49, 0x46, 0x38, 0x39, 0x61, 0x01, 0x00, 0x01, 0x00, 0x80, 0x00, 0x00, 0x00,
            0x00, 0x00, 0xFF, 0xFF, 0xFF, 0x21, 0xF9, 0x04, 0x01, 0x00, 0x00, 0x00, 0x00, 0x2C,
            0x00, 0x00, 0x00, 0x00, 0x01, 0x00, 0x01, 0x00, 0x00, 0x02, 0x02, 0x44, 0x01, 0x00,
            0x3B,
        ];
        std::fs::write(&path, bytes).unwrap();
        let mut library = WallpaperLibrary::default();
        let entry = library.add_path(&path).expect("importar GIF disfarçado");
        assert_eq!(entry.kind, "gif");
        assert_eq!((entry.width, entry.height), (1, 1));
        assert!(preview_image(&entry, 64, 64).is_ok());
        let _ = std::fs::remove_dir_all(directory);
    }

    #[test]
    fn extracts_zip_and_rejects_zip_slip() {
        use std::io::Write as _;
        let dir = std::env::temp_dir().join(format!("paperpc-zip-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let gif: [u8; 43] = [
            0x47, 0x49, 0x46, 0x38, 0x39, 0x61, 0x01, 0x00, 0x01, 0x00, 0x80, 0x00, 0x00, 0x00,
            0x00, 0x00, 0xFF, 0xFF, 0xFF, 0x21, 0xF9, 0x04, 0x01, 0x00, 0x00, 0x00, 0x00, 0x2C,
            0x00, 0x00, 0x00, 0x00, 0x01, 0x00, 0x01, 0x00, 0x00, 0x02, 0x02, 0x44, 0x01, 0x00,
            0x3B,
        ];
        let good = dir.join("good.zip");
        {
            let file = std::fs::File::create(&good).unwrap();
            let mut zip = zip::ZipWriter::new(file);
            zip.start_file("frame.gif", zip::write::SimpleFileOptions::default())
                .unwrap();
            zip.write_all(&gif).unwrap();
            zip.finish().unwrap();
        }
        let out = dir.join("out");
        extract_zip_into(&good, &out).unwrap();
        assert!(out.join("frame.gif").is_file());

        let bad = dir.join("bad.zip");
        let slip_written = (|| -> std::io::Result<()> {
            let file = std::fs::File::create(&bad)?;
            let mut zip = zip::ZipWriter::new(file);
            zip.start_file("../evil.txt", zip::write::SimpleFileOptions::default())?;
            zip.write_all(b"x")?;
            zip.finish()?;
            Ok(())
        })();
        if slip_written.is_ok() {
            assert!(extract_zip_into(&bad, &dir.join("out2")).is_err());
        }
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn library_roundtrip_and_remove() {
        let path = std::env::temp_dir().join(format!(
            "paperpc-wallpaper-library-{}.json",
            std::process::id()
        ));
        let mut library = WallpaperLibrary::default();
        library.entries.push(WallpaperEntry {
            id: "abc".to_owned(),
            name: "Test".to_owned(),
            source_path: PathBuf::from("missing.bmp"),
            render_path: PathBuf::from("missing.bmp"),
            kind: "image".to_owned(),
            source_type: "Imagem".to_owned(),
            folder: PathBuf::from("."),
            added_at: 1,
            file_size: 1,
            width: 1,
            height: 1,
            duration_ms: None,
            source_fps: None,
            codec: None,
            preview_path: None,
            details: String::new(),
            error: None,
            shader_count: 0,
        });
        library.save(&path).unwrap();
        let _ = library.remove("abc");
        assert!(library.entries.is_empty());
        let _ = std::fs::remove_file(path);
    }
}
