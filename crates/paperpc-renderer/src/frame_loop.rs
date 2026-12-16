//! Ciclo de frames: traduz o estado da política em desenho ou pausa.

use std::time::{Duration, Instant};

use paperpc_core::visibility::RenderingState;

use crate::stats::FrameStats;
use crate::surface::Surface;

/// Cadência usada em `Reduced` até haver med primeiro com hardware de referência.
pub const DEFAULT_REDUCED_INTERVAL: Duration = Duration::from_millis(100);

/// Resultado observável de um tick.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FrameOutcome {
    Drawn,
    Skipped,
    /// O adaptador falhou; o erro ficou em `FrameStats::last_error`.
    Failed,
}

/// Ciclo de renderização sem recursos nativos e sem thread própria.
pub struct RenderLoop {
    surface: Surface,
    stats: FrameStats,
    reduced_interval: Duration,
    last_reduced_draw: Option<Instant>,
}

impl RenderLoop {
    pub fn new(surface: Surface) -> Self {
        Self {
            surface,
            stats: FrameStats::default(),
            reduced_interval: DEFAULT_REDUCED_INTERVAL,
            last_reduced_draw: None,
        }
    }

    /// Intervalo mínimo entre frames quando o estado é `Reduced`.
    pub fn with_reduced_interval(mut self, interval: Duration) -> Self {
        self.reduced_interval = interval;
        self
    }

    pub fn surface(&self) -> &Surface {
        &self.surface
    }

    pub fn surface_mut(&mut self) -> &mut Surface {
        &mut self.surface
    }

    pub fn stats(&self) -> &FrameStats {
        &self.stats
    }

    /// Avança um tick. `now` é o relógio lógico usado pelo limite de `Reduced`.
    ///
    /// Falhas de desenho são contidas: ficam registadas e o ciclo continua.
    pub fn tick<F>(&mut self, state: RenderingState, now: Instant, mut draw: F) -> FrameOutcome
    where
        F: FnMut() -> Result<(), String>,
    {
        if state == RenderingState::Paused {
            self.stats.record_skipped(state);
            return FrameOutcome::Skipped;
        }

        if state == RenderingState::Reduced {
            let due = match self.last_reduced_draw {
                None => true,
                Some(last) => now
                    .checked_duration_since(last)
                    .is_some_and(|elapsed| elapsed >= self.reduced_interval),
            };
            if !due {
                self.stats.record_skipped(state);
                return FrameOutcome::Skipped;
            }
            self.last_reduced_draw = Some(now);
        }

        let started = Instant::now();
        let result = draw();
        let draw_time = started.elapsed();
        match result {
            Ok(()) => {
                self.stats.record_drawn(state, draw_time);
                FrameOutcome::Drawn
            }
            Err(error) => {
                self.stats.record_failed(&error);
                FrameOutcome::Failed
            }
        }
    }

    /// Consome o ciclo e devolve o relatório com a duração total observada.
    pub fn into_stats(mut self, elapsed: Duration) -> FrameStats {
        self.stats.set_elapsed(elapsed);
        self.stats
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;
    use std::time::Duration;

    use super::*;

    #[test]
    fn paused_state_never_draws() {
        let mut cycle = RenderLoop::new(Surface::new(64, 48).unwrap());
        let outcome = cycle.tick(RenderingState::Paused, Instant::now(), || {
            panic!("pausado não deve desenhar")
        });
        assert_eq!(outcome, FrameOutcome::Skipped);
        assert_eq!(cycle.stats().paused_skips, 1);
        assert_eq!(cycle.stats().frames_drawn, 0);
    }

    #[test]
    fn active_state_draws_every_tick() {
        let mut cycle = RenderLoop::new(Surface::new(64, 48).unwrap());
        for _ in 0..3 {
            assert_eq!(
                cycle.tick(RenderingState::Active, Instant::now(), || Ok(())),
                FrameOutcome::Drawn
            );
        }
        assert_eq!(cycle.stats().frames_drawn, 3);
        assert_eq!(cycle.stats().paused_skips, 0);
    }

    #[test]
    fn reduced_state_limits_draws_to_the_interval() {
        let mut cycle = RenderLoop::new(Surface::new(64, 48).unwrap())
            .with_reduced_interval(Duration::from_millis(100));
        let start = Instant::now();
        assert_eq!(
            cycle.tick(RenderingState::Reduced, start, || Ok(())),
            FrameOutcome::Drawn
        );
        assert_eq!(
            cycle.tick(
                RenderingState::Reduced,
                start + Duration::from_millis(50),
                || { panic!("dentro do intervalo não deve desenhar") }
            ),
            FrameOutcome::Skipped
        );
        assert_eq!(
            cycle.tick(
                RenderingState::Reduced,
                start + Duration::from_millis(100),
                || { Ok(()) }
            ),
            FrameOutcome::Drawn
        );
        assert_eq!(cycle.stats().reduced_draws, 2);
        assert_eq!(cycle.stats().throttled_skips, 1);
    }

    #[test]
    fn draw_failure_is_contained() {
        let mut cycle = RenderLoop::new(Surface::new(64, 48).unwrap());
        let calls = Arc::new(AtomicUsize::new(0));
        let counter = Arc::clone(&calls);
        for attempt in 0..2 {
            let outcome = cycle.tick(RenderingState::Active, Instant::now(), || {
                counter.fetch_add(1, Ordering::SeqCst);
                if attempt == 0 {
                    Err("dispositivo perdido".to_owned())
                } else {
                    Ok(())
                }
            });
            assert_eq!(
                outcome,
                if attempt == 0 {
                    FrameOutcome::Failed
                } else {
                    FrameOutcome::Drawn
                }
            );
        }
        assert_eq!(calls.load(Ordering::SeqCst), 2);
        assert_eq!(cycle.stats().failed_draws, 1);
        assert_eq!(cycle.stats().frames_drawn, 1);
        assert_eq!(
            cycle.stats().last_error.as_deref(),
            Some("dispositivo perdido")
        );
    }

    #[test]
    fn surface_can_be_resized_by_the_adapter() {
        let mut cycle = RenderLoop::new(Surface::new(64, 48).unwrap());
        assert!(cycle.surface_mut().resize(640, 360));
        assert_eq!(cycle.surface().area(), 230_400);
        let stats = cycle.into_stats(Duration::from_secs(1));
        assert_eq!(stats.elapsed, Duration::from_secs(1));
    }
}
