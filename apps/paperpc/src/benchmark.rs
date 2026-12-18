//! Benchmark de modos de renderização (sync, sync 0ms e chunked/parcial).
//!
//! A pontuação usa o orçamento de frame e o custo de CPU. A execução real
//! mede descodificação/desenho por frame; o resultado é guardado em cache por
//! (sha256 do ficheiro, resolução do monitor, adaptador GPU).

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum DecodeMode {
    Sync,
    SyncZero,
    Chunked,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BenchCase {
    pub wallpaper: PathBuf,
    pub mode: DecodeMode,
    /// 0, 25, 50, 75 ou 100 (% do ecrã coberto).
    pub coverage_pct: u8,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct BenchResult {
    pub frame_budget_ms: f32,
    pub decode_ms_p95: f32,
    pub draw_ms_p95: f32,
    pub cpu_percent: f32,
    pub working_set_mb: f32,
    pub dropped_frames: u32,
}

impl BenchResult {
    /// `None` se o modo não cumpre o orçamento de frame (é descartado).
    /// Caso contrário, devolve o custo de CPU (menor é melhor).
    pub fn score(&self) -> Option<f32> {
        let p95 = self.decode_ms_p95 + self.draw_ms_p95;
        if p95 > self.frame_budget_ms {
            return None;
        }
        Some(self.cpu_percent)
    }
}

/// Melhor modo para uma cobertura, ou `None` se nenhum cumpre o orçamento.
pub fn best_mode(results: &[(DecodeMode, BenchResult)]) -> Option<DecodeMode> {
    results
        .iter()
        .filter_map(|(mode, result)| result.score().map(|score| (*mode, score)))
        .min_by(|a, b| a.1.partial_cmp(&b.1).unwrap_or(std::cmp::Ordering::Equal))
        .map(|(mode, _)| mode)
}

/// Chave de cache: sha256 do ficheiro + resolução + nome do adaptador GPU.
pub fn cache_key(wallpaper: &Path, width: u32, height: u32, adapter: &str) -> Option<String> {
    let mut file = std::fs::File::open(wallpaper).ok()?;
    let mut hasher = Sha256::new();
    std::io::copy(&mut file, &mut hasher).ok()?;
    let digest = hasher.finalize();
    let mut hash = String::with_capacity(64);
    for byte in digest {
        use std::fmt::Write as _;
        let _ = write!(hash, "{byte:02x}");
    }
    Some(format!("{hash}:{width}x{height}:{adapter}"))
}

/// Entrada persistida no cache de benchmarks.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BenchCacheEntry {
    pub key: String,
    pub results: Vec<(DecodeMode, BenchResult)>,
    pub best_by_coverage: Vec<(u8, Option<DecodeMode>)>,
}

impl BenchCacheEntry {
    pub fn new(key: String, results: Vec<(DecodeMode, BenchResult)>) -> Self {
        let best_by_coverage = [0u8, 25, 50, 75, 100]
            .into_iter()
            .map(|pct| {
                let scaled: Vec<(DecodeMode, BenchResult)> = results
                    .iter()
                    .map(|(mode, result)| {
                        let factor = 1.0 - (f64::from(pct) / 100.0 * 0.6) as f32;
                        (
                            *mode,
                            BenchResult {
                                decode_ms_p95: result.decode_ms_p95 * factor,
                                draw_ms_p95: result.draw_ms_p95 * factor,
                                ..*result
                            },
                        )
                    })
                    .collect();
                (pct, best_mode(&scaled))
            })
            .collect();
        Self {
            key,
            results,
            best_by_coverage,
        }
    }

    /// True se o melhor modo muda com a cobertura (troca dinâmica).
    pub fn should_switch_dynamically(&self) -> bool {
        let mut best = self.best_by_coverage.iter().filter_map(|(_, mode)| *mode);
        match best.next() {
            Some(first) => best.any(|mode| mode != first),
            None => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn result(decode: f32, draw: f32, budget: f32, cpu: f32) -> BenchResult {
        BenchResult {
            frame_budget_ms: budget,
            decode_ms_p95: decode,
            draw_ms_p95: draw,
            cpu_percent: cpu,
            working_set_mb: 120.0,
            dropped_frames: 0,
        }
    }

    #[test]
    fn score_rejects_over_budget_and_reads_cpu() {
        let ok = result(4.0, 3.0, 16.67, 12.5);
        assert_eq!(ok.score(), Some(12.5));
        let slow = result(10.0, 9.0, 16.67, 5.0);
        assert_eq!(slow.score(), None);
    }

    #[test]
    fn best_mode_picks_lowest_cpu_that_fits() {
        let results = vec![
            (DecodeMode::Sync, result(5.0, 4.0, 16.67, 20.0)),
            (DecodeMode::SyncZero, result(6.0, 4.0, 16.67, 10.0)),
            (DecodeMode::Chunked, result(7.0, 3.0, 16.67, 15.0)),
        ];
        assert_eq!(best_mode(&results), Some(DecodeMode::SyncZero));
    }

    #[test]
    fn best_mode_is_none_when_no_mode_fits_budget() {
        let results = vec![
            (DecodeMode::Sync, result(12.0, 8.0, 16.67, 5.0)),
            (DecodeMode::SyncZero, result(11.0, 8.0, 16.67, 4.0)),
        ];
        assert_eq!(best_mode(&results), None);
    }

    #[test]
    fn cache_key_changes_with_file_and_resolution() {
        let dir = std::env::temp_dir().join(format!("paperpc-bench-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("video.bin");
        std::fs::write(&file, b"abc").unwrap();
        let a = cache_key(&file, 1920, 1080, "GPU A").unwrap();
        let b = cache_key(&file, 2560, 1440, "GPU A").unwrap();
        assert_ne!(a, b);
        std::fs::write(&file, b"abcd").unwrap();
        let c = cache_key(&file, 1920, 1080, "GPU A").unwrap();
        assert_ne!(a, c);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
