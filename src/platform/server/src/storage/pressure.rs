//! Давление на логическую квоту хранилища: классификация, безопасное
//! обслуживание и фоновый монитор.
//!
//! Модуль не выдаёт пути и имена файлов. Монитор работает по реальному
//! времени сервера и не зависит от игрового времени.

use std::io;
use std::sync::OnceLock;
use std::time::Duration;

use tokio::sync::watch;

use super::coord::coordinator_for;
use super::{MaintenanceInfo, Store};
#[cfg(test)]
pub use app_core::storage_pressure::LEVEL_WARNING;
pub use app_core::storage_pressure::{LEVEL_CRITICAL, LEVEL_OK};
use app_core::storage_pressure::{bytes_over_ok, classify_usage};

/// Период фоновой проверки.
const MONITOR_PERIOD: Duration = Duration::from_secs(60);

/// Сводка давления на квоту. Не содержит путей.
#[allow(dead_code)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pressure {
    pub quota_bytes: u64,
    pub used_bytes: u64,
    pub available_bytes: u64,
    /// Освобождено проходом обслуживания, выполненным этим вызовом
    /// (для `Store::pressure` всегда 0).
    pub freed_bytes: u64,
    pub level: &'static str,
}

/// Сколько осталось занято сверх порога после уборки монитора: для среза,
/// который держит копии, какие можно получить заново.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OverLimit {
    /// Байты сверх порога в посчитанной части: нижняя граница. 0, когда
    /// порог не достигнут или это не доказано.
    pub bytes: u64,
    /// `false` после неполного или неудавшегося замера и до первого замера.
    pub complete: bool,
}

impl OverLimit {
    const UNKNOWN: Self = Self {
        bytes: 0,
        complete: false,
    };
}

fn signal() -> &'static watch::Sender<OverLimit> {
    static SIGNAL: OnceLock<watch::Sender<OverLimit>> = OnceLock::new();
    SIGNAL.get_or_init(|| watch::channel(OverLimit::UNKNOWN).0)
}

/// Приёмник этого числа. Монитор публикует после каждой проверки, даже если
/// число прежнее. Он стартует раньше срезов, поэтому первое значение читают
/// через `borrow_and_update`.
pub fn over_limit() -> watch::Receiver<OverLimit> {
    signal().subscribe()
}

/// `checked` пуст, когда замер не удался.
fn publish(to: &watch::Sender<OverLimit>, checked: Option<OverLimit>) {
    // `send_replace` сохраняет значение и тогда, когда приёмников ещё нет.
    to.send_replace(checked.unwrap_or(OverLimit::UNKNOWN));
}

/// The quota, or less when the disk itself holds less: what is used and what is still free. A neighbour who
/// filled the disk is room to be made just as much as the quota.
fn limit_of(info: &MaintenanceInfo) -> u64 {
    info.physical_free_bytes.map_or(info.quota_bytes, |free| {
        info.quota_bytes
            .min(info.total_used_bytes.saturating_add(free))
    })
}

fn over_of(info: &MaintenanceInfo) -> OverLimit {
    OverLimit {
        bytes: bytes_over_ok(limit_of(info), info.total_used_bytes),
        complete: !info.incomplete,
    }
}

/// Чистая классификация без переполнения: общие пороги в `app_core::storage_pressure`.
pub(super) fn classify(
    quota_bytes: u64,
    used_bytes: u64,
    available_headroom_bytes: u64,
    incomplete: bool,
) -> &'static str {
    if incomplete || available_headroom_bytes == 0 {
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
            limit_of(info),
            info.total_used_bytes,
            info.available_headroom_bytes,
            info.incomplete,
        ),
    }
}

/// The bytes a cleanup has to free for the level to be `ok` again; `None` when that cannot be told: a partial
/// measure.
fn needed_for_ok(info: &MaintenanceInfo) -> Option<u64> {
    if info.incomplete {
        return None;
    }
    let limit = limit_of(info);
    let over = bytes_over_ok(limit, info.total_used_bytes);
    if info.available_headroom_bytes > 0 {
        return Some(over);
    }
    // No room for the next write: its reserve has to fit again too.
    let taken = info
        .total_used_bytes
        .saturating_add(info.atomic_write_reserve_bytes);
    let beyond = taken.checked_sub(limit)?;
    Some(over.max(beyond.saturating_add(1)))
}

impl Store {
    /// What is used over the `ok` level, measured now: for one about to add something big, who cannot wait
    /// for the monitor.
    pub fn over_now(&self) -> io::Result<OverLimit> {
        self.maintenance_info().map(|info| over_of(&info))
    }
}

impl super::SliceStore {
    pub fn over_now(&self) -> io::Result<OverLimit> {
        self.store.over_now()
    }
}

#[allow(dead_code)]
impl Store {
    /// Текущее давление на квоту по `maintenance_info`, без уборки.
    #[cfg(test)]
    pub fn pressure(&self) -> io::Result<Pressure> {
        let info = self.maintenance_info()?;
        Ok(pressure_from_info(&info, 0))
    }

    /// Сначала проверяет давление; только при пороге (warning или critical)
    /// запускает один существующий безопасный проход обслуживания и
    /// пересчитывает результат. Проход удаляет самые старые файлы, пока
    /// уровень не станет `ok`. Вторым возвращает то, что осталось сверх порога.
    pub(super) fn check(&self) -> io::Result<(Pressure, OverLimit)> {
        let info = self.maintenance_info()?;
        let before = pressure_from_info(&info, 0);
        // Until a walk has finished nobody knows how much is too much: nothing goes.
        let unmeasured = coordinator_for(&self.dir).last(None).incomplete;
        if before.level == LEVEL_OK || unmeasured {
            return Ok((before, over_of(&info)));
        }
        let report = self.cleanup_until(needed_for_ok(&info))?;
        if !report.removed_any() {
            return Ok((before, over_of(&info)));
        }
        let left = self.maintenance_info()?;
        let after = pressure_from_info(&left, report.freed_bytes);
        Ok((after, over_of(&left)))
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
            let outcome = tokio::task::spawn_blocking(move || worker.check()).await;
            let checked = match &outcome {
                Ok(Ok((_, over))) => Some(*over),
                _ => None,
            };
            publish(signal(), checked);
            let (state, steady_unreclaimable): (&'static str, bool) = match &outcome {
                Ok(Ok((p, _))) => (p.level, p.level != LEVEL_OK && p.freed_bytes == 0),
                Ok(Err(_)) => ("error", true),
                Err(_) => ("error", true),
            };
            if last_state != Some(state) {
                match outcome {
                    Ok(Ok((p, _))) => eprintln!(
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
        assert_eq!(classify(100, 0, 50, false), LEVEL_OK);
        assert_eq!(classify(100, 84, 10, false), LEVEL_OK);
        assert_eq!(classify(100, 85, 10, false), LEVEL_WARNING);
        assert_eq!(classify(100, 94, 10, false), LEVEL_WARNING);
        assert_eq!(classify(100, 95, 10, false), LEVEL_CRITICAL);
        assert_eq!(classify(100, 100, 10, false), LEVEL_CRITICAL);
    }

    #[test]
    fn unsigned_overflow_boundaries() {
        let m = u64::MAX;
        assert_eq!(classify(m, m, 1, false), LEVEL_CRITICAL);
        assert_eq!(classify(m, 0, m, false), LEVEL_OK);
        let w = (u128::from(m) * 85).div_ceil(100) as u64;
        assert_eq!(classify(m, w - 1, 1, false), LEVEL_OK);
        assert_eq!(classify(m, w, 1, false), LEVEL_WARNING);
        let c = (u128::from(m) * 95).div_ceil(100) as u64;
        assert_eq!(classify(m, c - 1, 1, false), LEVEL_WARNING);
        assert_eq!(classify(m, c, 1, false), LEVEL_CRITICAL);
    }

    #[test]
    fn zero_quota_is_critical() {
        assert_eq!(classify(0, 0, 0, false), LEVEL_CRITICAL);
    }

    #[test]
    fn no_headroom_or_unsafe_scan_is_critical() {
        assert_eq!(classify(100, 0, 0, false), LEVEL_CRITICAL);
        assert_eq!(classify(100, 0, 50, true), LEVEL_CRITICAL);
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

    fn measured(used: u64, unreadable: bool) -> MaintenanceInfo {
        MaintenanceInfo {
            quota_bytes: 100,
            data_used_bytes: used,
            private_used_bytes: 0,
            private_dir_configured: false,
            incomplete: unreadable,
            total_used_bytes: used,
            atomic_write_reserve_bytes: 0,
            available_headroom_bytes: 0,
            physical_free_bytes: None,
            last_cleanup: None,
            limitation: "",
        }
    }

    #[test]
    fn a_partial_measure_gives_what_was_counted_over_the_threshold() {
        let over = |bytes, complete| OverLimit { bytes, complete };
        assert_eq!(over_of(&measured(95, false)), over(11, true));
        assert_eq!(over_of(&measured(95, true)), over(11, false));
        // `critical` alone proves no bytes.
        assert_eq!(over_of(&measured(50, true)), over(0, false));
        assert_eq!(over_of(&measured(50, false)), over(0, true));
    }

    #[test]
    fn a_disk_a_neighbour_filled_counts_as_the_limit() {
        // 100 allowed and 50 used, but the disk has 5 left: 55 is all there is, and 47 is its threshold.
        let short = MaintenanceInfo {
            available_headroom_bytes: 5,
            physical_free_bytes: Some(5),
            ..measured(50, false)
        };
        assert_eq!(over_of(&short).bytes, 4);
        assert_eq!(needed_for_ok(&short), Some(4));
        // Nothing left at all.
        let full = MaintenanceInfo {
            physical_free_bytes: Some(0),
            ..measured(50, false)
        };
        assert_eq!(over_of(&full).bytes, 8);
        assert_eq!(needed_for_ok(&full), Some(8));
        // A roomy disk changes nothing.
        let roomy = MaintenanceInfo {
            available_headroom_bytes: 50,
            physical_free_bytes: Some(1000),
            ..measured(50, false)
        };
        assert_eq!(over_of(&roomy).bytes, 0);
    }

    #[test]
    fn every_check_wakes_the_reader_even_with_the_same_number() {
        let (to, reader) = watch::channel(OverLimit::UNKNOWN);
        drop(reader);
        let same = OverLimit {
            bytes: 7,
            complete: true,
        };
        // Nobody listens yet: the value is kept all the same.
        publish(&to, Some(same));
        let mut reader = to.subscribe();
        assert_eq!(*reader.borrow_and_update(), same);
        assert!(!reader.has_changed().unwrap());
        publish(&to, Some(same));
        assert!(reader.has_changed().unwrap());
        assert_eq!(*reader.borrow_and_update(), same);
        publish(&to, None);
        assert_eq!(*reader.borrow_and_update(), OverLimit::UNKNOWN);
    }

    #[test]
    fn before_the_first_check_nothing_is_known() {
        let first = *over_limit().borrow();
        assert_eq!(
            first,
            OverLimit {
                bytes: 0,
                complete: false
            }
        );
    }

    #[test]
    fn a_check_reports_what_its_own_cleanup_left_over_the_threshold() {
        let dir = std::env::temp_dir().join(format!("hh-over-limit-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        // Nothing here may be removed, so all of the excess stays.
        std::fs::write(dir.join("kept.bin"), [b'k'; 900]).unwrap();
        let (pressure, over) = Store::new(dir.clone(), 1000).check().unwrap();
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(pressure.used_bytes, 900);
        assert_eq!(
            over,
            OverLimit {
                bytes: 51,
                complete: true
            }
        );
    }
}
