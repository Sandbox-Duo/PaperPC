//! Deteção read-only de uma instalação Windhawk.
//!
//! Este módulo apenas lê ficheiros (`windhawk.ini`) e localiza caminhos;
//! não executa processos, não escreve no registo e não eleva privilégios.

#![allow(dead_code)]

use std::path::{Path, PathBuf};

/// Valores relevantes da secção `[Storage]` de `windhawk.ini`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct WindhawkIni {
    pub portable: bool,
    pub app_data_path: Option<String>,
    pub engine_path: Option<String>,
    pub registry_key: Option<String>,
    pub compiler_path: Option<String>,
    pub ui_path: Option<String>,
}

/// Interpreta o texto de `windhawk.ini`.
///
/// O parser é minimalista: só considera a secção `[Storage]`, aceita nomes de
/// secção/chave sem distinguir maiúsculas/minúsculas, ignora linhas vazias e
/// comentários iniciados por `;` ou `#`, e remove aspas envolventes dos valores.
pub fn parse_windhawk_ini(text: &str) -> WindhawkIni {
    let mut ini = WindhawkIni::default();
    let mut in_storage = false;

    for raw_line in text.lines() {
        let line = raw_line.trim().trim_start_matches('\u{feff}').trim();
        if line.is_empty() || line.starts_with(';') || line.starts_with('#') {
            continue;
        }

        if line.starts_with('[') && line.ends_with(']') {
            let name = line[1..line.len() - 1].trim();
            in_storage = name.eq_ignore_ascii_case("Storage");
            continue;
        }

        if !in_storage {
            continue;
        }

        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        let key = key.trim();
        let value = unquote(value.trim());

        match key.to_ascii_lowercase().as_str() {
            "portable" => {
                ini.portable = match value.to_ascii_lowercase().as_str() {
                    "1" | "true" => true,
                    "0" | "false" | "" => false,
                    _ => ini.portable,
                };
            }
            "appdatapath" => ini.app_data_path = non_empty(value),
            "enginepath" => ini.engine_path = non_empty(value),
            "registrykey" => ini.registry_key = non_empty(value),
            "compilerpath" => ini.compiler_path = non_empty(value),
            "uipath" => ini.ui_path = non_empty(value),
            _ => {}
        }
    }

    ini
}

fn unquote(value: &str) -> &str {
    for quote in ['"', '\''] {
        if value.len() >= 2 && value.starts_with(quote) && value.ends_with(quote) {
            return &value[1..value.len() - 1];
        }
    }
    value
}

fn non_empty(value: &str) -> Option<String> {
    if value.is_empty() {
        None
    } else {
        Some(value.to_owned())
    }
}

/// Descodifica os bytes de `windhawk.ini`, detectando BOM UTF-16LE e UTF-8.
///
/// Sem BOM tenta UTF-8 estrito e, em caso de falha, usa Windows-1252 como
/// fallback. Devolve erro legível para UTF-16 inválido ou UTF-8 com BOM inválido.
pub fn decode_ini_bytes(bytes: &[u8]) -> Result<String, String> {
    if bytes.starts_with(&[0xFF, 0xFE]) {
        let payload = &bytes[2..];
        if payload.len() % 2 != 0 {
            return Err("windhawk.ini UTF-16LE com comprimento ímpar".to_owned());
        }
        let units: Vec<u16> = payload
            .chunks_exact(2)
            .map(|pair| u16::from_le_bytes([pair[0], pair[1]]))
            .collect();
        return String::from_utf16(&units)
            .map_err(|_| "windhawk.ini UTF-16LE com sequência inválida".to_owned());
    }

    if bytes.starts_with(&[0xEF, 0xBB, 0xBF]) {
        return String::from_utf8(bytes[3..].to_vec())
            .map_err(|_| "windhawk.ini UTF-8 com BOM inválido".to_owned());
    }

    match String::from_utf8(bytes.to_vec()) {
        Ok(text) => Ok(text),
        Err(_) => Ok(decode_windows_1252(bytes)),
    }
}

fn decode_windows_1252(bytes: &[u8]) -> String {
    const EXTRA: [char; 32] = [
        '\u{20AC}', '\u{0081}', '\u{201A}', '\u{0192}', '\u{201E}', '\u{2026}', '\u{2020}',
        '\u{2021}', '\u{02C6}', '\u{2030}', '\u{0160}', '\u{2039}', '\u{0152}', '\u{008D}',
        '\u{017D}', '\u{008F}', '\u{0090}', '\u{2018}', '\u{2019}', '\u{201C}', '\u{201D}',
        '\u{2022}', '\u{2013}', '\u{2014}', '\u{02DC}', '\u{2122}', '\u{0161}', '\u{203A}',
        '\u{0153}', '\u{009D}', '\u{017E}', '\u{0178}',
    ];
    bytes
        .iter()
        .map(|&byte| {
            if (0x80..=0x9F).contains(&byte) {
                EXTRA[(byte - 0x80) as usize]
            } else {
                char::from(byte)
            }
        })
        .collect()
}

/// Lê `<root>\windhawk.ini` e devolve os valores da secção `[Storage]`.
///
/// As variáveis de ambiente `%VAR%` nos campos de caminho são expandidas.
pub fn read_windhawk_ini(root: &Path) -> Result<WindhawkIni, String> {
    let path = root.join("windhawk.ini");
    let bytes = std::fs::read(&path)
        .map_err(|error| format!("não foi possível ler '{}': {error}", path.display()))?;
    let text = decode_ini_bytes(&bytes)?;
    let mut ini = parse_windhawk_ini(&text);
    ini.app_data_path = ini.app_data_path.as_deref().map(expand_env_vars);
    ini.engine_path = ini.engine_path.as_deref().map(expand_env_vars);
    ini.registry_key = ini.registry_key.as_deref().map(expand_env_vars);
    ini.compiler_path = ini.compiler_path.as_deref().map(expand_env_vars);
    ini.ui_path = ini.ui_path.as_deref().map(expand_env_vars);
    Ok(ini)
}

/// Expande referências `%VAR%` usando o ambiente do processo.
///
/// Se a variável não existir, a referência é mantida tal como está.
pub fn expand_env_vars(value: &str) -> String {
    let mut result = String::with_capacity(value.len());
    let mut rest = value;
    while let Some(start) = rest.find('%') {
        result.push_str(&rest[..start]);
        let after = &rest[start + 1..];
        match after.find('%') {
            Some(end) if end > 0 => {
                let name = &after[..end];
                match std::env::var(name) {
                    Ok(expanded) => result.push_str(&expanded),
                    Err(_) => {
                        result.push('%');
                        result.push_str(name);
                        result.push('%');
                    }
                }
                rest = &after[end + 1..];
            }
            _ => {
                result.push('%');
                rest = after;
            }
        }
    }
    result.push_str(rest);
    result
}

/// Um diretório é uma raiz Windhawk válida se contiver `windhawk.ini`.
pub fn is_windhawk_root(root: &Path) -> bool {
    root.join("windhawk.ini").is_file()
}

/// Localiza `windhawk-cli.exe` na raiz, sem o executar.
pub fn locate_cli(root: &Path) -> Option<PathBuf> {
    let candidate = root.join("windhawk-cli.exe");
    candidate.is_file().then_some(candidate)
}

/// Estado da deteção de uma instalação Windhawk.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WindhawkStatus {
    NotInstalled,
    Installed {
        root: PathBuf,
        portable: bool,
        cli_available: bool,
        app_data_path: Option<PathBuf>,
        registry_key: Option<String>,
        ini: WindhawkIni,
    },
}

/// Tenta os candidatos pela ordem dada e devolve o primeiro root válido.
pub fn detect_installation_in(candidates: &[PathBuf]) -> WindhawkStatus {
    for root in candidates {
        if !is_windhawk_root(root) {
            continue;
        }
        let Ok(ini) = read_windhawk_ini(root) else {
            continue;
        };
        return WindhawkStatus::Installed {
            root: root.clone(),
            portable: ini.portable,
            cli_available: locate_cli(root).is_some(),
            app_data_path: ini.app_data_path.as_ref().map(PathBuf::from),
            registry_key: ini.registry_key.clone(),
            ini,
        };
    }
    WindhawkStatus::NotInstalled
}

/// Deteta uma instalação Windhawk sem registo do Windows nem processos.
///
/// Ordem: `WINDHAWK_APP_ROOT`, `%ProgramFiles%\Windhawk`,
/// `%ProgramFiles(x86)%\Windhawk`.
pub fn detect_installation() -> WindhawkStatus {
    let mut candidates: Vec<PathBuf> = Vec::new();
    if let Ok(root) = std::env::var("WINDHAWK_APP_ROOT") {
        if !root.trim().is_empty() {
            candidates.push(PathBuf::from(root));
        }
    }
    for variable in ["ProgramFiles", "ProgramFiles(x86)"] {
        if let Ok(base) = std::env::var(variable) {
            if !base.trim().is_empty() {
                candidates.push(PathBuf::from(base).join("Windhawk"));
            }
        }
    }
    detect_installation_in(&candidates)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_root(label: &str) -> PathBuf {
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!(
            "paperpc-windhawk-test-{label}-{}-{stamp}",
            std::process::id()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn parses_utf8_ini_with_comments_and_case_insensitive_names() {
        let text = concat!(
            "\u{feff}; comentário\r\n",
            "# outro comentário\r\n",
            "[Outra]\r\n",
            "Portable=0\r\n",
            "[storage]\r\n",
            "PORTABLE = 1\r\n",
            "AppDataPath=\"C:\\Users\\teste\\AppData\\Windhawk\"\r\n",
            "enginepath = 'C:\\Teste\\Engine'\r\n",
            "RegistryKey=Software\\Windhawk\r\n",
            "; ignorar\r\n",
            "CompilerPath=\r\n",
        );
        let ini = parse_windhawk_ini(text);
        assert!(ini.portable);
        assert_eq!(
            ini.app_data_path.as_deref(),
            Some("C:\\Users\\teste\\AppData\\Windhawk")
        );
        assert_eq!(ini.engine_path.as_deref(), Some("C:\\Teste\\Engine"));
        assert_eq!(ini.registry_key.as_deref(), Some("Software\\Windhawk"));
        assert_eq!(ini.compiler_path, None);
        assert_eq!(ini.ui_path, None);
    }

    #[test]
    fn portable_accepts_boolean_words() {
        assert!(parse_windhawk_ini("[Storage]\nPortable=true\n").portable);
        assert!(parse_windhawk_ini("[Storage]\nPortable=TRUE\n").portable);
        assert!(!parse_windhawk_ini("[Storage]\nPortable=false\n").portable);
        assert!(!parse_windhawk_ini("[Storage]\nPortable=0\n").portable);
        assert!(!parse_windhawk_ini("[Storage]\nEnginePath=C:\\x\n").portable);
    }

    #[test]
    fn decodes_utf16le_with_bom() {
        let text = "[Storage]\r\nPortable=1\r\nRegistryKey=Software\\Windhawk\r\n";
        let mut bytes = vec![0xFF, 0xFE];
        for unit in text.encode_utf16() {
            bytes.extend_from_slice(&unit.to_le_bytes());
        }
        let decoded = decode_ini_bytes(&bytes).unwrap();
        assert_eq!(decoded, text);
        let ini = parse_windhawk_ini(&decoded);
        assert!(ini.portable);
        assert_eq!(ini.registry_key.as_deref(), Some("Software\\Windhawk"));
    }

    #[test]
    fn decodes_utf8_bom_and_plain_bytes() {
        let mut with_bom = vec![0xEF, 0xBB, 0xBF];
        with_bom.extend_from_slice(b"[Storage]\nPortable=0\n");
        assert_eq!(
            decode_ini_bytes(&with_bom).unwrap(),
            "[Storage]\nPortable=0\n"
        );
        assert_eq!(decode_ini_bytes(b"[Storage]\n").unwrap(), "[Storage]\n");
        // Fallback Windows-1252 para bytes não UTF-8.
        assert!(decode_ini_bytes(&[0x41, 0xE9, 0x42])
            .unwrap()
            .contains('\u{00E9}'));
    }

    #[test]
    fn rejects_invalid_utf16le() {
        assert!(decode_ini_bytes(&[0xFF, 0xFE, 0x41]).is_err());
        // Surrogate isolado.
        assert!(decode_ini_bytes(&[0xFF, 0xFE, 0x00, 0xD8]).is_err());
    }

    #[test]
    fn detects_root_and_locates_cli() {
        let root = temp_root("root");
        assert!(!is_windhawk_root(&root));
        assert_eq!(locate_cli(&root), None);

        let ini_path = root.join("windhawk.ini");
        std::fs::write(&ini_path, "[Storage]\nPortable=1\n").unwrap();
        assert!(is_windhawk_root(&root));

        let cli_path = root.join("windhawk-cli.exe");
        std::fs::write(&cli_path, b"nao executar").unwrap();
        assert_eq!(locate_cli(&root), Some(cli_path));

        let ini = read_windhawk_ini(&root).unwrap();
        assert!(ini.portable);

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn expands_env_vars_and_keeps_unknown() {
        std::env::set_var("PAPERPC_WINDHAWK_TEST_VAR", "C:\\Teste");
        assert_eq!(
            expand_env_vars("%PAPERPC_WINDHAWK_TEST_VAR%\\Dados"),
            "C:\\Teste\\Dados"
        );
        assert_eq!(
            expand_env_vars("%PAPERPC_NAO_EXISTE_XYZ%\\x"),
            "%PAPERPC_NAO_EXISTE_XYZ%\\x"
        );
        assert_eq!(expand_env_vars("sem variaveis"), "sem variaveis");
        assert_eq!(expand_env_vars("100%"), "100%");
        #[cfg(windows)]
        assert!(!expand_env_vars("%WINDIR%").contains("%WINDIR%"));
        std::env::remove_var("PAPERPC_WINDHAWK_TEST_VAR");
    }

    #[test]
    fn detection_picks_first_valid_candidate() {
        let base = temp_root("detect");
        let missing = base.join("missing");
        let valid = base.join("valid");
        std::fs::create_dir_all(&valid).unwrap();
        std::fs::write(
            valid.join("windhawk.ini"),
            "[Storage]\nPortable=1\nAppDataPath=%WINDIR%\\Dados\nRegistryKey=Software\\Windhawk\n",
        )
        .unwrap();

        let status = detect_installation_in(&[missing.clone(), valid.clone()]);
        match status {
            WindhawkStatus::Installed {
                root,
                portable,
                cli_available,
                app_data_path,
                registry_key,
                ini,
            } => {
                assert_eq!(root, valid);
                assert!(portable);
                assert!(!cli_available);
                assert_eq!(registry_key.as_deref(), Some("Software\\Windhawk"));
                assert_eq!(ini.registry_key.as_deref(), Some("Software\\Windhawk"));
                #[cfg(windows)]
                {
                    let windir = std::env::var("WINDIR").unwrap();
                    assert_eq!(
                        app_data_path,
                        Some(PathBuf::from(format!("{windir}\\Dados")))
                    );
                }
                #[cfg(not(windows))]
                let _ = app_data_path;
            }
            WindhawkStatus::NotInstalled => panic!("esperava instalação válida"),
        }

        assert_eq!(
            detect_installation_in(&[missing.clone()]),
            WindhawkStatus::NotInstalled
        );
        assert_eq!(detect_installation_in(&[]), WindhawkStatus::NotInstalled);

        let _ = std::fs::remove_dir_all(&base);
    }
}
