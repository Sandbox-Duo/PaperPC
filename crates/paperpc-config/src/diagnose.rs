//! Diagnóstico legível do estado da configuração.

use std::fmt;
use std::path::Path;

use super::store::ConfigStore;
use super::watch::fingerprint;

/// Relatório de diagnóstico. `healthy` é falso quando o estado ativo existe mas
/// não pode ser lido como configuração válida.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Diagnosis {
    pub store_path: String,
    pub active: Option<String>,
    pub source: Option<String>,
    pub modified_source: bool,
    pub warnings: Vec<String>,
    pub errors: Vec<String>,
}

impl Diagnosis {
    pub fn is_healthy(&self) -> bool {
        self.errors.is_empty()
    }
}

impl fmt::Display for Diagnosis {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        writeln!(f, "Estado ativo: {}", self.store_path)?;
        match &self.active {
            Some(active) => writeln!(f, "  {active}")?,
            None => writeln!(f, "  sem configuração ativa")?,
        }
        if let Some(source) = &self.source {
            writeln!(f, "Fonte: {source}")?;
            if self.modified_source {
                writeln!(f, "  a fonte mudou depois de ter sido aplicada")?;
            }
        }
        for warning in &self.warnings {
            writeln!(f, "Aviso: {warning}")?;
        }
        for error in &self.errors {
            writeln!(f, "Erro: {error}")?;
        }
        Ok(())
    }
}

/// Compara o estado ativo com a fonte (se indicada) sem alterar nenhum deles.
pub fn diagnose(store_path: &Path, source: Option<&Path>) -> Diagnosis {
    let store = ConfigStore::new(store_path);
    let mut diagnosis = Diagnosis {
        store_path: store_path.display().to_string(),
        active: None,
        source: None,
        modified_source: false,
        warnings: Vec::new(),
        errors: Vec::new(),
    };

    match store.current() {
        Ok(Some(config)) => {
            diagnosis.active = Some(format!(
                "schema_version = {}, theme.mode = {}, image.fit = {}",
                config.schema_version,
                config.theme.mode.as_str(),
                config.image.fit.as_str()
            ));
        }
        Ok(None) => {
            diagnosis
                .warnings
                .push("não existe configuração ativa".to_owned());
        }
        Err(error) => diagnosis.errors.push(error.message().to_owned()),
    }

    if let Some(source) = source {
        match super::validate_file(source) {
            Ok(config) => {
                diagnosis.source = Some(format!(
                    "{} — schema_version = {}, theme.mode = {}, image.fit = {}",
                    source.display(),
                    config.schema_version,
                    config.theme.mode.as_str(),
                    config.image.fit.as_str()
                ));
                if let Some(active) = &diagnosis.active {
                    let expected = format!(
                        "schema_version = {}, theme.mode = {}, image.fit = {}",
                        config.schema_version,
                        config.theme.mode.as_str(),
                        config.image.fit.as_str()
                    );
                    if active != &expected {
                        diagnosis
                            .warnings
                            .push("a configuração ativa difere da fonte".to_owned());
                    }
                }
            }
            Err(error) => diagnosis
                .errors
                .push(format!("a fonte é inválida: {error}")),
        }

        match fingerprint(source) {
            Ok(current) => {
                if let Ok(active_path) = std::fs::metadata(store_path) {
                    let active_modified = active_path.modified().ok();
                    diagnosis.modified_source = current.modified.is_some()
                        && active_modified.is_some()
                        && active_modified != current.modified;
                }
            }
            Err(error) => diagnosis.warnings.push(error.message().to_owned()),
        }
    }

    diagnosis
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::time::{SystemTime, UNIX_EPOCH};

    use super::*;
    use crate::{Config, ImageConfig, Theme, ThemeMode, SUPPORTED_SCHEMA_VERSION};

    fn temp_path(name: &str) -> std::path::PathBuf {
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        std::env::temp_dir().join(format!(
            "paperpc-diagnose-{name}-{}-{stamp}.conf",
            std::process::id()
        ))
    }

    #[test]
    fn reports_missing_active_as_warning() {
        let store = temp_path("missing");
        let diagnosis = diagnose(&store, None);
        assert!(diagnosis.is_healthy());
        assert!(diagnosis.active.is_none());
        assert_eq!(diagnosis.warnings.len(), 1);
    }

    #[test]
    fn reports_matching_source() {
        let store = ConfigStore::new(temp_path("match"));
        store
            .apply(&Config {
                schema_version: SUPPORTED_SCHEMA_VERSION,
                theme: Theme {
                    mode: ThemeMode::Dark,
                },
                image: ImageConfig::default(),
            })
            .unwrap();
        let source = temp_path("match.lua");
        fs::write(
            &source,
            r#"return { schema_version = 1, theme = { mode = "dark" } }"#,
        )
        .unwrap();

        let diagnosis = diagnose(store.path(), Some(&source));
        assert!(diagnosis.is_healthy(), "{diagnosis}");
        assert!(diagnosis.source.is_some());
        assert!(diagnosis
            .warnings
            .iter()
            .all(|warning| !warning.contains("difere")));

        let _ = fs::remove_file(store.path());
        let _ = fs::remove_file(source);
    }

    #[test]
    fn reports_invalid_source_as_error() {
        let store = temp_path("invalid");
        let source = temp_path("invalid.lua");
        fs::write(
            &source,
            r#"return { schema_version = 1, theme = { mode = "sepia" } }"#,
        )
        .unwrap();

        let diagnosis = diagnose(&store, Some(&source));
        assert!(!diagnosis.is_healthy());
        assert!(diagnosis.errors.iter().any(|e| e.contains("theme.mode")));

        let _ = fs::remove_file(source);
    }

    #[test]
    fn reports_corrupted_active_state() {
        let store = temp_path("corrupt");
        fs::write(&store, "not a snapshot\n").unwrap();
        let diagnosis = diagnose(&store, None);
        assert!(!diagnosis.is_healthy());
        assert!(diagnosis.active.is_none());

        let _ = fs::remove_file(store);
    }
}
