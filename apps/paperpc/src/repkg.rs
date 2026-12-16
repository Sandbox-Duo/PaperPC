//! Integração opcional com RePKG como CLI externo local.
//!
//! RePKG (licença MIT, formato `scene.pkg`/`.tex` obtido por engenharia
//! reversa independente do PaperPC) não é distribuído nem guardado neste
//! repositório. O utilizador instala-o localmente e invoca-o explicitamente;
//! o processo corre isolado num Job Object com tempo e memória limitados.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use paperpc_platform_windows::{run_isolated, ProcessLimits};

pub const REPKG_EXE_ENV: &str = "PAPERPC_REPKG_EXE";
pub const REPKG_EXE_NAME: &str = "RePKG.exe";
const CONVERSION_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(300);
const CONVERSION_MEMORY_BYTES: usize = 1024 * 1024 * 1024;

/// Resultado de uma conversão RePKG, com os ficheiros produzidos classificados.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConversionReport {
    pub output_dir: PathBuf,
    pub images: Vec<PathBuf>,
    pub gifs: Vec<PathBuf>,
    pub videos: Vec<PathBuf>,
    pub other_files: usize,
    pub log_tail: String,
}

impl ConversionReport {
    pub fn summary(&self) -> String {
        format!(
            "{} imagem(ns) estática(s) (PNG/BMP/JPG), {} GIF(s), {} vídeo(s) (MP4/WebM), {} outro(s) ficheiro(s)",
            self.images.len(),
            self.gifs.len(),
            self.videos.len(),
            self.other_files
        )
    }
}

pub fn executable_path() -> Result<PathBuf, String> {
    resolve_executable_path(std::env::var_os(REPKG_EXE_ENV), std::env::var_os("APPDATA"))
}

fn resolve_executable_path(
    override_path: Option<OsString>,
    appdata: Option<OsString>,
) -> Result<PathBuf, String> {
    if let Some(path) = override_path {
        if path.is_empty() {
            return Err(format!("{REPKG_EXE_ENV} está vazio"));
        }
        return Ok(PathBuf::from(path));
    }
    let app_data = appdata.map(PathBuf::from).ok_or_else(|| {
        "APPDATA não está definido; não é possível localizar ferramentas".to_owned()
    })?;
    Ok(app_data
        .join("PaperPC")
        .join("tools")
        .join("repkg")
        .join(REPKG_EXE_NAME))
}

fn safe_component(value: &str, fallback: &str) -> String {
    let filtered: String = value
        .chars()
        .map(|character| {
            if character.is_ascii_alphanumeric() || matches!(character, '-' | '_') {
                character
            } else {
                '_'
            }
        })
        .collect();
    let trimmed = filtered.trim_matches('_');
    if trimmed.is_empty() {
        fallback.to_owned()
    } else {
        trimmed.to_owned()
    }
}

fn safe_stem(input: &Path) -> String {
    let stem = input
        .file_stem()
        .and_then(|value| value.to_str())
        .unwrap_or("wallpaper");
    safe_component(stem, "wallpaper")
}

fn default_output_dir_with(
    input: &Path,
    local_app_data: Option<OsString>,
) -> Result<PathBuf, String> {
    let stem = safe_stem(input);
    let parent = input
        .parent()
        .and_then(Path::file_name)
        .and_then(|value| value.to_str())
        .map(|value| safe_component(value, "wallpapers"));
    let base = local_app_data
        .map(PathBuf::from)
        .ok_or_else(|| "LOCALAPPDATA não está definido; indica --output".to_owned())?;
    let root = base.join("PaperPC").join("converted");
    Ok(match parent {
        Some(parent) => root.join(parent).join(stem),
        None => root.join(stem),
    })
}

/// Pasta de saída predefinida para a conversão (fora do repositório).
pub fn default_output_dir(input: &Path) -> Result<PathBuf, String> {
    default_output_dir_with(input, std::env::var_os("LOCALAPPDATA"))
}

/// Raiz de saída para conversão em lote de uma pasta de wallpapers.
pub fn default_library_output_root() -> Result<PathBuf, String> {
    let base = std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .ok_or_else(|| "LOCALAPPDATA não está definido; indica --output".to_owned())?;
    Ok(base.join("PaperPC").join("library"))
}

fn tail(text: &str, max_chars: usize) -> String {
    let chars: Vec<char> = text.chars().collect();
    if chars.len() <= max_chars {
        text.trim().to_owned()
    } else {
        let start = chars.len() - max_chars;
        format!("…{}", chars[start..].iter().collect::<String>())
    }
}

fn collect_files(directory: &Path) -> Result<Vec<PathBuf>, String> {
    let mut files = Vec::new();
    let mut pending = vec![directory.to_path_buf()];
    while let Some(current) = pending.pop() {
        let entries = std::fs::read_dir(&current)
            .map_err(|error| format!("não foi possível ler '{}': {error}", current.display()))?;
        for entry in entries {
            let entry = entry
                .map_err(|error| format!("erro ao listar '{}': {error}", current.display()))?;
            let file_type = entry.file_type().map_err(|error| {
                format!("erro ao inspecionar '{}': {error}", entry.path().display())
            })?;
            if file_type.is_dir() {
                pending.push(entry.path());
            } else if file_type.is_file() {
                files.push(entry.path());
            }
        }
    }
    files.sort();
    Ok(files)
}

fn classify_files(files: Vec<PathBuf>) -> (Vec<PathBuf>, Vec<PathBuf>, Vec<PathBuf>, usize) {
    let mut images = Vec::new();
    let mut gifs = Vec::new();
    let mut videos = Vec::new();
    let mut other_files = 0;
    for path in files {
        let extension = path
            .extension()
            .and_then(|value| value.to_str())
            .map(str::to_ascii_lowercase)
            .unwrap_or_default();
        match extension.as_str() {
            "png" | "bmp" | "jpg" | "jpeg" => images.push(path),
            "gif" => gifs.push(path),
            "mp4" | "webm" => videos.push(path),
            _ => other_files += 1,
        }
    }
    (images, gifs, videos, other_files)
}

/// Converte um `.pkg` ou `.tex` com o RePKG local, num Job Object isolado.
pub fn convert(input: &Path, output_dir: &Path) -> Result<ConversionReport, String> {
    let extension = input
        .extension()
        .and_then(|value| value.to_str())
        .map(str::to_ascii_lowercase)
        .unwrap_or_default();
    if !matches!(extension.as_str(), "pkg" | "tex") {
        return Err("a conversão aceita apenas ficheiros .pkg ou .tex".to_owned());
    }
    if !input.is_file() {
        return Err(format!("ficheiro não encontrado: '{}'", input.display()));
    }
    let executable = executable_path()?;
    if !executable.is_file() {
        return Err(format!(
            "RePKG não está instalado em '{}'. Instala-o localmente com scripts\\install-repkg-local.ps1 ou define {REPKG_EXE_ENV}.",
            executable.display()
        ));
    }
    let executable = std::fs::canonicalize(&executable).map_err(|error| {
        format!(
            "não foi possível resolver '{}': {error}",
            executable.display()
        )
    })?;
    let input = std::fs::canonicalize(input)
        .map_err(|error| format!("não foi possível resolver '{}': {error}", input.display()))?;
    std::fs::create_dir_all(output_dir)
        .map_err(|error| format!("não foi possível criar '{}': {error}", output_dir.display()))?;

    let input_text = input
        .to_str()
        .ok_or_else(|| "o caminho de entrada não é UTF-8 válido".to_owned())?;
    let output_text = output_dir
        .to_str()
        .ok_or_else(|| "o caminho de saída não é UTF-8 válido".to_owned())?;
    let args = [
        "extract",
        "--overwrite",
        "--output",
        output_text,
        input_text,
    ];

    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let log_path =
        std::env::temp_dir().join(format!("paperpc-repkg-{}-{nonce}.log", std::process::id()));
    let run = run_isolated(
        &executable,
        &args,
        &log_path,
        ProcessLimits {
            timeout: CONVERSION_TIMEOUT,
            job_memory_bytes: CONVERSION_MEMORY_BYTES,
        },
    );
    let _ = std::fs::remove_file(&log_path);
    let run = run.map_err(|error| format!("falha ao executar RePKG: {error}"))?;
    let log_tail = tail(&run.output, 1600);
    if run.exit_code != Some(0) {
        return Err(format!(
            "RePKG terminou com código {:?}: {}",
            run.exit_code, log_tail
        ));
    }

    let files = collect_files(output_dir)?;
    if files.is_empty() {
        return Err(format!(
            "RePKG não produziu ficheiros em '{}': {log_tail}",
            output_dir.display()
        ));
    }
    let (images, gifs, videos, other_files) = classify_files(files);
    Ok(ConversionReport {
        output_dir: output_dir.to_path_buf(),
        images,
        gifs,
        videos,
        other_files,
        log_tail,
    })
}

#[cfg(test)]
mod tests {
    use std::ffi::OsString;
    use std::path::{Path, PathBuf};

    use super::{
        classify_files, default_output_dir_with, resolve_executable_path, safe_stem, REPKG_EXE_ENV,
    };

    #[test]
    fn override_takes_precedence_over_appdata() {
        let path = resolve_executable_path(
            Some(OsString::from(r"C:\tools\RePKG.exe")),
            Some(OsString::from(r"C:\Users\test\AppData\Roaming")),
        )
        .expect("override deve ser aceite");
        assert_eq!(path, PathBuf::from(r"C:\tools\RePKG.exe"));
    }

    #[test]
    fn empty_override_is_rejected() {
        let error = resolve_executable_path(Some(OsString::new()), Some(OsString::from("C:\\x")))
            .expect_err("override vazio deve falhar");
        assert!(error.contains(REPKG_EXE_ENV));
    }

    #[test]
    fn default_path_uses_appdata_tools_directory() {
        let path =
            resolve_executable_path(None, Some(OsString::from(r"C:\Users\test\AppData\Roaming")))
                .expect("APPDATA deve funcionar");
        assert_eq!(
            path,
            PathBuf::from(r"C:\Users\test\AppData\Roaming")
                .join("PaperPC")
                .join("tools")
                .join("repkg")
                .join("RePKG.exe")
        );
    }

    #[test]
    fn output_directory_is_sanitized_and_outside_repo() {
        let input = Path::new(r"C:\Users\test\Downloads\wallpapers\TESTE 1\scene.pkg");
        assert_eq!(safe_stem(input), "scene");
        let output =
            default_output_dir_with(input, Some(OsString::from(r"C:\Users\test\AppData\Local")))
                .expect("LOCALAPPDATA deve definir a pasta de saída");
        assert_eq!(
            output,
            PathBuf::from(r"C:\Users\test\AppData\Local")
                .join("PaperPC")
                .join("converted")
                .join("TESTE_1")
                .join("scene")
        );
        assert_eq!(safe_stem(Path::new("!!!.pkg")), "wallpaper");
    }

    #[test]
    fn classifies_repkg_outputs() {
        let files = vec![
            PathBuf::from("a.png"),
            PathBuf::from("b.GIF"),
            PathBuf::from("c.mp4"),
            PathBuf::from("d.tex"),
            PathBuf::from("e.bmp"),
            PathBuf::from("f.json"),
        ];
        let (images, gifs, videos, other) = classify_files(files);
        assert_eq!(images.len(), 2);
        assert_eq!(gifs.len(), 1);
        assert_eq!(videos.len(), 1);
        assert_eq!(other, 2);
    }

    #[test]
    fn rejects_non_pkg_inputs_without_starting_a_process() {
        let error = super::convert(Path::new("image.bmp"), Path::new("out"))
            .expect_err("extensão inválida deve falhar antes do processo");
        assert!(error.contains(".pkg"));
    }
}
