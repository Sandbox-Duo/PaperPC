//! Análise de `project.json` e conversão em lote de diretórias de wallpapers.
//!
//! O manifesto do projecto é lido apenas como dados; nada do manifesto é
//! executado. A conversão delega no RePKG externo local (`crate::repkg`).

use std::collections::BTreeMap;
use std::path::{Component, Path, PathBuf};
use std::time::SystemTime;

use serde::{Deserialize, Serialize};

use crate::repkg::{self, ConversionReport};

pub const ANALYSIS_SCHEMA: u32 = 1;
const SUMMARY_FILE: &str = "paperpc-library.json";
const ANALYSIS_FILE: &str = "paperpc-analysis.json";

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ConversionSummary {
    /// `converted`, `cached`, `no_package`, `failed` ou `unsupported`.
    pub status: String,
    pub output_dir: PathBuf,
    pub images: Vec<PathBuf>,
    pub gifs: Vec<PathBuf>,
    pub videos: Vec<PathBuf>,
    pub other_files: usize,
    pub recommended_image: Option<PathBuf>,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct WallpaperAnalysis {
    pub schema: u32,
    pub folder_name: String,
    pub project_dir: PathBuf,
    pub project_json: Option<PathBuf>,
    pub package: Option<PathBuf>,
    pub extra_packages: Vec<PathBuf>,
    pub title: Option<String>,
    /// Tipo declarado no manifesto, normalizado para minúsculas.
    pub project_type: String,
    pub entry_file: Option<String>,
    pub preview: Option<String>,
    pub supports_audio_processing: bool,
    pub supports_video: bool,
    pub supports_video_flags: Option<i64>,
    pub property_count: usize,
    pub property_types: BTreeMap<String, usize>,
    pub property_names: Vec<String>,
    pub tags: Vec<String>,
    pub workshop_id: Option<String>,
    pub workshop_url: Option<String>,
    /// Blobs `.dxs` DXBC presentes na pasta do projecto (não traduzidos nem executados).
    #[serde(default)]
    pub source_dxs_blobs: usize,
    /// Fontes GLSL `.vert`/`.frag` extraídas do pacote (não renderizadas pelo PaperPC).
    #[serde(default)]
    pub extracted_glsl_sources: usize,
    /// `static_image`, `static_image_partial`, `video_gif_only`,
    /// `video_project_unsupported`, `web_unsupported`, `no_package` ou `conversion_failed`.
    pub render_support: String,
    pub notes: Vec<String>,
    pub conversion: ConversionSummary,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct LibraryReport {
    pub schema: u32,
    pub root: PathBuf,
    pub output_root: PathBuf,
    pub generated_unix_secs: u64,
    pub total: usize,
    pub converted: usize,
    pub cached: usize,
    pub failed: usize,
    pub project_types: BTreeMap<String, usize>,
    pub render_support: BTreeMap<String, usize>,
    pub wallpapers: Vec<WallpaperAnalysis>,
}

impl LibraryReport {
    pub fn summary(&self) -> String {
        let mut parts = vec![format!("{} wallpaper(s)", self.total)];
        parts.push(format!("{} convertido(s)", self.converted));
        parts.push(format!("{} em cache", self.cached));
        parts.push(format!("{} falha(s)", self.failed));
        let types = self
            .project_types
            .iter()
            .map(|(key, value)| format!("{key}={value}"))
            .collect::<Vec<_>>()
            .join(", ");
        if !types.is_empty() {
            parts.push(format!("tipos: {types}"));
        }
        let support = self
            .render_support
            .iter()
            .map(|(key, value)| format!("{key}={value}"))
            .collect::<Vec<_>>()
            .join(", ");
        if !support.is_empty() {
            parts.push(format!("suporte: {support}"));
        }
        parts.join("; ")
    }
}

fn count_files_with_extensions(root: &Path, extensions: &[&str]) -> usize {
    if !root.is_dir() {
        return 0;
    }
    let mut total = 0;
    let mut pending = vec![root.to_path_buf()];
    while let Some(directory) = pending.pop() {
        let Ok(entries) = std::fs::read_dir(&directory) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let Ok(file_type) = entry.file_type() else {
                continue;
            };
            if file_type.is_dir() {
                pending.push(path);
            } else if file_type.is_file() {
                let extension = path
                    .extension()
                    .and_then(|value| value.to_str())
                    .map(str::to_ascii_lowercase);
                if extension
                    .as_deref()
                    .is_some_and(|extension| extensions.contains(&extension))
                {
                    total += 1;
                }
            }
        }
    }
    total
}

fn modified_time(path: &Path) -> Option<SystemTime> {
    std::fs::metadata(path).ok()?.modified().ok()
}

fn is_up_to_date(analysis_path: &Path, inputs: &[PathBuf]) -> bool {
    let Some(analysis_time) = modified_time(analysis_path) else {
        return false;
    };
    inputs
        .iter()
        .all(|input| modified_time(input).is_none_or(|time| time <= analysis_time))
}

fn relative_output_dir(root: &Path, project_dir: &Path) -> Result<PathBuf, String> {
    let relative = project_dir.strip_prefix(root).map_err(|_| {
        format!(
            "'{}' não está dentro de '{}'",
            project_dir.display(),
            root.display()
        )
    })?;
    let mut safe = PathBuf::new();
    for component in relative.components() {
        if let Component::Normal(part) = component {
            safe.push(part);
        }
    }
    if safe.as_os_str().is_empty() {
        let name = project_dir
            .file_name()
            .and_then(|value| value.to_str())
            .unwrap_or("wallpaper");
        Ok(PathBuf::from(name))
    } else {
        Ok(safe)
    }
}

fn find_packages(project_dir: &Path) -> (Option<PathBuf>, Vec<PathBuf>) {
    let mut packages = Vec::new();
    let mut textures = Vec::new();
    if let Ok(entries) = std::fs::read_dir(project_dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            if !path.is_file() {
                continue;
            }
            match path
                .extension()
                .and_then(|value| value.to_str())
                .map(str::to_ascii_lowercase)
                .as_deref()
            {
                Some("pkg") => packages.push(path),
                Some("tex") => textures.push(path),
                _ => {}
            }
        }
    }
    packages.sort();
    textures.sort();
    if packages.is_empty() {
        let first = textures.into_iter().next();
        (first, Vec::new())
    } else {
        let preferred = packages
            .iter()
            .find(|path| {
                path.file_name()
                    .and_then(|name| name.to_str())
                    .is_some_and(|name| name.eq_ignore_ascii_case("scene.pkg"))
            })
            .cloned()
            .unwrap_or_else(|| packages[0].clone());
        packages.retain(|path| path != &preferred);
        (Some(preferred), packages)
    }
}

fn string_field(value: &serde_json::Value, key: &str) -> Option<String> {
    value.get(key).and_then(|field| match field {
        serde_json::Value::String(text) if !text.is_empty() => Some(text.clone()),
        serde_json::Value::Number(number) => Some(number.to_string()),
        _ => None,
    })
}

fn bool_field(value: &serde_json::Value, key: &str) -> bool {
    value
        .get(key)
        .and_then(serde_json::Value::as_bool)
        .unwrap_or(false)
}

fn int_field(value: &serde_json::Value, key: &str) -> Option<i64> {
    value.get(key).and_then(serde_json::Value::as_i64)
}

fn read_project_json(
    project_json: &Path,
) -> Result<(Option<serde_json::Value>, Vec<String>), String> {
    let bytes = std::fs::read(project_json)
        .map_err(|error| format!("não foi possível ler '{}': {error}", project_json.display()))?;
    let text = String::from_utf8_lossy(&bytes);
    let text = text.trim_start_matches('\u{feff}');
    let value: serde_json::Value = serde_json::from_str(text).map_err(|error| {
        format!(
            "project.json inválido em '{}': {error}",
            project_json.display()
        )
    })?;
    Ok((Some(value), Vec::new()))
}

/// Extrai os campos de análise relevantes de um `project.json`.
fn apply_project_manifest(analysis: &mut WallpaperAnalysis, manifest: &serde_json::Value) {
    analysis.title = string_field(manifest, "title");
    analysis.project_type = string_field(manifest, "type")
        .map(|value| value.to_ascii_lowercase())
        .unwrap_or_else(|| "unknown".to_owned());
    analysis.entry_file = string_field(manifest, "file");
    analysis.preview = string_field(manifest, "preview");
    analysis.workshop_id = string_field(manifest, "workshopid");
    analysis.workshop_url = string_field(manifest, "workshopurl");
    analysis.tags = manifest
        .get("tags")
        .and_then(serde_json::Value::as_array)
        .map(|tags| {
            tags.iter()
                .filter_map(serde_json::Value::as_str)
                .map(str::to_owned)
                .collect()
        })
        .unwrap_or_default();
    if let Some(general) = manifest.get("general") {
        analysis.supports_audio_processing = bool_field(general, "supportsaudioprocessing");
        analysis.supports_video = bool_field(general, "supportsvideo");
        analysis.supports_video_flags = int_field(general, "supportsvideoflags");
        if let Some(properties) = general
            .get("properties")
            .and_then(serde_json::Value::as_object)
        {
            analysis.property_count = properties.len();
            for (name, property) in properties {
                analysis.property_names.push(name.clone());
                let kind = property
                    .get("type")
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or("unknown");
                *analysis.property_types.entry(kind.to_owned()).or_default() += 1;
            }
            analysis.property_names.sort();
        }
    }
}

fn pick_recommended_image(images: &[PathBuf]) -> Option<PathBuf> {
    let mut best: Option<(i64, u64, &PathBuf)> = None;
    for image in images {
        let lower = image.to_string_lossy().to_ascii_lowercase();
        let mut score: i64 = 0;
        for penalty in [
            "mask", "particle", "icon", "button", "logo", "preview", "雪花", "глаз", "gradient",
        ] {
            if lower.contains(penalty) {
                score -= 10;
            }
        }
        for bonus in [
            "background",
            "cropped",
            "背景",
            "wallpaper",
            "bg",
            "导出初音",
        ] {
            if lower.contains(bonus) {
                score += 8;
            }
        }
        let size = std::fs::metadata(image).map(|meta| meta.len()).unwrap_or(0);
        let candidate = (score, size, image);
        if best.is_none_or(|current| {
            candidate.0 > current.0 || (candidate.0 == current.0 && candidate.1 > current.1)
        }) {
            best = Some(candidate);
        }
    }
    best.map(|(_, _, path)| path.clone())
}

fn classify_support(analysis: &WallpaperAnalysis) -> String {
    let conversion = &analysis.conversion;
    if analysis.project_type == "video" {
        return "video_project_unsupported".to_owned();
    }
    if analysis.project_type == "web" {
        return "web_unsupported".to_owned();
    }
    if conversion.status == "failed" {
        return "conversion_failed".to_owned();
    }
    if conversion.status == "no_package" {
        return "no_package".to_owned();
    }
    let has_image = conversion.recommended_image.is_some();
    let has_animated = !conversion.videos.is_empty() || !conversion.gifs.is_empty();
    match (has_image, has_animated) {
        (true, false) => "static_image".to_owned(),
        (true, true) => "static_image_partial".to_owned(),
        (false, true) => "video_gif_only".to_owned(),
        (false, false) => "conversion_failed".to_owned(),
    }
}

fn annotate_analysis(analysis: &mut WallpaperAnalysis) {
    if analysis.project_type == "video" {
        analysis
            .notes
            .push("wallpaper de vídeo: o PaperPC ainda não reproduz vídeo".to_owned());
    } else if analysis.project_type == "web" {
        analysis
            .notes
            .push("wallpaper web: requer runtime WebView/HTML não incluído".to_owned());
    } else if analysis.project_type == "application" {
        analysis
            .notes
            .push("wallpaper do tipo application: sem suporte de runtime".to_owned());
    } else if analysis.project_type == "scene" {
        analysis.notes.push(
            "cena Wallpaper Engine: imagens estáticas podem ser usadas; shaders .dxs, partículas, animações e áudio não são executados"
                .to_owned(),
        );
    }
    if analysis.supports_audio_processing {
        analysis
            .notes
            .push("project.json declara processamento de áudio (não suportado)".to_owned());
    }
    if analysis.supports_video {
        analysis
            .notes
            .push("project.json declara suporte de vídeo (não suportado)".to_owned());
    }
    if analysis.source_dxs_blobs > 0 {
        analysis.notes.push(format!(
            "{} blob(s) .dxs DXBC presentes no projecto; não são traduzidos nem executados pelo PaperPC",
            analysis.source_dxs_blobs
        ));
    }
    if analysis.extracted_glsl_sources > 0 {
        analysis.notes.push(format!(
            "{} fonte(s) GLSL .vert/.frag extraídas; a renderização de cenas/GLSL não está implementada",
            analysis.extracted_glsl_sources
        ));
    }
    if !analysis.conversion.gifs.is_empty() {
        analysis.notes.push(format!(
            "{} GIF(s) extraído(s) mas não reproduzido(s)",
            analysis.conversion.gifs.len()
        ));
    }
    if !analysis.conversion.videos.is_empty() {
        analysis.notes.push(format!(
            "{} vídeo(s) extraído(s) mas não reproduzido(s)",
            analysis.conversion.videos.len()
        ));
    }
    if let Some(recommended) = &analysis.conversion.recommended_image {
        let lower = recommended.to_string_lossy().to_ascii_lowercase();
        if lower.contains("mask") || lower.contains("particle") {
            analysis.notes.push(
                "o único candidato estático parece ser uma máscara/partícula; a cena original pode ser animada/vídeo"
                    .to_owned(),
            );
        }
    }
    analysis.render_support = classify_support(analysis);
}

fn build_analysis_from_manifest(
    project_dir: &Path,
    project_json: Option<PathBuf>,
    manifest: Option<&serde_json::Value>,
) -> Result<WallpaperAnalysis, String> {
    let (package, extra_packages) = find_packages(project_dir);
    let folder_name = project_dir
        .file_name()
        .and_then(|value| value.to_str())
        .unwrap_or("wallpaper")
        .to_owned();
    let mut analysis = WallpaperAnalysis {
        schema: ANALYSIS_SCHEMA,
        folder_name,
        project_dir: project_dir.to_path_buf(),
        project_json,
        package: package.clone(),
        extra_packages,
        title: None,
        project_type: "unknown".to_owned(),
        entry_file: None,
        preview: None,
        supports_audio_processing: false,
        supports_video: false,
        supports_video_flags: None,
        property_count: 0,
        property_types: BTreeMap::new(),
        property_names: Vec::new(),
        tags: Vec::new(),
        workshop_id: None,
        workshop_url: None,
        source_dxs_blobs: 0,
        extracted_glsl_sources: 0,
        render_support: String::new(),
        notes: Vec::new(),
        conversion: ConversionSummary {
            status: "no_package".to_owned(),
            output_dir: PathBuf::new(),
            images: Vec::new(),
            gifs: Vec::new(),
            videos: Vec::new(),
            other_files: 0,
            recommended_image: None,
            error: None,
        },
    };
    if let Some(manifest) = manifest {
        apply_project_manifest(&mut analysis, manifest);
    } else if analysis.project_json.is_some() {
        analysis
            .notes
            .push("project.json inválido; análise limitada aos ficheiros".to_owned());
    }
    if analysis.project_type == "unknown" {
        if let Some(entry) = &analysis.entry_file {
            let lower = entry.to_ascii_lowercase();
            if lower.ends_with(".mp4") || lower.ends_with(".webm") {
                analysis.project_type = "video".to_owned();
            } else if lower.ends_with(".html") {
                analysis.project_type = "web".to_owned();
            } else if lower.ends_with(".json") {
                analysis.project_type = "scene".to_owned();
            }
        }
    }
    Ok(analysis)
}

fn conversion_summary(report: &ConversionReport, status: &str) -> ConversionSummary {
    let recommended_image = pick_recommended_image(&report.images);
    ConversionSummary {
        status: status.to_owned(),
        output_dir: report.output_dir.clone(),
        images: report.images.clone(),
        gifs: report.gifs.clone(),
        videos: report.videos.clone(),
        other_files: report.other_files,
        recommended_image,
        error: None,
    }
}

fn analyze_project_with_output(
    project_dir: &Path,
    output_dir: &Path,
    force: bool,
) -> Result<(WallpaperAnalysis, bool), String> {
    let project_json_path = project_dir.join("project.json");
    let project_json = project_json_path
        .is_file()
        .then_some(project_json_path.clone());
    let (package, _extra) = find_packages(project_dir);
    let mut inputs = Vec::new();
    if project_json.is_some() {
        inputs.push(project_json_path.clone());
    }
    if let Some(package) = &package {
        inputs.push(package.clone());
    }
    let analysis_path = output_dir.join(ANALYSIS_FILE);
    if !force && is_up_to_date(&analysis_path, &inputs) {
        if let Ok(text) = std::fs::read_to_string(&analysis_path) {
            if let Ok(mut cached) = serde_json::from_str::<WallpaperAnalysis>(&text) {
                cached.conversion.status = "cached".to_owned();
                return Ok((cached, true));
            }
        }
    }

    let parsed = if let Some(path) = &project_json {
        match read_project_json(path) {
            Ok((manifest, _)) => (manifest, Vec::new()),
            Err(error) => (None, vec![error]),
        }
    } else {
        (None, Vec::new())
    };
    let mut analysis = build_analysis_from_manifest(project_dir, project_json, parsed.0.as_ref())?;
    analysis.notes.extend(parsed.1);

    let output_for_conversion = if output_dir.as_os_str().is_empty() {
        project_dir.to_path_buf()
    } else {
        output_dir.to_path_buf()
    };
    if let Some(package) = &analysis.package {
        match repkg::convert(package, &output_for_conversion) {
            Ok(report) => {
                analysis.conversion = conversion_summary(&report, "converted");
                if analysis.project_type == "unknown" {
                    if analysis.conversion.recommended_image.is_some() {
                        analysis.project_type = "scene".to_owned();
                    }
                }
            }
            Err(error) => {
                analysis.conversion = ConversionSummary {
                    status: "failed".to_owned(),
                    output_dir: output_for_conversion,
                    images: Vec::new(),
                    gifs: Vec::new(),
                    videos: Vec::new(),
                    other_files: 0,
                    recommended_image: None,
                    error: Some(error),
                };
            }
        }
    } else {
        let mut status = "no_package";
        if let Some(entry) = &analysis.entry_file {
            if analysis.project_dir.join(entry).is_file() {
                status = "unsupported";
            }
        }
        analysis.conversion.status = status.to_owned();
        analysis.conversion.output_dir = output_for_conversion.clone();
    }
    analysis.source_dxs_blobs = count_files_with_extensions(project_dir, &["dxs"]);
    analysis.extracted_glsl_sources =
        count_files_with_extensions(&analysis.conversion.output_dir, &["vert", "frag"]);
    annotate_analysis(&mut analysis);
    std::fs::create_dir_all(output_dir)
        .map_err(|error| format!("não foi possível criar '{}': {error}", output_dir.display()))?;
    let json = serde_json::to_string_pretty(&analysis)
        .map_err(|error| format!("não foi possível serializar análise: {error}"))?;
    std::fs::write(&analysis_path, json).map_err(|error| {
        format!(
            "não foi possível escrever '{}': {error}",
            analysis_path.display()
        )
    })?;
    Ok((analysis, false))
}

/// Analisa e converte um único projecto para uma pasta de saída explícita.
pub fn convert_project(
    project_dir: &Path,
    output_dir: &Path,
    force: bool,
) -> Result<WallpaperAnalysis, String> {
    let (analysis, _) = analyze_project_with_output(project_dir, output_dir, force)?;
    Ok(analysis)
}

/// Descobre projectos (pastas com `project.json` ou `.pkg`/`.tex`) recursivamente.
pub fn discover_projects(root: &Path) -> Result<Vec<PathBuf>, String> {
    if !root.is_dir() {
        return Err(format!("'{}' não é uma pasta", root.display()));
    }
    let mut found = Vec::new();
    let mut pending = vec![root.to_path_buf()];
    while let Some(directory) = pending.pop() {
        let has_project = directory.join("project.json").is_file();
        let (package, _) = find_packages(&directory);
        if has_project || package.is_some() {
            found.push(directory);
            continue;
        }
        let entries = std::fs::read_dir(&directory)
            .map_err(|error| format!("não foi possível ler '{}': {error}", directory.display()))?;
        let mut children: Vec<PathBuf> = entries
            .flatten()
            .filter_map(|entry| {
                entry
                    .file_type()
                    .ok()
                    .filter(|kind| kind.is_dir())
                    .map(|_| entry.path())
            })
            .collect();
        children.sort();
        children.reverse();
        pending.extend(children);
    }
    found.sort();
    Ok(found)
}

/// Converte e analisa todos os projectos encontrados abaixo de `root`.
pub fn convert_library(
    root: &Path,
    output_root: &Path,
    force: bool,
) -> Result<LibraryReport, String> {
    let root = std::fs::canonicalize(root)
        .map_err(|error| format!("não foi possível resolver '{}': {error}", root.display()))?;
    let projects = discover_projects(&root)?;
    if projects.is_empty() {
        return Err(format!(
            "nenhum projecto (project.json ou .pkg/.tex) encontrado em '{}'",
            root.display()
        ));
    }
    std::fs::create_dir_all(output_root).map_err(|error| {
        format!(
            "não foi possível criar '{}': {error}",
            output_root.display()
        )
    })?;
    let mut report = LibraryReport {
        schema: ANALYSIS_SCHEMA,
        root: root.clone(),
        output_root: output_root.to_path_buf(),
        generated_unix_secs: SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs(),
        total: projects.len(),
        converted: 0,
        cached: 0,
        failed: 0,
        project_types: BTreeMap::new(),
        render_support: BTreeMap::new(),
        wallpapers: Vec::new(),
    };
    for project_dir in projects {
        let relative = relative_output_dir(&root, &project_dir)?;
        let output_dir = output_root.join(relative);
        match analyze_project_with_output(&project_dir, &output_dir, force) {
            Ok((analysis, cached)) => {
                if cached {
                    report.cached += 1;
                } else if analysis.conversion.status == "failed" {
                    report.failed += 1;
                } else {
                    report.converted += 1;
                }
                *report
                    .project_types
                    .entry(analysis.project_type.clone())
                    .or_default() += 1;
                *report
                    .render_support
                    .entry(analysis.render_support.clone())
                    .or_default() += 1;
                report.wallpapers.push(analysis);
            }
            Err(error) => {
                report.failed += 1;
                let folder_name = project_dir
                    .file_name()
                    .and_then(|value| value.to_str())
                    .unwrap_or("wallpaper")
                    .to_owned();
                let mut analysis = build_analysis_from_manifest(&project_dir, None, None)?;
                analysis.folder_name = folder_name;
                analysis.conversion.status = "failed".to_owned();
                analysis.conversion.error = Some(error);
                analysis.conversion.output_dir = output_dir.clone();
                annotate_analysis(&mut analysis);
                *report
                    .project_types
                    .entry(analysis.project_type.clone())
                    .or_default() += 1;
                *report
                    .render_support
                    .entry(analysis.render_support.clone())
                    .or_default() += 1;
                report.wallpapers.push(analysis);
            }
        }
    }
    let json = serde_json::to_string_pretty(&report)
        .map_err(|error| format!("não foi possível serializar relatório: {error}"))?;
    std::fs::write(output_root.join(SUMMARY_FILE), json).map_err(|error| {
        format!(
            "não foi possível escrever '{}': {error}",
            output_root.join(SUMMARY_FILE).display()
        )
    })?;
    Ok(report)
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    fn temp_dir(name: &str) -> PathBuf {
        let path = std::env::temp_dir().join(format!(
            "paperpc-library-{name}-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(SystemTime::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        fs::create_dir_all(&path).unwrap();
        path
    }

    #[test]
    fn discovers_nested_projects_and_skips_resource_subdirs() {
        let root = temp_dir("discover");
        let project_a = root.join("pack").join("A");
        let project_b = root.join("B");
        fs::create_dir_all(&project_a).unwrap();
        fs::create_dir_all(&project_b).unwrap();
        fs::write(project_a.join("project.json"), "{}").unwrap();
        fs::write(project_a.join("scene.pkg"), b"not really").unwrap();
        fs::create_dir_all(project_a.join("nested")).unwrap();
        fs::write(project_b.join("other.pkg"), b"x").unwrap();
        assert_eq!(
            discover_projects(&root).unwrap(),
            vec![project_b, project_a]
        );
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn extracts_project_json_analysis_fields() {
        let root = temp_dir("manifest");
        let project = root.join("MyWallpaper");
        fs::create_dir_all(&project).unwrap();
        let manifest = r#"{
            "title": "Teste",
            "type": "Scene",
            "file": "scene.json",
            "preview": "preview.gif",
            "tags": ["Anime", "Music"],
            "workshopid": "123",
            "workshopurl": "steam://url/CommunityFilePage/123",
            "general": {
                "supportsaudioprocessing": true,
                "supportsvideo": true,
                "supportsvideoflags": 2,
                "properties": {
                    "blur": {"type": "combo", "value": "2"},
                    "intro": {"type": "bool", "value": true},
                    "texture": {"type": "scenecolor", "value": ""}
                }
            }
        }"#;
        fs::write(project.join("project.json"), manifest).unwrap();
        let path = project.join("project.json");
        let (value, errors) = read_project_json(&path).unwrap();
        assert!(errors.is_empty());
        let mut analysis =
            build_analysis_from_manifest(&project, Some(path), value.as_ref()).unwrap();
        assert_eq!(analysis.title.as_deref(), Some("Teste"));
        assert_eq!(analysis.project_type, "scene");
        assert_eq!(analysis.entry_file.as_deref(), Some("scene.json"));
        assert_eq!(analysis.preview.as_deref(), Some("preview.gif"));
        assert!(analysis.supports_audio_processing);
        assert!(analysis.supports_video);
        assert_eq!(analysis.supports_video_flags, Some(2));
        assert_eq!(analysis.property_count, 3);
        assert_eq!(analysis.property_types.get("combo"), Some(&1));
        assert_eq!(analysis.property_types.get("bool"), Some(&1));
        assert_eq!(analysis.tags, vec!["Anime", "Music"]);
        assert_eq!(analysis.workshop_id.as_deref(), Some("123"));
        assert_eq!(analysis.conversion.status, "no_package");
        annotate_analysis(&mut analysis);
        assert_eq!(analysis.render_support, "no_package");
        assert!(analysis.notes.iter().any(|note| note.contains("áudio")));
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn classifies_video_and_web_projects_without_conversion() {
        let root = temp_dir("types");
        let video = root.join("Video");
        let web = root.join("Web");
        fs::create_dir_all(&video).unwrap();
        fs::create_dir_all(&web).unwrap();
        fs::write(
            video.join("project.json"),
            r#"{"type":"video","file":"wallpaper.mp4","title":"V"}"#,
        )
        .unwrap();
        fs::write(
            web.join("project.json"),
            r#"{"type":"web","file":"index.html","title":"W"}"#,
        )
        .unwrap();
        let report = convert_library(&root, &root.join("out"), false).unwrap();
        assert_eq!(report.total, 2);
        assert_eq!(report.failed, 0);
        assert_eq!(report.project_types.get("video"), Some(&1));
        assert_eq!(report.project_types.get("web"), Some(&1));
        assert!(report
            .wallpapers
            .iter()
            .any(|item| item.render_support == "video_project_unsupported"));
        assert!(report
            .wallpapers
            .iter()
            .any(|item| item.render_support == "web_unsupported"));
        let summary = fs::read_to_string(root.join("out").join(SUMMARY_FILE)).unwrap();
        assert!(summary.contains("video_project_unsupported"));
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn counts_dxs_blobs_and_extracted_glsl_sources() {
        let root = temp_dir("shaders");
        let project = root.join("project");
        let output = root.join("output");
        let blobs = project.join("shaders").join("blobsSM40");
        let shaders = output.join("shaders").join("workshop").join("1");
        fs::create_dir_all(&blobs).unwrap();
        fs::create_dir_all(&shaders).unwrap();
        fs::write(blobs.join("a.dxs"), b"x").unwrap();
        fs::write(blobs.join("b.DXS"), b"x").unwrap();
        fs::write(blobs.join("ignored.txt"), b"x").unwrap();
        fs::write(shaders.join("x.frag"), b"x").unwrap();
        fs::write(shaders.join("x.vert"), b"x").unwrap();
        fs::write(shaders.join("x.h"), b"x").unwrap();
        assert_eq!(count_files_with_extensions(&project, &["dxs"]), 2);
        assert_eq!(count_files_with_extensions(&output, &["vert", "frag"]), 2);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn recommends_large_background_over_masks() {
        let root = temp_dir("recommend");
        let mask = root
            .join("materials")
            .join("masks")
            .join("opacity_mask.png");
        let background = root.join("materials").join("背景.png");
        fs::create_dir_all(mask.parent().unwrap()).unwrap();
        fs::create_dir_all(background.parent().unwrap()).unwrap();
        fs::write(&mask, vec![0u8; 100]).unwrap();
        fs::write(&background, vec![0u8; 10]).unwrap();
        assert_eq!(
            pick_recommended_image(&[mask.clone(), background.clone()]),
            Some(background)
        );
        let _ = fs::remove_dir_all(&root);
    }
}
