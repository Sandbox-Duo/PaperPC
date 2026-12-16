//! Deteção de alterações no ficheiro de configuração.
//!
//! A lógica é pura para poder ser testada sem esperar pelo sistema de ficheiros.
//! A aplicação da nova configuração continua a passar pelo worker isolado.

use std::fmt;
use std::fs;
use std::path::Path;
use std::time::SystemTime;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WatchError {
    message: String,
}

impl WatchError {
    fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
        }
    }

    pub fn message(&self) -> &str {
        &self.message
    }
}

impl fmt::Display for WatchError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for WatchError {}

/// Identifica uma versão do ficheiro sem ler o seu conteúdo.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Fingerprint {
    pub modified: Option<SystemTime>,
    pub len: u64,
}

pub fn fingerprint(path: &Path) -> Result<Fingerprint, WatchError> {
    let metadata = fs::metadata(path).map_err(|error| {
        WatchError::new(format!(
            "não foi possível inspecionar '{}': {error}",
            path.display()
        ))
    })?;
    Ok(Fingerprint {
        modified: metadata.modified().ok(),
        len: metadata.len(),
    })
}

/// Exige que uma nova versão se mantenha estável antes de ser aplicada.
///
/// Isto reduz a hipótese de aplicar um ficheiro enquanto está a ser escrito.
#[derive(Debug, Default)]
pub struct Debounce {
    pending: Option<Fingerprint>,
    samples: usize,
}

impl Debounce {
    pub fn new() -> Self {
        Self::default()
    }

    /// Devolve a versão estabilizada quando foi vista `stable_samples` vezes seguidas.
    pub fn observe(&mut self, current: Fingerprint, stable_samples: usize) -> Option<Fingerprint> {
        let stable_samples = stable_samples.max(1);
        if self.pending.as_ref() == Some(&current) {
            self.samples += 1;
        } else {
            self.pending = Some(current.clone());
            self.samples = 1;
        }
        if self.samples >= stable_samples {
            self.samples = 0;
            Some(current)
        } else {
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, UNIX_EPOCH};

    use super::*;

    fn version(seconds: u64, len: u64) -> Fingerprint {
        Fingerprint {
            modified: Some(UNIX_EPOCH + Duration::from_secs(seconds)),
            len,
        }
    }

    #[test]
    fn waits_for_stable_version() {
        let mut debounce = Debounce::new();
        let first = version(1, 10);
        assert_eq!(debounce.observe(first.clone(), 3), None);
        assert_eq!(debounce.observe(first.clone(), 3), None);
        assert_eq!(debounce.observe(first.clone(), 3), Some(first));
    }

    #[test]
    fn new_version_restarts_the_count() {
        let mut debounce = Debounce::new();
        let first = version(1, 10);
        let second = version(2, 20);
        assert_eq!(debounce.observe(first, 2), None);
        assert_eq!(debounce.observe(second.clone(), 2), None);
        assert_eq!(debounce.observe(second.clone(), 2), Some(second));
    }

    #[test]
    fn stable_samples_is_at_least_one() {
        let mut debounce = Debounce::new();
        let first = version(1, 10);
        assert_eq!(debounce.observe(first.clone(), 0), Some(first));
    }
}
