//! Medições do ciclo de rendering, independentes do backend.

use std::time::Duration;

use paperpc_core::visibility::RenderingState;

/// Contadores e tempos observáveis de um ciclo de rendering.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FrameStats {
    /// Frames entregues ao adaptador de desenho.
    pub frames_drawn: u64,
    /// Frames desenhados enquanto o estado era `Reduced`.
    pub reduced_draws: u64,
    /// Ticks ignorados porque o estado era `Paused`.
    pub paused_skips: u64,
    /// Ticks ignorados porque `Reduced` ainda não atingiu o intervalo.
    pub throttled_skips: u64,
    /// Chamadas de desenho que falharam; o ciclo continuou.
    pub failed_draws: u64,
    /// Soma do tempo passado dentro das chamadas de desenho.
    pub total_draw_time: Duration,
    /// Pior chamada de desenho observada.
    pub max_draw_time: Duration,
    /// Duração total do ciclo medido.
    pub elapsed: Duration,
    /// Último erro de desenho, retido para diagnóstico.
    pub last_error: Option<String>,
}

impl Default for FrameStats {
    fn default() -> Self {
        Self {
            frames_drawn: 0,
            reduced_draws: 0,
            paused_skips: 0,
            throttled_skips: 0,
            failed_draws: 0,
            total_draw_time: Duration::ZERO,
            max_draw_time: Duration::ZERO,
            elapsed: Duration::ZERO,
            last_error: None,
        }
    }
}

impl FrameStats {
    pub fn record_drawn(&mut self, state: RenderingState, draw_time: Duration) {
        self.frames_drawn += 1;
        if state == RenderingState::Reduced {
            self.reduced_draws += 1;
        }
        self.total_draw_time += draw_time;
        self.max_draw_time = self.max_draw_time.max(draw_time);
    }

    pub fn record_skipped(&mut self, state: RenderingState) {
        match state {
            RenderingState::Paused => self.paused_skips += 1,
            RenderingState::Reduced => self.throttled_skips += 1,
            RenderingState::Active => {}
        }
    }

    pub fn record_failed(&mut self, error: &str) {
        self.failed_draws += 1;
        self.last_error = Some(error.to_owned());
    }

    pub fn set_elapsed(&mut self, elapsed: Duration) {
        self.elapsed = elapsed;
    }

    /// Frames desenhados por segundo, usando a duração total do ciclo.
    pub fn fps(&self) -> f64 {
        if self.elapsed.is_zero() {
            return 0.0;
        }
        self.frames_drawn as f64 / self.elapsed.as_secs_f64()
    }

    /// Média do tempo de desenho por frame, em milissegundos.
    pub fn avg_draw_ms(&self) -> f64 {
        if self.frames_drawn == 0 {
            return 0.0;
        }
        self.total_draw_time.as_secs_f64() * 1_000.0 / self.frames_drawn as f64
    }

    /// Pior tempo de desenho observado, em milissegundos.
    pub fn max_draw_ms(&self) -> f64 {
        self.max_draw_time.as_secs_f64() * 1_000.0
    }

    /// Resumo legível para a CLI e para diagnósticos.
    pub fn summary(&self) -> String {
        format!(
            "frames desenhados={} (reduzidos={}), saltos: pausa={} limitação={}, falhas={}, {:.1} fps, média={:.2} ms, máx={:.2} ms",
            self.frames_drawn,
            self.reduced_draws,
            self.paused_skips,
            self.throttled_skips,
            self.failed_draws,
            self.fps(),
            self.avg_draw_ms(),
            self.max_draw_ms()
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn records_draws_and_skips_by_state() {
        let mut stats = FrameStats::default();
        stats.record_drawn(RenderingState::Active, Duration::from_millis(4));
        stats.record_drawn(RenderingState::Reduced, Duration::from_millis(8));
        stats.record_skipped(RenderingState::Paused);
        stats.record_skipped(RenderingState::Reduced);
        stats.set_elapsed(Duration::from_secs(1));

        assert_eq!(stats.frames_drawn, 2);
        assert_eq!(stats.reduced_draws, 1);
        assert_eq!(stats.paused_skips, 1);
        assert_eq!(stats.throttled_skips, 1);
        assert_eq!(stats.fps(), 2.0);
        assert_eq!(stats.avg_draw_ms(), 6.0);
        assert_eq!(stats.max_draw_ms(), 8.0);
    }

    #[test]
    fn empty_stats_are_safe_to_report() {
        let stats = FrameStats::default();
        assert_eq!(stats.fps(), 0.0);
        assert_eq!(stats.avg_draw_ms(), 0.0);
        assert_eq!(stats.max_draw_ms(), 0.0);
        assert!(stats.summary().contains("frames desenhados=0"));
    }

    #[test]
    fn failure_is_retained_for_diagnosis() {
        let mut stats = FrameStats::default();
        stats.record_failed("dispositivo perdido");
        assert_eq!(stats.failed_draws, 1);
        assert_eq!(stats.last_error.as_deref(), Some("dispositivo perdido"));
    }
}
