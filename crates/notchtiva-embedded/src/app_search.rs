use base64::Engine;
use serde::Serialize;
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

const MAX_SCAN_ENTRIES: usize = 12_000;
const MAX_RESULTS: usize = 12;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SearchSources {
    pub desktop: bool,
    pub program_files: bool,
    pub c_root: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct ApplicationSearchResult {
    pub name: String,
    pub path: String,
    pub source: String,
    pub icon_data_url: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ApplicationSearchResponse {
    pub results: Vec<ApplicationSearchResult>,
    pub warnings: Vec<String>,
}

#[derive(Default)]
pub struct ApplicationSearchIndex {
    cached: Mutex<Option<CachedIndex>>,
}

struct CachedIndex {
    sources: SearchSources,
    entries: Vec<IndexedApplication>,
    warnings: Vec<String>,
}

#[derive(Clone)]
struct IndexedApplication {
    name: String,
    path: PathBuf,
    source: &'static str,
}

impl ApplicationSearchIndex {
    pub fn search(
        &self,
        query: &str,
        sources: SearchSources,
        refresh: bool,
    ) -> Result<ApplicationSearchResponse, String> {
        let query = query.trim();
        if query.len() > 128 {
            return Err("A pesquisa não pode exceder 128 caracteres.".to_owned());
        }

        let mut cached = self.cached.lock().map_err(|error| error.to_string())?;
        if refresh || cached.as_ref().is_none_or(|index| index.sources != sources) {
            *cached = Some(build_index(sources));
        }

        let index = cached
            .as_ref()
            .ok_or_else(|| "Não foi possível preparar o índice de aplicações.".to_owned())?;
        let needle = query.to_lowercase();
        let mut matches: Vec<_> = index
            .entries
            .iter()
            .filter(|entry| {
                entry.name.to_lowercase().contains(&needle)
                    || entry
                        .path
                        .to_string_lossy()
                        .to_lowercase()
                        .contains(&needle)
            })
            .cloned()
            .collect();
        matches.sort_by(|left, right| {
            let left_name = left.name.to_lowercase();
            let right_name = right.name.to_lowercase();
            (!left_name.starts_with(&needle))
                .cmp(&(!right_name.starts_with(&needle)))
                .then_with(|| left_name.cmp(&right_name))
        });

        let results = matches
            .into_iter()
            .take(MAX_RESULTS)
            .map(|entry| ApplicationSearchResult {
                name: entry.name,
                path: entry.path.to_string_lossy().into_owned(),
                source: entry.source.to_owned(),
                icon_data_url: file_icon_data_url(&entry.path),
            })
            .collect();

        Ok(ApplicationSearchResponse {
            results,
            warnings: index.warnings.clone(),
        })
    }
}

fn build_index(sources: SearchSources) -> CachedIndex {
    let mut entries = Vec::new();
    let mut warnings = Vec::new();
    if !sources.desktop && !sources.program_files && !sources.c_root {
        warnings.push("Active pelo menos uma localização de pesquisa nas opções Lua.".to_owned());
    }

    #[cfg(target_os = "windows")]
    {
        if sources.desktop {
            if let Some(desktop) = windows_desktop_path() {
                let mut remaining = MAX_SCAN_ENTRIES;
                scan_root(
                    &desktop,
                    "Desktop",
                    true,
                    &mut remaining,
                    &mut entries,
                    &mut warnings,
                );
            } else {
                warnings.push("Não foi possível localizar o Ambiente de Trabalho.".to_owned());
            }
        }
        if sources.program_files {
            for variable in ["ProgramFiles", "ProgramFiles(x86)"] {
                if let Some(root) = std::env::var_os(variable).map(PathBuf::from) {
                    if root.exists() {
                        let mut remaining = MAX_SCAN_ENTRIES;
                        scan_root(
                            &root,
                            "Program Files",
                            true,
                            &mut remaining,
                            &mut entries,
                            &mut warnings,
                        );
                    }
                }
            }
        }
        if sources.c_root {
            let mut remaining = MAX_SCAN_ENTRIES;
            scan_root(
                Path::new(r"C:\"),
                "C:\\",
                false,
                &mut remaining,
                &mut entries,
                &mut warnings,
            );
        }
    }

    #[cfg(not(target_os = "windows"))]
    if sources.desktop || sources.program_files || sources.c_root {
        warnings.push("A pesquisa de aplicações está disponível apenas no Windows.".to_owned());
    }

    CachedIndex {
        sources,
        entries,
        warnings,
    }
}

#[cfg(target_os = "windows")]
fn windows_desktop_path() -> Option<PathBuf> {
    use windows::Win32::System::Com::CoTaskMemFree;
    use windows::Win32::UI::Shell::{FOLDERID_Desktop, SHGetKnownFolderPath, KNOWN_FOLDER_FLAG};

    let path = unsafe { SHGetKnownFolderPath(&FOLDERID_Desktop, KNOWN_FOLDER_FLAG(0), None).ok()? };
    let value = unsafe { path.to_string().ok()? };
    unsafe { CoTaskMemFree(Some(path.0.cast())) };
    Some(PathBuf::from(value))
}

fn scan_root(
    root: &Path,
    source: &'static str,
    recursive: bool,
    remaining: &mut usize,
    entries: &mut Vec<IndexedApplication>,
    warnings: &mut Vec<String>,
) {
    let Ok(root) = root.canonicalize() else {
        if warnings.len() < 4 {
            warnings.push(format!("Não foi possível aceder a {}.", root.display()));
        }
        return;
    };
    let mut pending = VecDeque::from([root.clone()]);

    while let Some(directory) = pending.pop_front() {
        let read_dir = match std::fs::read_dir(&directory) {
            Ok(read_dir) => read_dir,
            Err(error) => {
                if warnings.len() < 4 {
                    warnings.push(format!(
                        "Não foi possível ler {}: {error}",
                        directory.display()
                    ));
                }
                continue;
            }
        };

        for item in read_dir {
            if *remaining == 0 {
                if warnings.len() < 4 {
                    warnings.push(
                        "A pesquisa atingiu o limite de itens; actualize para tentar novamente."
                            .to_owned(),
                    );
                }
                return;
            }
            *remaining -= 1;

            let Ok(item) = item else {
                continue;
            };
            let path = item.path();
            let Ok(file_type) = item.file_type() else {
                continue;
            };
            if file_type.is_symlink() {
                continue;
            }
            if file_type.is_dir() {
                if recursive && is_within_root(&root, &path) {
                    pending.push_back(path);
                }
                continue;
            }
            if !file_type.is_file() || !is_application_file(&path) {
                continue;
            }

            let Ok(path) = path.canonicalize() else {
                continue;
            };
            if !is_within_root(&root, &path) {
                continue;
            }
            let Some(name) = path.file_stem().and_then(|name| name.to_str()) else {
                continue;
            };
            entries.push(IndexedApplication {
                name: name.to_owned(),
                path,
                source,
            });
        }
    }
}

fn is_application_file(path: &Path) -> bool {
    path.extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| {
            extension.eq_ignore_ascii_case("exe") || extension.eq_ignore_ascii_case("lnk")
        })
}

fn is_within_root(root: &Path, path: &Path) -> bool {
    let root = root.to_string_lossy().replace('/', "\\");
    let path_text = path.to_string_lossy().replace('/', "\\");
    let root = root.trim_end_matches('\\');
    path_text.eq_ignore_ascii_case(root)
        || path_text
            .get(..root.len())
            .is_some_and(|prefix| prefix.eq_ignore_ascii_case(root))
            && path_text.as_bytes().get(root.len()) == Some(&b'\\')
}

pub fn validate_target(target: &str) -> Result<PathBuf, String> {
    #[cfg(target_os = "windows")]
    {
        let target = PathBuf::from(target)
            .canonicalize()
            .map_err(|error| format!("A aplicação já não está acessível: {error}"))?;
        if !is_application_file(&target) {
            return Err("O caminho não corresponde a um executável ou atalho.".to_owned());
        }

        let mut allowed_roots = Vec::new();
        if let Some(desktop) = windows_desktop_path() {
            allowed_roots.push(desktop);
        }
        for variable in ["ProgramFiles", "ProgramFiles(x86)"] {
            if let Some(root) = std::env::var_os(variable).map(PathBuf::from) {
                allowed_roots.push(root);
            }
        }
        let c_root = PathBuf::from(r"C:\")
            .canonicalize()
            .map_err(|error| error.to_string())?;
        let allowed = allowed_roots
            .iter()
            .filter_map(|root| root.canonicalize().ok())
            .any(|root| is_within_root(&root, &target))
            || target
                .parent()
                .is_some_and(|parent| is_same_path(&c_root, parent));
        if allowed {
            Ok(target)
        } else {
            Err("O caminho está fora das pastas de pesquisa permitidas.".to_owned())
        }
    }

    #[cfg(not(target_os = "windows"))]
    {
        let _ = target;
        Err("A pesquisa de aplicações está disponível apenas no Windows.".to_owned())
    }
}

fn is_same_path(left: &Path, right: &Path) -> bool {
    left.to_string_lossy()
        .replace('/', "\\")
        .eq_ignore_ascii_case(&right.to_string_lossy().replace('/', "\\"))
}

#[cfg(target_os = "windows")]
fn file_icon_data_url(path: &Path) -> Option<String> {
    use image::{ImageFormat, RgbaImage};
    use std::io::Cursor;
    use std::os::windows::ffi::OsStrExt;
    use windows::core::PCWSTR;
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::Graphics::Gdi::{
        CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, SelectObject, BITMAPINFO,
        BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS, HDC, HGDIOBJ,
    };
    use windows::Win32::Storage::FileSystem::FILE_ATTRIBUTE_NORMAL;
    use windows::Win32::UI::Shell::{SHGetFileInfoW, SHFILEINFOW, SHGFI_ICON, SHGFI_SMALLICON};
    use windows::Win32::UI::WindowsAndMessaging::{DestroyIcon, DrawIconEx, DI_NORMAL};

    let path_wide: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
    let mut file_info = SHFILEINFOW::default();
    let result = unsafe {
        SHGetFileInfoW(
            PCWSTR(path_wide.as_ptr()),
            FILE_ATTRIBUTE_NORMAL,
            Some(&mut file_info),
            std::mem::size_of::<SHFILEINFOW>() as u32,
            SHGFI_ICON | SHGFI_SMALLICON,
        )
    };
    if result == 0 || file_info.hIcon.is_invalid() {
        return None;
    }

    let icon = file_info.hIcon;
    let dc = unsafe { CreateCompatibleDC(HDC::default()) };
    if dc.is_invalid() {
        let _ = unsafe { DestroyIcon(icon) };
        return None;
    }

    let mut bitmap_info = BITMAPINFO::default();
    bitmap_info.bmiHeader = BITMAPINFOHEADER {
        biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
        biWidth: 32,
        biHeight: -32,
        biPlanes: 1,
        biBitCount: 32,
        biCompression: BI_RGB.0,
        ..Default::default()
    };
    let mut pixels = std::ptr::null_mut();
    let bitmap = unsafe {
        CreateDIBSection(
            dc,
            &bitmap_info,
            DIB_RGB_COLORS,
            &mut pixels,
            HANDLE::default(),
            0,
        )
    };
    let Ok(bitmap) = bitmap else {
        unsafe {
            let _ = DeleteDC(dc);
            let _ = DestroyIcon(icon);
        }
        return None;
    };
    if pixels.is_null() {
        unsafe {
            let _ = DeleteObject(HGDIOBJ(bitmap.0));
            let _ = DeleteDC(dc);
            let _ = DestroyIcon(icon);
        }
        return None;
    }

    let previous = unsafe { SelectObject(dc, HGDIOBJ(bitmap.0)) };
    let draw_result = unsafe { DrawIconEx(dc, 0, 0, icon, 32, 32, 0, None, DI_NORMAL) };
    let raw = unsafe { std::slice::from_raw_parts(pixels.cast::<u8>(), 32 * 32 * 4) };
    let mut rgba = raw.to_vec();
    for pixel in rgba.chunks_exact_mut(4) {
        pixel.swap(0, 2);
    }

    unsafe {
        let _ = SelectObject(dc, previous);
        let _ = DeleteObject(HGDIOBJ(bitmap.0));
        let _ = DeleteDC(dc);
        let _ = DestroyIcon(icon);
    }
    draw_result.ok()?;

    let image = RgbaImage::from_raw(32, 32, rgba)?;
    let mut png = Cursor::new(Vec::new());
    image::DynamicImage::ImageRgba8(image)
        .write_to(&mut png, ImageFormat::Png)
        .ok()?;
    Some(format!(
        "data:image/png;base64,{}",
        base64::engine::general_purpose::STANDARD.encode(png.into_inner())
    ))
}

#[cfg(not(target_os = "windows"))]
fn file_icon_data_url(_path: &Path) -> Option<String> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn limits_query_and_results() {
        let index = ApplicationSearchIndex::default();
        let error = index
            .search(
                &"x".repeat(129),
                SearchSources {
                    desktop: false,
                    program_files: false,
                    c_root: false,
                },
                false,
            )
            .unwrap_err();
        assert!(error.contains("128"));
    }

    #[test]
    fn only_executables_and_shortcuts_are_indexed() {
        assert!(is_application_file(Path::new("app.exe")));
        assert!(is_application_file(Path::new("app.lnk")));
        assert!(!is_application_file(Path::new("app.dll")));
        assert!(!is_application_file(Path::new("app.txt")));
    }

    #[test]
    fn non_recursive_roots_only_index_direct_files() {
        let unique = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root = std::env::temp_dir().join(format!("paperpc-app-search-{unique}"));
        let nested = root.join("nested");
        std::fs::create_dir_all(&nested).unwrap();
        std::fs::write(root.join("direct.exe"), []).unwrap();
        std::fs::write(nested.join("nested.exe"), []).unwrap();
        let mut entries = Vec::new();
        let mut warnings = Vec::new();
        let mut remaining = 20;

        scan_root(
            &root,
            "C:\\",
            false,
            &mut remaining,
            &mut entries,
            &mut warnings,
        );

        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].name, "direct");
        assert!(warnings.is_empty());
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn root_matching_rejects_sibling_prefixes() {
        assert!(is_within_root(
            Path::new(r"C:\Program Files"),
            Path::new(r"C:\Program Files\Example\app.exe")
        ));
        assert!(!is_within_root(
            Path::new(r"C:\Program Files"),
            Path::new(r"C:\Program Files Backup\app.exe")
        ));
    }
}
