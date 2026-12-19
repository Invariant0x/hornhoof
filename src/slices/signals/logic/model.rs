//! Доменная модель среза worlds/ship/signals (F58):
//! - Живая игровая вахта отдела связи при Play и назначенном нанятом сотруднике:
//!   общий пульт мостика до постройки Радиорубки (отсек 07), параллельное наблюдение
//!   по ближним и дальним каналам после постройки и корректный откат при потере отсека;
//! - Непрерывный поток игровых сигналов с учётом активного времени вахты и событий мира;
//! - Жёсткий режим радиомолчания и идемпотентная передача без перезаписи и удвоения счётчика;
//! - Строгая изоляция: никаких платных вызовов, реальных писем или внешних сообщений.

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};

/// Номер отсека «Радиорубка» с внешней антенной в каталоге верфи (`worlds/ship/shipyard`).
pub const ANTENNA_MODULE_ID: u8 = 7;
pub const MAX_SIGNALS: usize = 64;
pub const MAX_EVENT_LOG: usize = 80;
pub const MAX_CALLSIGN_CHARS: usize = 48;
pub const MAX_SUBJECT_CHARS: usize = 140;
pub const MAX_BODY_CHARS: usize = 1200;
pub const MAX_REPLY_CHARS: usize = 1000;
pub const MAX_REASON_CHARS: usize = 200;
pub const DEFAULT_WATCH_INTERVAL_MS: u64 = 12_000;
pub const MIN_WATCH_INTERVAL_MS: u64 = 500;
pub const MAX_WATCH_INTERVAL_MS: u64 = 60_000;
/// Скорость корабля в мире Hornhoof (км/с активного полёта).
pub const SHIP_SPEED_KM_PER_SEC: u64 = 103;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum SignalChannel {
    LocalBeacon,
    DockingControl,
    DeepRelay,
    DistressBand,
}

impl SignalChannel {
    pub fn all() -> &'static [SignalChannel] {
        &[
            Self::LocalBeacon,
            Self::DockingControl,
            Self::DeepRelay,
            Self::DistressBand,
        ]
    }

    pub fn requires_antenna(self) -> bool {
        matches!(self, Self::DeepRelay | Self::DistressBand)
    }

    pub fn code(self) -> &'static str {
        match self {
            Self::LocalBeacon => "local-beacon",
            Self::DockingControl => "docking-control",
            Self::DeepRelay => "deep-relay",
            Self::DistressBand => "distress-band",
        }
    }

    pub fn is_available(self, antenna_built: bool) -> bool {
        !self.requires_antenna() || antenna_built
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum WatchMode {
    SharedBridge,
    ParallelAntenna,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum WatchActivity {
    Running,
    Paused,
    IdleNoOfficer,
    OfficerDeparted,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum OfficerStatus {
    Unassigned,
    Active,
    Departed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum SignalSeverity {
    Routine,
    Advisory,
    Priority,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum SignalStatus {
    Incoming,
    Drafted,
    Transmitted,
    Dismissed,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CrewData {
    #[serde(default)]
    pub members: Vec<MemberRow>,
    #[serde(default)]
    pub subscriptions: Vec<SubscriptionRow>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MemberRow {
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub role: String,
    #[serde(default)]
    pub kind: String,
    #[serde(default)]
    pub subscription_id: Option<String>,
    #[serde(default)]
    pub machine_id: Option<String>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SubscriptionRow {
    pub id: String,
    #[serde(default)]
    pub profile_id: Option<String>,
    #[serde(default)]
    pub machine_id: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HiredOfficer {
    pub id: String,
    pub name: String,
    pub role: String,
    pub subscription_id: String,
    pub profile_id: Option<String>,
    pub machine_id: Option<String>,
}

impl CrewData {
    pub fn from_value(val: Option<Value>) -> Self {
        val.and_then(|v| serde_json::from_value(v).ok())
            .unwrap_or_default()
    }

    pub fn hired_officers(&self) -> Vec<HiredOfficer> {
        self.members
            .iter()
            .filter(|m| m.kind == "agent" && !m.id.trim().is_empty())
            .map(|m| {
                let sub = m
                    .subscription_id
                    .as_deref()
                    .and_then(|sid| self.subscriptions.iter().find(|s| s.id == sid));
                HiredOfficer {
                    id: m.id.clone(),
                    name: if m.name.trim().is_empty() {
                        m.id.clone()
                    } else {
                        m.name.clone()
                    },
                    role: m.role.clone(),
                    subscription_id: m.subscription_id.clone().unwrap_or_default(),
                    profile_id: sub.and_then(|s| s.profile_id.clone()),
                    machine_id: m
                        .machine_id
                        .clone()
                        .or_else(|| sub.and_then(|s| s.machine_id.clone())),
                }
            })
            .collect()
    }

    pub fn active_officer(&self, id: &str) -> Option<HiredOfficer> {
        self.hired_officers().into_iter().find(|o| o.id == id)
    }

    pub fn officer_status(&self, officer_id: Option<&str>) -> OfficerStatus {
        match officer_id {
            None => OfficerStatus::Unassigned,
            Some(id) if self.active_officer(id).is_some() => OfficerStatus::Active,
            Some(_) => OfficerStatus::Departed,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DraftReply {
    pub text: String,
    pub rationale: String,
    pub author_id: String,
    pub author_name: String,
    pub drafted_at: u64,
    #[serde(default)]
    pub inbox_letter_id: Option<String>,
    #[serde(default)]
    pub deduplicated: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InWorldTransmission {
    pub id: String,
    pub channel: SignalChannel,
    pub text: String,
    pub approved_by: String,
    pub transmitted_at: u64,
    pub in_world_only: bool,
    pub external_delivery: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SignalRecord {
    pub id: String,
    pub channel: SignalChannel,
    pub callsign: String,
    pub subject: String,
    pub body: String,
    pub severity: SignalSeverity,
    pub received_at: u64,
    #[serde(default)]
    pub watch_cycle: u64,
    #[serde(default)]
    pub autonomous: bool,
    pub status: SignalStatus,
    #[serde(default)]
    pub proposed_reply: Option<DraftReply>,
    #[serde(default)]
    pub transmission: Option<InWorldTransmission>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CommsLogEntry {
    pub id: String,
    pub at: u64,
    pub kind: String,
    pub summary: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct SignalsStore {
    pub revision: u64,
    #[serde(default)]
    pub watch_revision: u64,
    #[serde(default)]
    pub duty_officer_id: Option<String>,
    #[serde(default)]
    pub radio_silence: bool,
    #[serde(default)]
    pub radio_silence_reason: String,
    #[serde(default)]
    pub watch_cycle: u64,
    #[serde(default)]
    pub active_watch_ms: u64,
    #[serde(default)]
    pub last_tick_at_ms: Option<u64>,
    #[serde(default)]
    pub last_signal_at_watch_ms: u64,
    #[serde(default)]
    pub last_antenna_built: Option<bool>,
    #[serde(default)]
    pub transmitted_count: u64,
    #[serde(default)]
    pub blocked_outgoing_count: u64,
    #[serde(default)]
    pub signals: Vec<SignalRecord>,
    #[serde(default)]
    pub event_log: Vec<CommsLogEntry>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IngestSignalDraft {
    pub channel: SignalChannel,
    pub callsign: String,
    pub subject: String,
    pub body: String,
    #[serde(default = "default_severity")]
    pub severity: SignalSeverity,
}

fn default_severity() -> SignalSeverity {
    SignalSeverity::Routine
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ModelError {
    Validation(String),
    NotFound(String),
    LimitReached(String),
    OfficerRequired(String),
    OfficerNotFound(String),
    OfficerDeparted(String),
    AntennaRequired(String),
    RadioSilenceActive(String),
    DraftRequired(String),
    AlreadyTransmitted(String),
    SignalDismissed(String),
}

impl ModelError {
    pub fn message(&self) -> String {
        match self {
            Self::Validation(m)
            | Self::NotFound(m)
            | Self::LimitReached(m)
            | Self::OfficerRequired(m)
            | Self::OfficerNotFound(m)
            | Self::OfficerDeparted(m)
            | Self::AntennaRequired(m)
            | Self::RadioSilenceActive(m)
            | Self::DraftRequired(m)
            | Self::AlreadyTransmitted(m)
            | Self::SignalDismissed(m) => m.clone(),
        }
    }

    pub fn code(&self) -> &'static str {
        match self {
            Self::Validation(_) => "validation_error",
            Self::NotFound(_) => "not_found",
            Self::LimitReached(_) => "limit_reached",
            Self::OfficerRequired(_) => "officer_required",
            Self::OfficerNotFound(_) => "officer_not_found",
            Self::OfficerDeparted(_) => "officer_departed",
            Self::AntennaRequired(_) => "antenna_required",
            Self::RadioSilenceActive(_) => "radio_silence_active",
            Self::DraftRequired(_) => "draft_required",
            Self::AlreadyTransmitted(_) => "already_transmitted",
            Self::SignalDismissed(_) => "signal_dismissed",
        }
    }
}

pub fn has_antenna(modules: &BTreeSet<u8>) -> bool {
    modules.contains(&ANTENNA_MODULE_ID)
}

pub fn watch_mode(antenna_built: bool) -> WatchMode {
    if antenna_built {
        WatchMode::ParallelAntenna
    } else {
        WatchMode::SharedBridge
    }
}

pub fn watch_activity(paused: bool, officer_status: OfficerStatus) -> WatchActivity {
    if paused {
        WatchActivity::Paused
    } else {
        match officer_status {
            OfficerStatus::Active => WatchActivity::Running,
            OfficerStatus::Unassigned => WatchActivity::IdleNoOfficer,
            OfficerStatus::Departed => WatchActivity::OfficerDeparted,
        }
    }
}

pub fn channel_descriptors(antenna_built: bool) -> Vec<Value> {
    SignalChannel::all()
        .iter()
        .map(|ch| {
            serde_json::json!({
                "id": ch.code(),
                "requiresAntenna": ch.requires_antenna(),
                "available": ch.is_available(antenna_built),
                "parallelWithBridge": ch.requires_antenna() && antenna_built,
            })
        })
        .collect()
}

pub fn require_active_officer(
    duty_officer_id: Option<&str>,
    crew: &CrewData,
) -> Result<HiredOfficer, ModelError> {
    let Some(id) = duty_officer_id else {
        return Err(ModelError::OfficerRequired(
            "Назначьте нанятого дежурного связиста, чтобы вести вахту и готовить ответы.".into(),
        ));
    };
    crew.active_officer(id).ok_or_else(|| {
        ModelError::OfficerDeparted(format!(
            "Дежурный связист ({id}) уволен или отсутствует в экипаже. Назначьте действующего сотрудника."
        ))
    })
}

pub fn validate_ingest_draft(
    draft: &IngestSignalDraft,
    antenna_built: bool,
    id: String,
    now_ms: u64,
) -> Result<SignalRecord, ModelError> {
    if !draft.channel.is_available(antenna_built) {
        return Err(ModelError::AntennaRequired(
            "Дальний канал недоступен без внешней антенны (постройте Радиорубку, отсек 07)."
                .into(),
        ));
    }
    let callsign = draft.callsign.trim();
    if callsign.chars().count() < 2 || callsign.chars().count() > MAX_CALLSIGN_CHARS {
        return Err(ModelError::Validation(
            "Позывной должен содержать от 2 до 48 символов".into(),
        ));
    }
    let subject = draft.subject.trim();
    if subject.chars().count() < 3 || subject.chars().count() > MAX_SUBJECT_CHARS {
        return Err(ModelError::Validation(
            "Тема сигнала должна содержать от 3 до 140 символов".into(),
        ));
    }
    let body = draft.body.trim();
    if body.chars().count() < 6 || body.chars().count() > MAX_BODY_CHARS {
        return Err(ModelError::Validation(
            "Текст сигнала должен содержать от 6 до 1200 символов".into(),
        ));
    }
    Ok(SignalRecord {
        id,
        channel: draft.channel,
        callsign: callsign.to_string(),
        subject: subject.to_string(),
        body: body.to_string(),
        severity: draft.severity,
        received_at: now_ms,
        watch_cycle: 0,
        autonomous: false,
        status: SignalStatus::Incoming,
        proposed_reply: None,
        transmission: None,
    })
}

/// Непрерывный детерминированный генератор игровых сигналов живой вахты.
/// Никогда не иссякает после 4 записей: учитывает цикл вахты, активное время полёта (103 км/с),
/// число построенных отсеков корабля и наличие внешней антенны (отсек 07).
pub fn generate_watch_signal(
    cycle: u64,
    active_watch_ms: u64,
    module_count: usize,
    antenna_built: bool,
    prioritize_antenna: bool,
    now_ms: u64,
) -> SignalRecord {
    let channel = if antenna_built {
        if prioritize_antenna {
            SignalChannel::DeepRelay
        } else {
            match cycle % 4 {
                1 => SignalChannel::DeepRelay,
                2 => SignalChannel::LocalBeacon,
                3 => SignalChannel::DistressBand,
                _ => SignalChannel::DockingControl,
            }
        }
    } else if cycle % 2 == 1 {
        SignalChannel::LocalBeacon
    } else {
        SignalChannel::DockingControl
    };

    let km = (active_watch_ms / 1000).saturating_mul(SHIP_SPEED_KM_PER_SEC);
    let sector = (cycle % 18) + 1;
    let unit_no = 10 + ((cycle * 7 + module_count as u64) % 89);

    let (callsign, subject, body, severity) = match channel {
        SignalChannel::LocalBeacon => (
            format!("BEACON-S{sector:02}-{unit_no}"),
            format!("Corridor marker pulse · Sector {sector:02} (#{cycle})"),
            format!(
                "Short-range navigation buoy at {km} km watch mark reports clear inner corridor for a {module_count}-bay hull. Requesting routine bearing acknowledgement."
            ),
            SignalSeverity::Routine,
        ),
        SignalChannel::DockingControl => (
            format!("PORT-VHF-{unit_no}"),
            format!("Approach traffic advisory · Mark {sector:02} (#{cycle})"),
            format!(
                "Local docking control within bridge horizon logged vessel transit at {km} km mark ({module_count} hull bay(s) on telemetry). Hold corridor alignment and confirm callsign."
            ),
            SignalSeverity::Advisory,
        ),
        SignalChannel::DeepRelay => (
            format!("DEEP-RELAY-{unit_no}"),
            format!("Long-range sector drift bulletin · Sector {sector:02} (#{cycle})"),
            format!(
                "External antenna (Radio Room 07) received a parallel deep-space relay frame at {km} km mark with updated outer-sector solar wind and transit telemetry."
            ),
            SignalSeverity::Advisory,
        ),
        SignalChannel::DistressBand => (
            format!("SURVEY-SKIFF-{unit_no}"),
            format!("Outer-band transponder ping · Sector {sector:02} (#{cycle})"),
            format!(
                "Long-range distress-band listener picked up a low-power survey skiff relay ping at {km} km mark; crew reports stable life support and requests bearing relay confirmation."
            ),
            SignalSeverity::Priority,
        ),
    };

    SignalRecord {
        id: format!("sig-watch-{cycle}-{}", channel.code()),
        channel,
        callsign,
        subject,
        body,
        severity,
        received_at: now_ms,
        watch_cycle: cycle,
        autonomous: true,
        status: SignalStatus::Incoming,
        proposed_reply: None,
        transmission: None,
    }
}

/// Ограничивает журнал сигналов до `MAX_SIGNALS`, в первую очередь освобождая старые
/// закрытые/переданные записи, сохраняя активные входящие и черновики.
pub fn insert_signal_bounded(signals: &mut Vec<SignalRecord>, sig: SignalRecord) {
    signals.insert(0, sig);
    while signals.len() > MAX_SIGNALS {
        if let Some(pos) = signals
            .iter()
            .rposition(|s| matches!(s.status, SignalStatus::Dismissed | SignalStatus::Transmitted))
        {
            signals.remove(pos);
        } else {
            signals.pop();
        }
    }
}

/// Детерминированная подготовка черновика ответа дежурным связистом (строго игровой канал).
pub fn compose_proposed_reply(
    signal: &SignalRecord,
    officer: &HiredOfficer,
    custom_text: Option<&str>,
    radio_silence: bool,
    now_ms: u64,
) -> Result<DraftReply, ModelError> {
    let text = match custom_text.map(str::trim).filter(|s| !s.is_empty()) {
        Some(custom) => {
            if custom.chars().count() < 4 || custom.chars().count() > MAX_REPLY_CHARS {
                return Err(ModelError::Validation(
                    "Текст предлагаемого ответа должен содержать от 4 до 1000 символов".into(),
                ));
            }
            custom.to_string()
        }
        None => match signal.channel {
            SignalChannel::LocalBeacon => format!(
                "ACK {} · Vessel confirms local corridor pulse ({}) and maintains steady helm.",
                signal.callsign, signal.subject
            ),
            SignalChannel::DockingControl => format!(
                "ACK {} · Vessel acknowledges berth advisory ({}) and holds standby pending captain orders.",
                signal.callsign, signal.subject
            ),
            SignalChannel::DeepRelay => format!(
                "ACK {} · External antenna logged sector bulletin ({}) in parallel with bridge watch.",
                signal.callsign, signal.subject
            ),
            SignalChannel::DistressBand => format!(
                "ACK {} · Priority transponder ping logged ({}); relaying coordinates for captain review.",
                signal.callsign, signal.subject
            ),
        },
    };

    let rationale = if radio_silence {
        format!(
            "Prepared by {} under active radio silence: staged as receive-only draft; outgoing transmission remains blocked until silence is lifted.",
            officer.name
        )
    } else {
        format!(
            "Prepared by {} on in-world channel {} ({:?}); awaiting captain approval before logging in-world transmission.",
            officer.name,
            signal.channel.code(),
            signal.severity
        )
    };

    Ok(DraftReply {
        text,
        rationale,
        author_id: officer.id.clone(),
        author_name: officer.name.clone(),
        drafted_at: now_ms,
        inbox_letter_id: None,
        deduplicated: false,
    })
}

pub fn make_triage_request_id(signal: &SignalRecord, officer_id: &str, reply_text: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(format!(
        "{}|{}|{}|{}|{}",
        signal.id,
        officer_id,
        signal.channel.code(),
        signal.callsign,
        reply_text
    ));
    let digest = format!("{:x}", hasher.finalize());
    format!("sig-{}-{}", signal.id, &digest[..12])
}

pub fn format_triage_inbox_text(
    signal: &SignalRecord,
    reply: &DraftReply,
    radio_silence: bool,
) -> String {
    let silence_note = if radio_silence {
        "Radio silence ACTIVE: outgoing transmission blocked."
    } else {
        "Awaiting captain approval for in-world transmission."
    };
    format!(
        "In-world comms signal triage ({})\nChannel: {}\nCallsign: {}\nSubject: {}\nProposed reply: {}\nStatus: {}\nPolicy: strictly in-world simulation; never sends real emails or external messages.",
        signal.id,
        signal.channel.code(),
        signal.callsign,
        signal.subject,
        reply.text,
        silence_note
    )
}

pub fn make_signal_id(now_ms: u64, existing: &[SignalRecord]) -> String {
    let mut idx = existing.len() + 1;
    loop {
        let candidate = format!("sig-custom-{now_ms}-{idx}");
        if !existing.iter().any(|s| s.id == candidate) {
            return candidate;
        }
        idx += 1;
    }
}

pub fn push_log(doc: &mut SignalsStore, now_ms: u64, kind: &str, summary: String) {
    let id = format!("log-{now_ms}-{}", doc.event_log.len() + 1);
    doc.event_log.insert(
        0,
        CommsLogEntry {
            id,
            at: now_ms,
            kind: kind.to_string(),
            summary,
        },
    );
    if doc.event_log.len() > MAX_EVENT_LOG {
        doc.event_log.truncate(MAX_EVENT_LOG);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn continuous_watch_generates_distinct_signals_beyond_four_and_respects_antenna() {
        let mut bridge_ids = BTreeSet::new();
        for cycle in 1..=8 {
            let sig = generate_watch_signal(cycle, cycle * 12_000, 1, false, false, 1_000 * cycle);
            assert!(!sig.channel.requires_antenna());
            assert!(bridge_ids.insert(sig.id));
        }
        assert_eq!(bridge_ids.len(), 8);

        let mut antenna_channels = BTreeSet::new();
        let mut antenna_ids = BTreeSet::new();
        for cycle in 1..=8 {
            let sig =
                generate_watch_signal(cycle, cycle * 12_000, 2, true, cycle == 1, 1_000 * cycle);
            antenna_channels.insert(sig.channel.code());
            assert!(antenna_ids.insert(sig.id));
        }
        assert_eq!(antenna_ids.len(), 8);
        assert_eq!(antenna_channels.len(), 4);
    }

    #[test]
    fn ingest_rejects_antenna_channel_before_antenna_is_built() {
        let draft = IngestSignalDraft {
            channel: SignalChannel::DeepRelay,
            callsign: "RELAY-9".into(),
            subject: "Deep sector ping".into(),
            body: "Long range relay check.".into(),
            severity: SignalSeverity::Advisory,
        };
        assert_eq!(
            validate_ingest_draft(&draft, false, "sig-1".into(), 100)
                .unwrap_err()
                .code(),
            "antenna_required"
        );
        assert!(validate_ingest_draft(&draft, true, "sig-1".into(), 100).is_ok());
    }

    #[test]
    fn bounded_24h_7200_watch_cycles_keep_store_small_and_capped() {
        let mut doc = SignalsStore::default();
        let officer = HiredOfficer {
            id: "comms-soren".into(),
            name: "Soren Park".into(),
            role: "Comms Officer".into(),
            subscription_id: "sub-1".into(),
            profile_id: None,
            machine_id: None,
        };
        for cycle in 1..=7_200u64 {
            let now = 1_760_000_000_000 + cycle * DEFAULT_WATCH_INTERVAL_MS;
            let mut sig = generate_watch_signal(
                cycle,
                cycle * DEFAULT_WATCH_INTERVAL_MS,
                2,
                true,
                false,
                now,
            );
            let draft = compose_proposed_reply(&sig, &officer, None, false, now).unwrap();
            assert!(draft.inbox_letter_id.is_none());
            sig.proposed_reply = Some(draft);
            sig.status = SignalStatus::Drafted;
            insert_signal_bounded(&mut doc.signals, sig);
            push_log(&mut doc, now, "watch-signal", format!("cycle #{cycle}"));
        }
        assert_eq!(doc.signals.len(), MAX_SIGNALS);
        assert_eq!(doc.event_log.len(), MAX_EVENT_LOG);
        let bytes = serde_json::to_vec(&doc).unwrap();
        assert!(
            bytes.len() < 128 * 1024,
            "bounded watch store must stay tiny after 7200 cycles, got {} bytes",
            bytes.len()
        );
    }
}
