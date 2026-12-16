//! Modelo declarativo de widgets e regras puras do seu ciclo.
//!
//! Ainda não existe UI nem renderização: este módulo apenas define o que um
//! widget é, que capacidades pode pedir e quando deve estar ativo. Uma falha
//! de um widget traduz-se num estado, não numa exceção para o resto do sistema.

use std::fmt;

/// Identificador estável de um widget, por exemplo `clock` ou `system-monitor`.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct WidgetId(String);

impl WidgetId {
    pub fn new(value: &str) -> Result<Self, WidgetError> {
        let valid = !value.is_empty()
            && value.len() <= 64
            && value.bytes().all(|byte| {
                byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-' || byte == b'_'
            });
        if valid {
            Ok(Self(value.to_owned()))
        } else {
            Err(WidgetError::new(format!(
                "id de widget inválido: '{value}' (minúsculas, dígitos, '-' e '_')"
            )))
        }
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for WidgetId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// Capacidades que um widget pode pedir. Negadas por omissão.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Capability {
    Clock,
    Files,
    Network,
    Media,
    SystemInfo,
    Clipboard,
}

impl Capability {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Clock => "clock",
            Self::Files => "files",
            Self::Network => "network",
            Self::Media => "media",
            Self::SystemInfo => "system-info",
            Self::Clipboard => "clipboard",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "clock" => Some(Self::Clock),
            "files" => Some(Self::Files),
            "network" => Some(Self::Network),
            "media" => Some(Self::Media),
            "system-info" => Some(Self::SystemInfo),
            "clipboard" => Some(Self::Clipboard),
            _ => None,
        }
    }
}

/// Conjunto de capacidades concedidas explicitamente.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Permissions {
    granted: Vec<Capability>,
}

impl Permissions {
    pub fn none() -> Self {
        Self::default()
    }

    pub fn from_capabilities(capabilities: impl IntoIterator<Item = Capability>) -> Self {
        let mut granted = Vec::new();
        for capability in capabilities {
            if !granted.contains(&capability) {
                granted.push(capability);
            }
        }
        Self { granted }
    }

    pub fn allows(&self, capability: Capability) -> bool {
        self.granted.contains(&capability)
    }

    pub fn granted(&self) -> &[Capability] {
        &self.granted
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WidgetError {
    message: String,
}

impl WidgetError {
    fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
        }
    }

    pub fn message(&self) -> &str {
        &self.message
    }
}

impl fmt::Display for WidgetError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for WidgetError {}

/// Descrição estática de um widget. Não contém código executável.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WidgetManifest {
    pub id: WidgetId,
    pub name: String,
    pub version: String,
    /// Capacidades pedidas pelo widget; podem ou não ser concedidas.
    pub requested: Vec<Capability>,
}

impl WidgetManifest {
    pub fn new(
        id: &str,
        name: &str,
        version: &str,
        requested: &[Capability],
    ) -> Result<Self, WidgetError> {
        if name.trim().is_empty() {
            return Err(WidgetError::new("nome do widget em falta"));
        }
        if version.trim().is_empty() {
            return Err(WidgetError::new("versão do widget em falta"));
        }
        let mut unique = Vec::new();
        for capability in requested {
            if !unique.contains(capability) {
                unique.push(*capability);
            }
        }
        Ok(Self {
            id: WidgetId::new(id)?,
            name: name.to_owned(),
            version: version.to_owned(),
            requested: unique,
        })
    }
}

/// Pedido de ativação de um widget.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActivationRequest {
    pub manifest: WidgetManifest,
    pub granted: Permissions,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActivatedWidget {
    pub id: WidgetId,
    pub granted: Permissions,
}

/// Ativa um widget só quando todas as capacidades pedidas foram concedidas.
///
/// Isto é uma regra declarativa; não demonstra isolamento em runtime.
pub fn activate(request: ActivationRequest) -> Result<ActivatedWidget, WidgetError> {
    for capability in &request.manifest.requested {
        if !request.granted.allows(*capability) {
            return Err(WidgetError::new(format!(
                "widget '{}' pediu a capacidade '{}' sem permissão",
                request.manifest.id,
                capability.as_str()
            )));
        }
    }
    Ok(ActivatedWidget {
        id: request.manifest.id,
        granted: request.granted,
    })
}

/// Estado de um widget depois de uma tentativa de operação.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WidgetState {
    Inactive,
    Active,
    /// O widget falhou e foi contido; o resto do sistema continua.
    Failed(String),
}

/// Falha ao atualizar um widget: o estado passa a `Failed`, sem propagar pânico.
pub fn contain_failure(state: &mut WidgetState, error: impl Into<String>) {
    let message = error.into();
    *state = WidgetState::Failed(message);
}

/// Manifesto do widget Clock. É o único widget declarado nesta fatia.
pub fn clock_manifest() -> WidgetManifest {
    WidgetManifest::new("clock", "Relógio", "0.1.0", &[Capability::Clock])
        .expect("o manifesto do Clock é válido")
}

/// Estado declarativo do Clock: inativo se não estiver na lista de ativos,
/// ativo se tiver a capacidade `Clock` concedida e falhado se faltar.
///
/// Não executa nem desenha nada; não assume outras extensões.
pub fn clock_state(
    enabled_ids: &[String],
    granted: &Permissions,
) -> Result<WidgetState, WidgetError> {
    let manifest = clock_manifest();
    if !enabled_ids.iter().any(|id| id == manifest.id.as_str()) {
        return Ok(WidgetState::Inactive);
    }
    match activate(ActivationRequest {
        manifest,
        granted: granted.clone(),
    }) {
        Ok(_) => Ok(WidgetState::Active),
        Err(error) => Ok(WidgetState::Failed(error.message().to_owned())),
    }
}

/// Um gate simples de renderização de widgets: só ativos e visíveis desenham.
pub fn should_draw(state: &WidgetState, rendering: crate::visibility::RenderingState) -> bool {
    matches!(state, WidgetState::Active)
        && matches!(
            rendering,
            crate::visibility::RenderingState::Active | crate::visibility::RenderingState::Reduced
        )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::visibility::{decide, PowerState, Presence, RenderingState, VisibilityInput};

    fn manifest() -> WidgetManifest {
        WidgetManifest::new("clock", "Relógio", "0.1.0", &[Capability::Clock]).unwrap()
    }

    #[test]
    fn validates_widget_ids() {
        assert!(WidgetId::new("system-monitor").is_ok());
        assert!(WidgetId::new("weather_app").is_ok());
        assert!(WidgetId::new("Clock").is_err());
        assert!(WidgetId::new("clock widget").is_err());
        assert!(WidgetId::new("").is_err());
    }

    #[test]
    fn denies_missing_capability() {
        let error = activate(ActivationRequest {
            manifest: manifest(),
            granted: Permissions::none(),
        })
        .unwrap_err();
        assert!(error.message().contains("clock"), "{error}");
    }

    #[test]
    fn grants_when_capability_is_present() {
        let activated = activate(ActivationRequest {
            manifest: manifest(),
            granted: Permissions::from_capabilities([Capability::Clock]),
        })
        .unwrap();
        assert_eq!(activated.id.as_str(), "clock");
        assert!(activated.granted.allows(Capability::Clock));
    }

    #[test]
    fn contains_failure_without_affecting_other_widgets() {
        let mut clock = WidgetState::Active;
        let system = WidgetState::Active;
        contain_failure(&mut clock, "sem dados");
        assert_eq!(clock, WidgetState::Failed("sem dados".to_owned()));
        assert_eq!(system, WidgetState::Active);
    }

    #[test]
    fn draw_gate_respects_state_and_rendering() {
        assert!(should_draw(&WidgetState::Active, RenderingState::Active));
        assert!(should_draw(&WidgetState::Active, RenderingState::Reduced));
        assert!(!should_draw(&WidgetState::Active, RenderingState::Paused));
        assert!(!should_draw(
            &WidgetState::Failed("x".to_owned()),
            RenderingState::Active
        ));
        assert!(!should_draw(&WidgetState::Inactive, RenderingState::Active));
    }

    #[test]
    fn clock_manifest_is_valid_and_named_clock() {
        let manifest = clock_manifest();
        assert_eq!(manifest.id.as_str(), "clock");
        assert_eq!(manifest.name, "Relógio");
        assert!(manifest.requested.contains(&Capability::Clock));
    }

    #[test]
    fn clock_is_inactive_when_not_explicitly_enabled() {
        let granted = Permissions::from_capabilities([Capability::Clock]);
        let state = clock_state(&[], &granted).unwrap();
        assert_eq!(state, WidgetState::Inactive);
        // Outros ids não fazem o clock ficar ativo.
        let others = vec!["weather".to_owned()];
        assert_eq!(
            clock_state(&others, &granted).unwrap(),
            WidgetState::Inactive
        );
    }

    #[test]
    fn clock_is_active_only_with_capability_granted() {
        let enabled = vec!["clock".to_owned()];
        let state = clock_state(
            &enabled,
            &Permissions::from_capabilities([Capability::Clock]),
        )
        .unwrap();
        assert_eq!(state, WidgetState::Active);

        let failed = clock_state(&enabled, &Permissions::none()).unwrap();
        assert_eq!(
            failed,
            WidgetState::Failed(
                "widget 'clock' pediu a capacidade 'clock' sem permissão".to_owned()
            )
        );
        assert!(!should_draw(&failed, RenderingState::Active));
    }

    #[test]
    fn widget_gate_pauses_with_visibility_policy() {
        let paused = decide(VisibilityInput {
            presence: Presence::Fullscreen,
            power: PowerState::Normal,
            user_paused: false,
        });
        assert!(!should_draw(&WidgetState::Active, paused));
    }
}
