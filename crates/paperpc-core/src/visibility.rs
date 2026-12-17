//! Regras puras para suspender trabalho gráfico.
//!
//! A plataforma recolhe os factos; este módulo apenas decide o estado. Não
//! altera preferências do utilizador nem interage com o sistema.

/// Presença da superfície gráfica.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Presence {
    Visible,
    /// Minimizada, ocultada ou ecrã desligado.
    Hidden,
    /// Aplicação em fullscreen/jogo, ou uma janela a cobrir todo o monitor,
    /// detectada pela plataforma.
    Fullscreen,
}

/// Estado de energia reportado pela plataforma.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PowerState {
    Normal,
    LowPower,
}

/// Factos de entrada para a decisão.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VisibilityInput {
    pub presence: Presence,
    pub power: PowerState,
    /// Preferência persistente do utilizador; nunca é alterada aqui.
    pub user_paused: bool,
}

/// Estado de trabalho gráfico pretendido.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RenderingState {
    Active,
    /// Reduzir trabalho, por exemplo baixar FPS; não parar por completo.
    Reduced,
    /// Suspender atualizações e libertar recursos gráficos.
    Paused,
}

/// Decide o estado a partir dos factos, sem os modificar.
pub fn decide(input: VisibilityInput) -> RenderingState {
    if input.user_paused {
        return RenderingState::Paused;
    }

    match input.presence {
        Presence::Hidden | Presence::Fullscreen => RenderingState::Paused,
        Presence::Visible => match input.power {
            PowerState::Normal => RenderingState::Active,
            PowerState::LowPower => RenderingState::Reduced,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn input(presence: Presence, power: PowerState, user_paused: bool) -> VisibilityInput {
        VisibilityInput {
            presence,
            power,
            user_paused,
        }
    }

    #[test]
    fn visible_and_normal_is_active() {
        assert_eq!(
            decide(input(Presence::Visible, PowerState::Normal, false)),
            RenderingState::Active
        );
    }

    #[test]
    fn hidden_or_fullscreen_pauses() {
        assert_eq!(
            decide(input(Presence::Hidden, PowerState::Normal, false)),
            RenderingState::Paused
        );
        assert_eq!(
            decide(input(Presence::Fullscreen, PowerState::Normal, false)),
            RenderingState::Paused
        );
    }

    #[test]
    fn low_power_reduces_while_visible() {
        assert_eq!(
            decide(input(Presence::Visible, PowerState::LowPower, false)),
            RenderingState::Reduced
        );
        assert_eq!(
            decide(input(Presence::Fullscreen, PowerState::LowPower, false)),
            RenderingState::Paused
        );
    }

    #[test]
    fn user_pause_wins_and_is_preserved() {
        let input = input(Presence::Visible, PowerState::Normal, true);
        assert_eq!(decide(input), RenderingState::Paused);
        // A decisão não altera a preferência de origem.
        assert!(input.user_paused);
    }
}
