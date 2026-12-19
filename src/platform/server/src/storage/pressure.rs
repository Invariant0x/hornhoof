//! Давление на логическую квоту хранилища: классификация, безопасное
//! обслуживание и фоновый монитор.
//!
//! Модуль не выдаёт пути и имена файлов. Монитор работает по реальному
//! времени сервера и не зависит от игрового времени.

use std::io;
use std::time::Duration;

use serde::Serialize;

use super::{MaintenanceInfo, Store};
#[cfg(test)]
pub use app_core::storage_pressure::LEVEL_WARNING;
use app_core::storage_pressure::classify_usage;
pub use app_core::storage_pressure::{LEVEL_CRITICAL, LEVEL_OK};

/// Период фоновой проверки.
const MONITOR_PERIOD: Duration = Duration::from_secs(60);

/// Сводка давления на квоту. Не содержит путей.
#[allow(dead_code)]
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Pressure {
    pub quota_bytes: u64,
    pub used_bytes: u64,
    pub available_bytes: u64,
    /// Освобождено проходом обслуживания, выполненным этим вызовом
    /// (для `Store::pressure` всегда 0).
    pub freed_bytes: u64,
    pub level: &'static str,
}

/// Чистая классификация без переполнения: общие пороги в `app_core::storage_pressure`.
pub(super) fn classify(
    quota_bytes: u64,
    used_bytes: u64,
    available_headroom_bytes: u64,
    scan_truncated: bool,
    private_dir_unreadable: bool,
) -> &'static str {
    if scan_truncated || private_dir_unreadable || available_headroom_bytes == 0 {
        LEVEL_CRITICAL
    } else {
        classify_usage(quota_bytes, used_bytes)
    }
}

fn pressure_from_info(info: &MaintenanceInfo, freed_bytes: u64) -> Pressure {
    Pressure {
        quota_bytes: info.quota_bytes,
        used_bytes: info.total_used_bytes,
        available_bytes: info.available_headroom_bytes,
        freed_bytes,
        level: classify(
            info.quota_bytes,
            info.total_used_bytes,
            info.available_headroom_bytes,
            info.scan_truncated,
            info.private_dir_unreadable,
        ),
    }
}

#[allow(dead_code)]
impl Store {
    /// Текущее давление на квоту по `maintenance_info`.
    pub fn pressure(&self) -> io::Result<Pressure> {
        let info = self.maintenance_info()?;
        Ok(pressure_from_info(&info, 0))
    }

    /// Сначала проверяет давление; только при пороге (warning или critical)
    /// запускает один существующий безопасный `run_maintenance` и
    /// пересчитывает результат.
    pub fn maintain(&self) -> io::Result<Pressure> {
        let before = self.pressure()?;
        if before.level == LEVEL_OK {
            return Ok(before);
        }
        let report = self.run_maintenance()?;
        if !report.removed_any() {
            return Ok(before);
        }
        let mut after = self.pressure()?;
        after.freed_bytes = report.freed_bytes;
        Ok(after)
    }
}

/// Фоновый монитор: первая проверка сразу, затем раз в 60 секунд с мягким
/// экспоненциальным backoff (до 5 минут), если давление остаётся устойчивым
/// и очистка ничего не освобождает. Тяжёлая работа с диском идёт в
/// `spawn_blocking`. Ошибки не останавливают цикл; сообщения печатаются
/// только при смене состояния и без путей.
#[allow(dead_code)]
pub fn start_pressure_monitor() -> tokio::task::JoinHandle<()> {
    const MAX_BACKOFF: Duration = Duration::from_secs(300);
    tokio::spawn(async move {
        let store = Store::configured();
        let mut last_state: Option<&'static str> = None;
        let mut delay = MONITOR_PERIOD;
        loop {
            let worker = store.clone();
            let outcome = tokio::task::spawn_blocking(move || worker.maintain()).await;
            let (state, steady_unreclaimable): (&'static str, bool) = match &outcome {
                Ok(Ok(p)) => (p.level, p.level != LEVEL_OK && p.freed_bytes == 0),
                Ok(Err(_)) => ("error", true),
                Err(_) => ("error", true),
            };
            if last_state != Some(state) {
                match outcome {
                    Ok(Ok(p)) => eprintln!(
                        "Хранилище: уровень давления «{}», занято {} из {} байт, доступно {}",
                        p.level, p.used_bytes, p.quota_bytes, p.available_bytes
                    ),
                    Ok(Err(e)) => eprintln!(
                        "Хранилище: не удалось проверить давление (тип ошибки: {:?})",
                        e.kind()
                    ),
                    Err(_) => eprintln!("Хранилище: задача проверки давления прервана"),
                }
                last_state = Some(state);
                delay = MONITOR_PERIOD;
            } else if steady_unreclaimable {
                delay = (delay * 2).min(MAX_BACKOFF);
            } else {
                delay = MONITOR_PERIOD;
            }
            tokio::time::sleep(delay).await;
        }
    })
}

#[cfg(test)]
mod pressure_tests {
    use super::*;

    #[test]
    fn thresholds_on_small_quota() {
        assert_eq!(classify(100, 0, 50, false, false), LEVEL_OK);
        assert_eq!(classify(100, 84, 10, false, false), LEVEL_OK);
        assert_eq!(classify(100, 85, 10, false, false), LEVEL_WARNING);
        assert_eq!(classify(100, 94, 10, false, false), LEVEL_WARNING);
        assert_eq!(classify(100, 95, 10, false, false), LEVEL_CRITICAL);
        assert_eq!(classify(100, 100, 10, false, false), LEVEL_CRITICAL);
    }

    #[test]
    fn unsigned_overflow_boundaries() {
        let m = u64::MAX;
        assert_eq!(classify(m, m, 1, false, false), LEVEL_CRITICAL);
        assert_eq!(classify(m, 0, m, false, false), LEVEL_OK);
        let w = (u128::from(m) * 85).div_ceil(100) as u64;
        assert_eq!(classify(m, w - 1, 1, false, false), LEVEL_OK);
        assert_eq!(classify(m, w, 1, false, false), LEVEL_WARNING);
        let c = (u128::from(m) * 95).div_ceil(100) as u64;
        assert_eq!(classify(m, c - 1, 1, false, false), LEVEL_WARNING);
        assert_eq!(classify(m, c, 1, false, false), LEVEL_CRITICAL);
    }

    #[test]
    fn zero_quota_is_critical() {
        assert_eq!(classify(0, 0, 0, false, false), LEVEL_CRITICAL);
    }

    #[test]
    fn no_headroom_or_unsafe_scan_is_critical() {
        assert_eq!(classify(100, 0, 0, false, false), LEVEL_CRITICAL);
        assert_eq!(classify(100, 0, 50, true, false), LEVEL_CRITICAL);
        assert_eq!(classify(100, 0, 50, false, true), LEVEL_CRITICAL);
    }

    #[test]
    fn serializes_camel_case_without_paths() {
        let p = Pressure {
            quota_bytes: 10,
            used_bytes: 9,
            available_bytes: 1,
            freed_bytes: 2,
            level: LEVEL_WARNING,
        };
        let v = serde_json::to_value(&p).unwrap();
        let obj = v.as_object().unwrap();
        assert_eq!(obj.len(), 5);
        for key in [
            "quotaBytes",
            "usedBytes",
            "availableBytes",
            "freedBytes",
            "level",
        ] {
            assert!(obj.contains_key(key), "нет поля {key}");
        }
        assert_eq!(obj["level"], "warning");
    }

    #[test]
    fn pressure_on_missing_dir_reports_zero_usage() {
        let dir = std::env::temp_dir().join(format!(
            "hornhoof-pressure-test-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        let store = Store::new(dir, 1_000_000);
        let p = store.pressure().unwrap();
        assert_eq!(p.used_bytes, 0);
        assert_eq!(p.quota_bytes, 1_000_000);
        assert_eq!(p.freed_bytes, 0);
    }
}
