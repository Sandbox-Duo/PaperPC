//! Catálogo verificado de mods Windhawk e encaminhamento honesto das operações.
//!
//! O Windhawk é o único runtime que executa os seus mods (compilação,
//! injeção e hooking pertencem ao motor oficial do Windhawk). A PaperPC é
//! apenas a interface de descoberta, inventário read-only e encaminhamento:
//!
//! - Os 20 mods curados têm ID, versão, autor, licença e origem verificados no
//!   catálogo oficial (`mods.windhawk.net/catalog.json`) e no código-fonte
//!   oficial do mod. O catálogo pode ser atualizado online por ação explícita.
//! - O inventário de instalados é lido em modo read-only da instalação local.
//! - O Windhawk 1.7.3 não expõe CLI/API pública para instalar, ativar,
//!   configurar, atualizar ou remover mods, e o protocolo `windhawk://` só
//!   abre um mod na versão 2.0+. Por isso a PaperPC nunca escreve no registo,
//!   INI ou armazenamento interno do Windhawk: exige consentimento explícito,
//!   abre a aplicação Windhawk e mostra os passos manuais.

use std::cmp::Ordering;
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

pub const CATALOG_URL: &str = "https://mods.windhawk.net/catalog.json";
pub const MAX_CATALOG_BYTES: usize = 8 * 1024 * 1024;
pub const CATALOG_SCHEMA: u32 = 1;
pub const CATALOG_CACHE_FILE: &str = "windhawk-catalog-cache.json";

const CURATED_JSON: &str = include_str!("windhawk_curated.json");

/// Metadados fixos e verificados de um mod Windhawk real.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CuratedMod {
    pub id: String,
    pub name: String,
    pub version: String,
    pub author: String,
    pub license: String,
    #[serde(default)]
    pub license_source: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub github: Option<String>,
    #[serde(default)]
    pub homepage: Option<String>,
    #[serde(default)]
    pub include: Vec<String>,
    #[serde(default)]
    pub architecture: Vec<String>,
    #[serde(default)]
    pub users: u64,
    #[serde(default)]
    pub rating: u8,
    pub page_url: String,
    pub source_url: String,
}

/// Devolve os 20 mods Windhawk curados, embutidos na PaperPC.
pub fn curated_mods() -> Vec<CuratedMod> {
    serde_json::from_str(CURATED_JSON).expect("windhawk_curated.json deve ser JSON válido")
}

/// Informação atual obtida do catálogo oficial para um mod curado.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LiveModInfo {
    pub id: String,
    pub name: String,
    pub version: String,
    pub author: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub github: Option<String>,
    #[serde(default)]
    pub homepage: Option<String>,
    #[serde(default)]
    pub license: Option<String>,
    #[serde(default)]
    pub include: Vec<String>,
    #[serde(default)]
    pub architecture: Vec<String>,
    #[serde(default)]
    pub users: u64,
    #[serde(default)]
    pub rating: u8,
    #[serde(default)]
    pub updated_ms: Option<u64>,
}

fn default_schema() -> u32 {
    CATALOG_SCHEMA
}

/// Cache local do último catálogo oficial obtido.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CatalogCache {
    #[serde(default = "default_schema")]
    pub schema: u32,
    pub fetched_at_unix: u64,
    pub url: String,
    #[serde(default)]
    pub entries: BTreeMap<String, LiveModInfo>,
}

impl CatalogCache {
    pub fn live(&self, mod_id: &str) -> Option<&LiveModInfo> {
        self.entries.get(mod_id)
    }
}

pub fn catalog_cache_path(settings_path: &Path) -> PathBuf {
    settings_path.with_file_name(CATALOG_CACHE_FILE)
}

pub fn load_catalog_cache(settings_path: &Path) -> Option<CatalogCache> {
    let path = catalog_cache_path(settings_path);
    let text = fs::read_to_string(path).ok()?;
    let cache: CatalogCache = serde_json::from_str(&text).ok()?;
    if cache.schema != CATALOG_SCHEMA || cache.entries.is_empty() {
        return None;
    }
    Some(cache)
}

pub fn save_catalog_cache(settings_path: &Path, cache: &CatalogCache) -> Result<(), String> {
    let path = catalog_cache_path(settings_path);
    let json = serde_json::to_string_pretty(cache)
        .map_err(|error| format!("não foi possível serializar o catálogo Windhawk: {error}"))?;
    fs::write(&path, json).map_err(|error| {
        format!(
            "não foi possível guardar a cache do catálogo Windhawk em '{}': {error}",
            path.display()
        )
    })
}

fn value_string(object: &serde_json::Map<String, serde_json::Value>, key: &str) -> Option<String> {
    object
        .get(key)
        .and_then(|value| value.as_str())
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_owned)
}

fn value_string_list(
    object: &serde_json::Map<String, serde_json::Value>,
    key: &str,
) -> Vec<String> {
    object
        .get(key)
        .and_then(|value| value.as_array())
        .map(|items| {
            items
                .iter()
                .filter_map(|item| item.as_str())
                .map(str::trim)
                .filter(|item| !item.is_empty())
                .map(str::to_owned)
                .collect()
        })
        .unwrap_or_default()
}

fn value_u64(object: &serde_json::Map<String, serde_json::Value>, key: &str) -> Option<u64> {
    object
        .get(key)
        .and_then(|value| value.as_u64().or_else(|| value.as_f64().map(|f| f as u64)))
}

fn parse_live_mod(id: &str, entry: &serde_json::Value) -> Result<LiveModInfo, String> {
    let entry_object = entry
        .as_object()
        .ok_or_else(|| format!("entrada inválida para '{id}' no catálogo oficial"))?;
    let metadata = entry_object
        .get("metadata")
        .and_then(|value| value.as_object())
        .ok_or_else(|| format!("metadados em falta para '{id}' no catálogo oficial"))?;
    let details = entry_object
        .get("details")
        .and_then(|value| value.as_object());
    let version = value_string(metadata, "version")
        .ok_or_else(|| format!("versão em falta para '{id}' no catálogo oficial"))?;
    let name = value_string(metadata, "name").unwrap_or_else(|| id.to_owned());
    let author = value_string(metadata, "author").unwrap_or_default();
    Ok(LiveModInfo {
        id: id.to_owned(),
        name,
        version,
        author,
        description: value_string(metadata, "description").unwrap_or_default(),
        github: value_string(metadata, "github"),
        homepage: value_string(metadata, "homepage"),
        license: value_string(metadata, "license"),
        include: value_string_list(metadata, "include"),
        architecture: value_string_list(metadata, "architecture"),
        users: details.and_then(|d| value_u64(d, "users")).unwrap_or(0),
        rating: details
            .and_then(|d| value_u64(d, "rating"))
            .unwrap_or(0)
            .min(10) as u8,
        updated_ms: details.and_then(|d| value_u64(d, "updated")),
    })
}

/// Extrai do catálogo oficial apenas os mods curados indicados.
///
/// Devolve erro para JSON inválido, ausência do objeto `mods` ou entradas
/// curadas malformadas; mods curados ausentes são simplesmente omitidos e
/// podem ser reportados com [`missing_curated_ids`].
pub fn parse_catalog(
    text: &str,
    expected_ids: &[String],
) -> Result<BTreeMap<String, LiveModInfo>, String> {
    let root: serde_json::Value = serde_json::from_str(text)
        .map_err(|error| format!("o catálogo oficial não é JSON válido: {error}"))?;
    let mods = root
        .get("mods")
        .and_then(|value| value.as_object())
        .ok_or_else(|| "o catálogo oficial não contém o objeto 'mods'".to_owned())?;
    let mut entries = BTreeMap::new();
    for id in expected_ids {
        let Some(entry) = mods.get(id) else {
            continue;
        };
        entries.insert(id.clone(), parse_live_mod(id, entry)?);
    }
    if entries.is_empty() && !expected_ids.is_empty() {
        return Err(
            "o catálogo oficial não contém nenhum dos 20 mods verificados pela PaperPC".to_owned(),
        );
    }
    Ok(entries)
}

pub fn missing_curated_ids(cache: &CatalogCache) -> Vec<String> {
    curated_mods()
        .into_iter()
        .filter(|entry| !cache.entries.contains_key(&entry.id))
        .map(|entry| entry.id)
        .collect()
}

/// Atualiza o catálogo via função de obtenção injetada (testável sem rede).
///
/// Se a obtenção, o parse ou a escrita falharem, a cache anterior não é
/// alterada e o erro é devolvido para apresentação na UI.
pub fn refresh_catalog_with<F>(settings_path: &Path, fetcher: F) -> Result<CatalogCache, String>
where
    F: FnOnce(&str) -> Result<String, String>,
{
    let text = fetcher(CATALOG_URL)?;
    if text.len() > MAX_CATALOG_BYTES {
        return Err(format!(
            "o catálogo oficial excede o limite de {} MiB",
            MAX_CATALOG_BYTES / (1024 * 1024)
        ));
    }
    let expected_ids: Vec<String> = curated_mods().into_iter().map(|entry| entry.id).collect();
    let entries = parse_catalog(&text, &expected_ids)?;
    let fetched_at_unix = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .unwrap_or(0);
    let cache = CatalogCache {
        schema: CATALOG_SCHEMA,
        fetched_at_unix,
        url: CATALOG_URL.to_owned(),
        entries,
    };
    save_catalog_cache(settings_path, &cache)?;
    Ok(cache)
}

/// Compara versões numéricas separadas por pontos (ex.: `1.11.2`, `1.0.2.1`).
///
/// Componentes não numéricos são ignorados; é suficiente para os esquemas de
/// versão usados pelo catálogo Windhawk.
pub fn compare_versions(left: &str, right: &str) -> Ordering {
    let numbers = |value: &str| -> Vec<u64> {
        value
            .split(|character: char| !character.is_ascii_digit())
            .filter(|part| !part.is_empty())
            .map(|part| part.parse::<u64>().unwrap_or(0))
            .collect()
    };
    let mut left_parts = numbers(left);
    let mut right_parts = numbers(right);
    let length = left_parts.len().max(right_parts.len());
    left_parts.resize(length, 0);
    right_parts.resize(length, 0);
    left_parts.cmp(&right_parts)
}

/// Existe atualização se a versão disponível for superior à instalada.
pub fn update_available(installed_version: Option<&str>, available_version: &str) -> bool {
    installed_version
        .is_some_and(|installed| compare_versions(available_version, installed).is_gt())
}

/// Estado read-only de um mod no inventário local do Windhawk.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InstalledState {
    NotInstalled,
    Enabled,
    Disabled,
}

impl InstalledState {
    pub fn label(self, en: bool) -> &'static str {
        match (self, en) {
            (Self::NotInstalled, false) => "Não instalado",
            (Self::NotInstalled, true) => "Not installed",
            (Self::Enabled, false) => "Instalado (ativado)",
            (Self::Enabled, true) => "Installed (enabled)",
            (Self::Disabled, false) => "Instalado (desativado)",
            (Self::Disabled, true) => "Installed (disabled)",
        }
    }
}

pub fn installed_mod<'a>(
    installed: &'a [crate::modifications::WindhawkMod],
    mod_id: &str,
) -> Option<&'a crate::modifications::WindhawkMod> {
    installed.iter().find(|entry| entry.id == mod_id)
}

pub fn installed_state(
    installed: &[crate::modifications::WindhawkMod],
    mod_id: &str,
) -> InstalledState {
    match installed_mod(installed, mod_id) {
        None => InstalledState::NotInstalled,
        Some(entry) if entry.disabled => InstalledState::Disabled,
        Some(_) => InstalledState::Enabled,
    }
}

/// Operações de gestão apresentadas ao utilizador.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Operation {
    Install,
    Enable,
    Disable,
    Configure,
    Update,
    Remove,
}

impl Operation {
    #[allow(dead_code)]
    pub fn key(self) -> &'static str {
        match self {
            Self::Install => "install",
            Self::Enable => "enable",
            Self::Disable => "disable",
            Self::Configure => "configure",
            Self::Update => "update",
            Self::Remove => "remove",
        }
    }

    pub fn label(self, en: bool) -> &'static str {
        match (self, en) {
            (Self::Install, false) => "Instalar",
            (Self::Install, true) => "Install",
            (Self::Enable, false) => "Ativar",
            (Self::Enable, true) => "Enable",
            (Self::Disable, false) => "Desativar",
            (Self::Disable, true) => "Disable",
            (Self::Configure, false) => "Configurar",
            (Self::Configure, true) => "Configure",
            (Self::Update, false) => "Atualizar",
            (Self::Update, true) => "Update",
            (Self::Remove, false) => "Remover",
            (Self::Remove, true) => "Remove",
        }
    }

    /// Todas as operações exigem consentimento explícito do utilizador.
    #[allow(dead_code)]
    pub fn requires_explicit_consent(self) -> bool {
        true
    }

    pub fn available(self, state: InstalledState, update: bool) -> bool {
        match self {
            Self::Install => state == InstalledState::NotInstalled,
            Self::Enable => state == InstalledState::Disabled,
            Self::Disable => state == InstalledState::Enabled,
            Self::Configure => state != InstalledState::NotInstalled,
            Self::Update => state != InstalledState::NotInstalled && update,
            Self::Remove => state != InstalledState::NotInstalled,
        }
    }

    pub fn title(self, en: bool, name: &str) -> String {
        match (self, en) {
            (Self::Install, false) => format!("Confirmar instalação de {name}"),
            (Self::Install, true) => format!("Confirm installation of {name}"),
            (Self::Enable, false) => format!("Confirmar ativação de {name}"),
            (Self::Enable, true) => format!("Confirm enabling {name}"),
            (Self::Disable, false) => format!("Confirmar desativação de {name}"),
            (Self::Disable, true) => format!("Confirm disabling {name}"),
            (Self::Configure, false) => format!("Confirmar configuração de {name}"),
            (Self::Configure, true) => format!("Confirm configuration of {name}"),
            (Self::Update, false) => format!("Confirmar atualização de {name}"),
            (Self::Update, true) => format!("Confirm update of {name}"),
            (Self::Remove, false) => format!("Confirmar remoção de {name}"),
            (Self::Remove, true) => format!("Confirm removal of {name}"),
        }
    }

    /// Aviso mostrado antes de qualquer operação; nunca há execução automática.
    pub fn consent_warning(self, en: bool, mod_id: &str) -> String {
        let base = if en {
            "Windhawk (not PaperPC) executes this mod. It compiles and injects the mod into the listed system processes; this can cause instability, crashes or security problems. PaperPC has no supported API/CLI to perform this operation, so it will not write to Windhawk's registry or internal storage: it will open Windhawk and you must complete the operation manually."
        } else {
            "É o Windhawk (não a PaperPC) que executa este mod. O Windhawk compila e injeta o mod nos processos listados; isso pode causar instabilidade, falhas ou problemas de segurança. A PaperPC não tem API/CLI suportada para executar esta operação, por isso não escreve no registo nem no armazenamento interno do Windhawk: abre o Windhawk e é o utilizador que conclui a operação manualmente."
        };
        format!("{base}\n\nMod: {mod_id}")
    }

    /// Passos manuais na interface oficial do Windhawk.
    pub fn manual_steps(self, en: bool, mod_id: &str) -> Vec<String> {
        let page = format!("https://mods.windhawk.net/mods/{mod_id}");
        match (self, en) {
            (Self::Install, false) => vec![
                format!(
                    "1. No Windhawk, abre o separador de mods e pesquisa o ID `{mod_id}` (ou abre {page})."
                ),
                "2. Abre a página do mod e clica no botão de instalação do Windhawk.".to_owned(),
                "3. Confirma a instalação no Windhawk e verifica o estado; a PaperPC não instala nem ativa automaticamente.".to_owned(),
                "4. Volta à PaperPC e clica em «Atualizar inventário» para confirmar o resultado.".to_owned(),
            ],
            (Self::Install, true) => vec![
                format!(
                    "1. In Windhawk, open the mods tab and search for ID `{mod_id}` (or open {page})."
                ),
                "2. Open the mod page and click Windhawk's install button.".to_owned(),
                "3. Confirm the installation in Windhawk and check its status; PaperPC never installs or enables automatically.".to_owned(),
                "4. Return to PaperPC and click \"Refresh inventory\" to confirm the result.".to_owned(),
            ],
            (Self::Enable, false) => vec![
                format!("1. No Windhawk, abre o mod `{mod_id}`."),
                "2. Liga o interruptor «Enabled» do mod e confirma.".to_owned(),
                "3. O Windhawk aplica o mod aos processos indicados; a PaperPC não altera o estado.".to_owned(),
                "4. Volta à PaperPC e clica em «Atualizar inventário» para confirmar o resultado.".to_owned(),
            ],
            (Self::Enable, true) => vec![
                format!("1. In Windhawk, open mod `{mod_id}`."),
                "2. Turn on the mod's \"Enabled\" switch and confirm.".to_owned(),
                "3. Windhawk applies the mod to the listed processes; PaperPC does not change its state.".to_owned(),
                "4. Return to PaperPC and click \"Refresh inventory\" to confirm the result.".to_owned(),
            ],
            (Self::Disable, false) => vec![
                format!("1. No Windhawk, abre o mod `{mod_id}`."),
                "2. Desliga o interruptor «Enabled» do mod e confirma.".to_owned(),
                "3. O Windhawk deixa de aplicar o mod; a PaperPC não altera o estado.".to_owned(),
                "4. Volta à PaperPC e clica em «Atualizar inventário» para confirmar o resultado.".to_owned(),
            ],
            (Self::Disable, true) => vec![
                format!("1. In Windhawk, open mod `{mod_id}`."),
                "2. Turn off the mod's \"Enabled\" switch and confirm.".to_owned(),
                "3. Windhawk stops applying the mod; PaperPC does not change its state.".to_owned(),
                "4. Return to PaperPC and click \"Refresh inventory\" to confirm the result.".to_owned(),
            ],
            (Self::Configure, false) => vec![
                format!("1. No Windhawk, abre o mod `{mod_id}` e o separador «Settings»."),
                "2. Edita as definições nesse separador e guarda no Windhawk.".to_owned(),
                "3. Se tiveres um YAML (ex.: LayerMicaUI para `windows-11-taskbar-styler`), carrega-o na PaperPC, copia o conteúdo e cola-o no campo de tema correto do Windhawk.".to_owned(),
                "4. A PaperPC não aplica definições nem escreve no armazenamento interno do Windhawk.".to_owned(),
            ],
            (Self::Configure, true) => vec![
                format!("1. In Windhawk, open mod `{mod_id}` and the \"Settings\" tab."),
                "2. Edit the settings there and save in Windhawk.".to_owned(),
                "3. If you have a YAML file (e.g. LayerMicaUI for `windows-11-taskbar-styler`), load it in PaperPC, copy its contents and paste it into the correct theme field in Windhawk.".to_owned(),
                "4. PaperPC does not apply settings or write to Windhawk's internal storage.".to_owned(),
            ],
            (Self::Update, false) => vec![
                format!("1. No Windhawk, abre o mod `{mod_id}`."),
                "2. Se o Windhawk mostrar uma atualização disponível, usa o botão de atualização do mod e confirma.".to_owned(),
                "3. O Windhawk descarrega, compila e aplica a nova versão; a PaperPC não descarrega nem executa o mod.".to_owned(),
                "4. Volta à PaperPC e clica em «Atualizar inventário» para confirmar a versão.".to_owned(),
            ],
            (Self::Update, true) => vec![
                format!("1. In Windhawk, open mod `{mod_id}`."),
                "2. If Windhawk shows an available update, use the mod's update button and confirm.".to_owned(),
                "3. Windhawk downloads, compiles and applies the new version; PaperPC does not download or run the mod.".to_owned(),
                "4. Return to PaperPC and click \"Refresh inventory\" to confirm the version.".to_owned(),
            ],
            (Self::Remove, false) => vec![
                format!("1. No Windhawk, abre o mod `{mod_id}`."),
                "2. Desativa o mod (se estiver ativo) e usa a opção de remoção/desinstalação do Windhawk, confirmando.".to_owned(),
                "3. O Windhawk remove o mod e as definições associadas; a PaperPC não apaga ficheiros nem chaves do Windhawk.".to_owned(),
                "4. Volta à PaperPC e clica em «Atualizar inventário» para confirmar o resultado.".to_owned(),
            ],
            (Self::Remove, true) => vec![
                format!("1. In Windhawk, open mod `{mod_id}`."),
                "2. Disable the mod (if enabled) and use Windhawk's remove/uninstall option, confirming.".to_owned(),
                "3. Windhawk removes the mod and its settings; PaperPC does not delete Windhawk files or registry keys.".to_owned(),
                "4. Return to PaperPC and click \"Refresh inventory\" to confirm the result.".to_owned(),
            ],
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::modifications::WindhawkMod;
    use std::sync::atomic::{AtomicU64, Ordering as AtomicOrdering};

    static NEXT_ID: AtomicU64 = AtomicU64::new(1);

    fn temp_settings_path(label: &str) -> PathBuf {
        let id = NEXT_ID.fetch_add(1, AtomicOrdering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "paperpc-windhawk-catalog-{label}-{}-{id}",
            std::process::id()
        ));
        fs::create_dir_all(&dir).unwrap();
        dir.join("settings.json")
    }

    fn sample_catalog(ids: &[&str]) -> String {
        let mut mods = serde_json::Map::new();
        for id in ids {
            mods.insert(
                (*id).to_owned(),
                serde_json::json!({
                    "metadata": {
                        "name": format!("Name {id}"),
                        "version": "9.9.9",
                        "author": "Tester",
                        "description": "desc",
                        "github": "https://github.com/tester",
                        "homepage": "https://example.test/",
                        "license": "MIT",
                        "include": ["explorer.exe"],
                        "architecture": ["x86-64"]
                    },
                    "details": { "users": 1234, "rating": 8, "updated": 1700000000000u64 }
                }),
            );
        }
        serde_json::json!({ "app": { "version": "1.7.3" }, "mods": mods }).to_string()
    }

    #[test]
    fn curated_catalog_has_twenty_unique_verified_real_mods() {
        let mods = curated_mods();
        assert!(mods.len() >= 20);
        let mut ids = std::collections::BTreeSet::new();
        for entry in &mods {
            assert!(ids.insert(entry.id.clone()), "id duplicado: {}", entry.id);
            assert!(!entry.name.trim().is_empty());
            assert!(!entry.version.trim().is_empty());
            assert!(!entry.author.trim().is_empty());
            assert!(
                !entry.license.trim().is_empty(),
                "licença em falta: {}",
                entry.id
            );
            assert!(entry
                .page_url
                .starts_with("https://mods.windhawk.net/mods/"));
            assert!(entry
                .source_url
                .starts_with("https://mods.windhawk.net/mods/"));
            assert!(entry
                .id
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-'));
        }
        for installed in [
            "windows-11-taskbar-styler",
            "windows-11-notification-center-styler",
            "macos-widgets",
        ] {
            assert!(
                ids.contains(installed),
                "mod instalado em falta: {installed}"
            );
        }
    }

    #[test]
    fn parses_official_catalog_shape_and_extracts_only_curated_mods() {
        let text = sample_catalog(&["windows-11-taskbar-styler", "other-mod"]);
        let entries = parse_catalog(&text, &["windows-11-taskbar-styler".to_owned()]).unwrap();
        let info = entries.get("windows-11-taskbar-styler").unwrap();
        assert_eq!(info.version, "9.9.9");
        assert_eq!(info.author, "Tester");
        assert_eq!(info.license.as_deref(), Some("MIT"));
        assert_eq!(info.include, vec!["explorer.exe"]);
        assert_eq!(info.users, 1234);
        assert_eq!(info.rating, 8);
    }

    #[test]
    fn invalid_catalog_and_missing_mods_are_rejected() {
        assert!(parse_catalog("not json", &["a".to_owned()]).is_err());
        assert!(parse_catalog("{}", &["a".to_owned()]).is_err());
        assert!(parse_catalog(r#"{"mods":{}}"#, &["a".to_owned()]).is_err());
        let missing = parse_catalog(&sample_catalog(&["another"]), &["a".to_owned()]);
        assert!(missing.is_err());
    }

    #[test]
    fn refresh_success_saves_cache_and_failure_preserves_previous_cache() {
        let settings = temp_settings_path("refresh");
        let ids: Vec<String> = curated_mods().into_iter().map(|m| m.id).collect();
        let refs: Vec<&str> = ids.iter().map(String::as_str).collect();
        let good = sample_catalog(&refs);
        let cache = refresh_catalog_with(&settings, |url| {
            assert_eq!(url, CATALOG_URL);
            Ok(good.clone())
        })
        .unwrap();
        assert_eq!(cache.entries.len(), 20);
        assert_eq!(load_catalog_cache(&settings).unwrap().entries.len(), 20);

        let error =
            refresh_catalog_with(&settings, |_| Err("rede indisponível".to_owned())).unwrap_err();
        assert!(error.contains("rede indisponível"));
        let preserved = load_catalog_cache(&settings).unwrap();
        assert_eq!(preserved.fetched_at_unix, cache.fetched_at_unix);

        let error = refresh_catalog_with(&settings, |_| Ok("{invalido".to_owned())).unwrap_err();
        assert!(error.contains("JSON"));
        assert_eq!(load_catalog_cache(&settings).unwrap(), cache);

        let error = refresh_catalog_with(&settings, |_| Err("cancelado".to_owned())).unwrap_err();
        assert_eq!(error, "cancelado");
        assert_eq!(load_catalog_cache(&settings).unwrap(), cache);
        let _ = fs::remove_dir_all(settings.parent().unwrap());
    }

    #[test]
    #[ignore = "rede: obtém o catálogo oficial de mods.windhawk.net"]
    fn live_official_catalog_fetch_smoke() {
        let settings = temp_settings_path("live");
        let cache = refresh_catalog_with(&settings, |url| {
            paperpc_platform_windows::http::get_text_ok(url, MAX_CATALOG_BYTES, 15_000)
        })
        .unwrap();
        assert_eq!(cache.entries.len(), 20);
        assert!(missing_curated_ids(&cache).is_empty());
        assert!(load_catalog_cache(&settings).is_some());
        let _ = fs::remove_dir_all(settings.parent().unwrap());
    }

    #[test]
    fn version_comparison_detects_updates_without_false_positives() {
        assert!(update_available(Some("1.11.2"), "1.11.3"));
        assert!(update_available(Some("1.9"), "1.10"));
        assert!(update_available(Some("1.0"), "1.0.1"));
        assert!(!update_available(Some("1.11.2"), "1.11.2"));
        assert!(!update_available(Some("2.0"), "1.99.99"));
        assert!(!update_available(None, "1.0"));
        assert_eq!(compare_versions("1.0.2.1", "1.0.2"), Ordering::Greater);
    }

    #[test]
    fn installed_state_is_read_only_and_distinguishes_enabled_disabled_missing() {
        let installed = vec![
            WindhawkMod {
                id: "alpha".to_owned(),
                disabled: false,
                version: Some("1.0".to_owned()),
                library_file: None,
            },
            WindhawkMod {
                id: "beta".to_owned(),
                disabled: true,
                version: Some("2.0".to_owned()),
                library_file: None,
            },
        ];
        assert_eq!(
            installed_state(&installed, "alpha"),
            InstalledState::Enabled
        );
        assert_eq!(
            installed_state(&installed, "beta"),
            InstalledState::Disabled
        );
        assert_eq!(
            installed_state(&installed, "gamma"),
            InstalledState::NotInstalled
        );
    }

    #[test]
    fn operations_require_consent_and_respect_installed_state_and_updates() {
        for operation in [
            Operation::Install,
            Operation::Enable,
            Operation::Disable,
            Operation::Configure,
            Operation::Update,
            Operation::Remove,
        ] {
            assert!(operation.requires_explicit_consent());
            let warning = operation.consent_warning(false, "demo");
            assert!(warning.contains("Windhawk"));
            assert!(warning.contains("não escreve"));
            let steps = operation.manual_steps(false, "demo");
            assert!(!steps.is_empty());
            assert!(steps.iter().any(|step| step.contains("demo")));
        }
        assert!(Operation::Install.available(InstalledState::NotInstalled, false));
        assert!(!Operation::Install.available(InstalledState::Enabled, false));
        assert!(Operation::Enable.available(InstalledState::Disabled, false));
        assert!(!Operation::Enable.available(InstalledState::Enabled, false));
        assert!(Operation::Disable.available(InstalledState::Enabled, false));
        assert!(Operation::Configure.available(InstalledState::Disabled, false));
        assert!(!Operation::Configure.available(InstalledState::NotInstalled, false));
        assert!(!Operation::Update.available(InstalledState::Enabled, false));
        assert!(Operation::Update.available(InstalledState::Enabled, true));
        assert!(Operation::Remove.available(InstalledState::Enabled, false));
        assert!(!Operation::Remove.available(InstalledState::NotInstalled, false));
    }
}
