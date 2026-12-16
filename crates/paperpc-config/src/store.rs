//! Guardar a última configuração válida e recuperá-la sem a aplicar ao sistema.

use std::fmt;
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::time::Duration;

use paperpc_platform_windows::file_lock::{lock_file, lock_path_for, replace_file};

use super::{
    validate_file, Config, ImageConfig, ImageFit, Theme, ThemeMode, SUPPORTED_SCHEMA_VERSION,
};

/// Tempo máximo de espera por outra aplicação em curso.
const APPLY_LOCK_TIMEOUT: Duration = Duration::from_secs(2);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoreError {
    message: String,
}

impl StoreError {
    fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
        }
    }

    pub fn message(&self) -> &str {
        &self.message
    }
}

impl fmt::Display for StoreError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for StoreError {}

/// Armazenamento da configuração ativa.
///
/// O formato é deliberadamente simples e texto: `schema_version=N`,
/// `theme.mode=...` e `image.fit=...` (opcional, omissível em estados antigos).
/// O ficheiro só é substituído depois de a nova configuração
/// passar na validação e de a escrita temporária terminar sem erros.
pub struct ConfigStore {
    path: PathBuf,
}

impl ConfigStore {
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self { path: path.into() }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn current(&self) -> Result<Option<Config>, StoreError> {
        match fs::read_to_string(&self.path) {
            Ok(text) => parse_snapshot(&text).map(Some),
            Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
            Err(error) => Err(StoreError::new(format!(
                "não foi possível ler '{}': {error}",
                self.path.display()
            ))),
        }
    }

    /// Valida e, só em caso de sucesso, substitui a configuração ativa.
    pub fn apply_lua_file(&self, file: &Path) -> Result<Config, StoreError> {
        let config = validate_file(file)
            .map_err(|error| StoreError::new(format!("configuração inválida: {error}")))?;
        self.apply(&config)?;
        Ok(config)
    }

    pub fn apply(&self, config: &Config) -> Result<(), StoreError> {
        if config.schema_version != SUPPORTED_SCHEMA_VERSION {
            return Err(StoreError::new(format!(
                "schema_version {} não é suportado",
                config.schema_version
            )));
        }

        let text = format!(
            "schema_version={}\ntheme.mode={}\nimage.fit={}\n",
            config.schema_version,
            config.theme.mode.as_str(),
            config.image.fit.as_str()
        );
        let temporary = self.path.with_extension("tmp");

        if let Some(parent) = self
            .path
            .parent()
            .filter(|path| !path.as_os_str().is_empty())
        {
            fs::create_dir_all(parent).map_err(|error| {
                StoreError::new(format!(
                    "não foi possível criar '{}': {error}",
                    parent.display()
                ))
            })?;
        }

        // Serializa aplicações concorrentes entre processos.
        let _lock =
            lock_file(&lock_path_for(&self.path), APPLY_LOCK_TIMEOUT).map_err(StoreError::new)?;

        fs::write(&temporary, &text).map_err(|error| {
            StoreError::new(format!(
                "não foi possível escrever '{}': {error}",
                temporary.display()
            ))
        })?;

        if let Err(error) = replace_file(&temporary, &self.path) {
            let _ = fs::remove_file(&temporary);
            return Err(StoreError::new(error));
        }

        Ok(())
    }
}

fn parse_snapshot(text: &str) -> Result<Config, StoreError> {
    let mut schema_version = None;
    let mut mode = None;
    let mut fit = None;

    for (index, line) in text.lines().enumerate() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        let (key, value) = line.split_once('=').ok_or_else(|| {
            StoreError::new(format!("linha {} do estado ativo é inválida", index + 1))
        })?;
        let value = value.trim();

        match key.trim() {
            "schema_version" => {
                if schema_version.is_some() {
                    return Err(StoreError::new("schema_version duplicado no estado ativo"));
                }
                let version = value.parse::<u32>().map_err(|_| {
                    StoreError::new(format!(
                        "schema_version inválido no estado ativo: '{value}'"
                    ))
                })?;
                if version != SUPPORTED_SCHEMA_VERSION {
                    return Err(StoreError::new(format!(
                        "schema_version {version} no estado ativo não é suportado"
                    )));
                }
                schema_version = Some(version);
            }
            "theme.mode" => {
                if mode.is_some() {
                    return Err(StoreError::new("theme.mode duplicado no estado ativo"));
                }
                mode = Some(ThemeMode::parse(value).ok_or_else(|| {
                    StoreError::new(format!("theme.mode inválido no estado ativo: '{value}'"))
                })?);
            }
            "image.fit" => {
                if fit.is_some() {
                    return Err(StoreError::new("image.fit duplicado no estado ativo"));
                }
                fit = Some(ImageFit::parse(value).ok_or_else(|| {
                    StoreError::new(format!("image.fit inválido no estado ativo: '{value}'"))
                })?);
            }
            other => {
                return Err(StoreError::new(format!(
                    "chave desconhecida no estado ativo: '{other}'"
                )))
            }
        }
    }

    let schema_version =
        schema_version.ok_or_else(|| StoreError::new("schema_version em falta no estado ativo"))?;
    let mode = mode.ok_or_else(|| StoreError::new("theme.mode em falta no estado ativo"))?;

    Ok(Config {
        schema_version,
        theme: Theme { mode },
        image: ImageConfig {
            fit: fit.unwrap_or(ImageFit::Cover),
        },
    })
}

#[cfg(test)]
mod tests {
    use std::time::{SystemTime, UNIX_EPOCH};

    use super::*;

    fn temp_path(name: &str) -> PathBuf {
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        std::env::temp_dir().join(format!(
            "paperpc-store-{name}-{}-{stamp}.conf",
            std::process::id()
        ))
    }

    fn config(mode: ThemeMode) -> Config {
        Config {
            schema_version: SUPPORTED_SCHEMA_VERSION,
            theme: Theme { mode },
            image: ImageConfig::default(),
        }
    }

    #[test]
    fn missing_store_has_no_active_config() {
        let store = ConfigStore::new(temp_path("missing"));
        assert_eq!(store.current().unwrap(), None);
    }

    #[test]
    fn applies_and_reads_back_active_config() {
        let store = ConfigStore::new(temp_path("apply"));
        let expected = config(ThemeMode::Dark);
        store.apply(&expected).unwrap();
        assert_eq!(store.current().unwrap(), Some(expected));
        let _ = fs::remove_file(store.path());
    }

    #[test]
    fn invalid_config_does_not_replace_active_config() {
        let store = ConfigStore::new(temp_path("rollback"));
        let original = config(ThemeMode::Light);
        store.apply(&original).unwrap();

        let invalid = temp_path("invalid.lua");
        fs::write(
            &invalid,
            r#"return { schema_version = 99, theme = { mode = "dark" } }"#,
        )
        .unwrap();
        assert!(store.apply_lua_file(&invalid).is_err());
        assert_eq!(store.current().unwrap(), Some(original));

        let temporary = store.path().with_extension("tmp");
        let _ = fs::remove_file(temporary);
        let _ = fs::remove_file(store.path());
        let _ = fs::remove_file(invalid);
    }

    #[test]
    fn malformed_active_config_is_reported() {
        let store = ConfigStore::new(temp_path("malformed"));
        fs::write(store.path(), "schema_version=1\n").unwrap();
        let error = store.current().unwrap_err();
        assert!(
            error.message().contains("theme.mode"),
            "erro inesperado: {error}"
        );
        let _ = fs::remove_file(store.path());
    }

    #[test]
    fn image_fit_roundtrips_in_active_state() {
        let store = ConfigStore::new(temp_path("fit"));
        let expected = Config {
            image: ImageConfig {
                fit: ImageFit::Contain,
            },
            ..config(ThemeMode::Light)
        };
        store.apply(&expected).unwrap();
        assert_eq!(store.current().unwrap(), Some(expected));
        let _ = fs::remove_file(store.path());
    }

    #[test]
    fn concurrent_applies_are_serialized() {
        let store = ConfigStore::new(temp_path("concurrent"));
        let modes = [ThemeMode::Light, ThemeMode::Dark];
        let handles: Vec<_> = modes
            .iter()
            .copied()
            .map(|mode| {
                let store = ConfigStore::new(store.path());
                std::thread::spawn(move || store.apply(&config(mode)).unwrap())
            })
            .collect();
        for handle in handles {
            handle.join().unwrap();
        }
        // O estado final tem de ser um snapshot completo e válido de alguma das escritas.
        let current = store.current().unwrap().unwrap();
        assert!(modes.contains(&current.theme.mode));
        assert_eq!(current.image.fit, ImageFit::Cover);
        let _ = fs::remove_file(store.path());
        let _ = fs::remove_file(lock_path_for(store.path()));
    }

    #[test]
    fn legacy_state_defaults_to_cover() {
        let store = ConfigStore::new(temp_path("legacy"));
        fs::write(store.path(), "schema_version=1\ntheme.mode=dark\n").unwrap();
        let current = store.current().unwrap().unwrap();
        assert_eq!(current.image.fit, ImageFit::Cover);
        let _ = fs::remove_file(store.path());
    }
}
