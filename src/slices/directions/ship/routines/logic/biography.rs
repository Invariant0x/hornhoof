//! F05: persistent per-member biography, temperament, wardrobe style, and bounded personal memory.
//! Pure deterministic helpers derived from `(seed, member_id, traits)`.

use super::{Person, State, Traits, fnv, mix};
use serde::{Deserialize, Serialize};
use serde_json::Value;

pub const ORIGINS: [&str; 8] = [
    "orbital-dock",
    "relay-post",
    "cargo-run",
    "hydro-station",
    "survey-cutter",
    "deep-telemetry",
    "foundry-ring",
    "colony-ferry",
];

pub const MOTIVATIONS: [&str; 8] = [
    "map-quiet-routes",
    "keep-crew-steady",
    "master-hull-craft",
    "preserve-ship-log",
    "build-reliable-watches",
    "bring-ark-safe",
    "mentor-newcomers",
    "refine-daily-order",
];

pub const TEMPERAMENTS: [&str; 6] = [
    "steady",
    "methodical",
    "warm",
    "inquisitive",
    "vigilant",
    "pragmatic",
];

pub const WARDROBE_STYLES: [&str; 4] = ["tailored", "field", "minimal", "accent"];

pub const MAX_MEMORY_ENTRIES: usize = 24;
pub const MAX_TITLE_CHARS: usize = 120;

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct MemoryEntry {
    pub id: String,
    pub at: f64,
    pub kind: String,
    pub key: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub goal: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub with: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub level: Option<u8>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Biography {
    #[serde(default)]
    pub origin: String,
    #[serde(default)]
    pub motivation: String,
    #[serde(default)]
    pub temperament: String,
    #[serde(default)]
    pub wardrobe_style: String,
    #[serde(default)]
    pub joined_at: f64,
    #[serde(default)]
    pub memory: Vec<MemoryEntry>,
}

fn pick_temperament(seed: u64, id: &str, traits: &Traits) -> &'static str {
    let mut z = seed ^ fnv(id) ^ 0x5445_4d50_4552_414d;
    let nudge = (mix(&mut z) % 2) as usize;
    if traits.sociability >= 4 {
        return ["warm", "inquisitive"][nudge];
    }
    if traits.tidiness >= 4 {
        return ["methodical", "pragmatic"][nudge];
    }
    if traits.patience >= 4 {
        return ["steady", "vigilant"][nudge];
    }
    TEMPERAMENTS[(mix(&mut z) as usize) % TEMPERAMENTS.len()]
}

pub fn biography_for(seed: u64, id: &str, traits: &Traits, joined_at: f64) -> Biography {
    let mut z = seed ^ fnv(id) ^ 0x4249_4f47_5241_5048;
    let origin = ORIGINS[(mix(&mut z) as usize) % ORIGINS.len()].to_owned();
    let motivation = MOTIVATIONS[(mix(&mut z) as usize) % MOTIVATIONS.len()].to_owned();
    let wardrobe_style = WARDROBE_STYLES[(mix(&mut z) as usize) % WARDROBE_STYLES.len()].to_owned();
    let temperament = pick_temperament(seed, id, traits).to_owned();
    Biography {
        origin,
        motivation,
        temperament,
        wardrobe_style,
        joined_at,
        memory: Vec::new(),
    }
}

pub fn ensure_biography(person: &mut Person, seed: u64) {
    let b = &person.biography;
    let missing = b.origin.is_empty()
        || b.motivation.is_empty()
        || b.temperament.is_empty()
        || b.wardrobe_style.is_empty();
    if !missing {
        return;
    }
    let fresh = biography_for(seed, &person.id, &person.traits, person.woke_at);
    let b = &mut person.biography;
    if b.origin.is_empty() {
        b.origin = fresh.origin;
    }
    if b.motivation.is_empty() {
        b.motivation = fresh.motivation;
    }
    if b.temperament.is_empty() {
        b.temperament = fresh.temperament;
    }
    if b.wardrobe_style.is_empty() {
        b.wardrobe_style = fresh.wardrobe_style;
    }
}

pub fn trim_title(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let mut out: String = trimmed.chars().take(MAX_TITLE_CHARS).collect();
    if trimmed.chars().count() > MAX_TITLE_CHARS {
        out.pop();
        out.push('…');
    }
    Some(out)
}

pub fn record_memory(bio: &mut Biography, mut entry: MemoryEntry) -> bool {
    if bio.memory.iter().any(|e| e.id == entry.id) {
        return false;
    }
    entry.title = entry.title.as_deref().and_then(trim_title);
    entry.goal = entry.goal.as_deref().and_then(trim_title);
    bio.memory.push(entry);
    let extra = bio.memory.len().saturating_sub(MAX_MEMORY_ENTRIES);
    if extra > 0 {
        bio.memory.drain(..extra);
    }
    true
}

fn push_for(st: &mut State, person_id: &str, entry: MemoryEntry) {
    if let Some(p) = st.people.iter_mut().find(|p| p.id == person_id) {
        record_memory(&mut p.biography, entry);
    }
}

fn partner_of(params: &[(&str, Value)]) -> Option<String> {
    params
        .iter()
        .find(|(k, _)| *k == "with")
        .and_then(|(_, v)| v.as_str())
        .map(str::to_owned)
}

pub fn record_life_event(
    st: &mut State,
    at: f64,
    who: &str,
    key: &str,
    params: &[(&str, Value)],
    item: Option<&str>,
) {
    if who.is_empty() {
        return;
    }
    let stamp = at.round() as i64;
    let partner = partner_of(params);
    match key {
        "relation.friends" | "relation.cooled" => {
            if let Some(other) = partner {
                record_relation_event(st, at, stamp, who, &other, key);
            }
        }
        "help.drink" | "help.food" | "help.dishes" => {
            if let Some(other) = partner {
                record_help_event(st, at, stamp, who, &other, item.unwrap_or(key));
            }
        }
        "rearrange.done" => record_rearrange_event(st, at, stamp, who, params),
        "evacuation.safe" => {
            let alarm_id = st.alarm.as_ref().map_or(stamp as u64, |a| a.id);
            push_for(
                st,
                who,
                MemoryEntry {
                    id: format!("evac:{who}:{alarm_id}"),
                    at,
                    kind: "life".into(),
                    key: "memory.evacuated".into(),
                    ..MemoryEntry::default()
                },
            );
        }
        _ => {}
    }
}

fn record_relation_event(st: &mut State, at: f64, stamp: i64, who: &str, other: &str, key: &str) {
    let mem_key = if key == "relation.friends" {
        "memory.friends"
    } else {
        "memory.cooled"
    };
    let pair = super::pair_key(who, other);
    let base = format!("{mem_key}:{pair}:{stamp}");
    for (a, b) in [(who, other), (other, who)] {
        push_for(
            st,
            a,
            MemoryEntry {
                id: format!("{base}:{a}"),
                at,
                kind: "relation".into(),
                key: mem_key.into(),
                with: vec![b.to_owned()],
                ..MemoryEntry::default()
            },
        );
    }
}

fn record_help_event(st: &mut State, at: f64, stamp: i64, who: &str, other: &str, tag: &str) {
    push_for(
        st,
        who,
        MemoryEntry {
            id: format!("helped:{who}:{other}:{tag}:{stamp}"),
            at,
            kind: "relation".into(),
            key: "memory.helped".into(),
            with: vec![other.to_owned()],
            ..MemoryEntry::default()
        },
    );
    push_for(
        st,
        other,
        MemoryEntry {
            id: format!("was_helped:{other}:{who}:{tag}:{stamp}"),
            at,
            kind: "relation".into(),
            key: "memory.was_helped".into(),
            with: vec![who.to_owned()],
            ..MemoryEntry::default()
        },
    );
}

fn record_rearrange_event(
    st: &mut State,
    at: f64,
    stamp: i64,
    who: &str,
    params: &[(&str, Value)],
) {
    let code = params
        .iter()
        .find(|(k, _)| *k == "code")
        .and_then(|(_, v)| v.as_u64())
        .unwrap_or(0);
    push_for(
        st,
        who,
        MemoryEntry {
            id: format!("rearrange:{who}:{code}:{stamp}"),
            at,
            kind: "life".into(),
            key: "memory.rearranged".into(),
            ..MemoryEntry::default()
        },
    );
}

pub fn free_time_weight(bio: &Biography, activity: &str) -> f64 {
    match (activity, bio.temperament.as_str(), bio.motivation.as_str()) {
        ("read", "inquisitive" | "methodical", _) => 0.12,
        ("read", _, "preserve-ship-log" | "master-hull-craft") => 0.08,
        ("chat", "warm", _) | ("chat", _, "keep-crew-steady" | "mentor-newcomers") => 0.1,
        ("walk", "vigilant", _) | ("walk", _, "map-quiet-routes" | "bring-ark-safe") => 0.1,
        _ => 0.0,
    }
}

pub fn preferred_topic(bio: &Biography, topics: &[u8]) -> Option<u8> {
    let want = match bio.motivation.as_str() {
        "map-quiet-routes" | "bring-ark-safe" => 10,
        "preserve-ship-log" | "mentor-newcomers" => 11,
        "master-hull-craft" | "build-reliable-watches" => 12,
        "keep-crew-steady" | "refine-daily-order" => 13,
        _ => return None,
    };
    topics.contains(&want).then_some(want)
}

/// Picks a chat topic with a mild preference for the speaker's motivation/temperament.
pub fn pick_chat_topic(bio: &Biography, topics: &[u8], roll: f64, fallback_idx: usize) -> i64 {
    if let Some(pref) = preferred_topic(bio, topics)
        && roll < 0.25
    {
        pref as i64
    } else {
        topics[fallback_idx] as i64
    }
}

/// Applies mild personality weights to available free-time activities without overriding zero weights.
pub fn apply_free_time_weights(bio: &Biography, options: &mut [(&str, f64)]) {
    for (name, weight) in options {
        if *weight > 0.0 {
            *weight += free_time_weight(bio, name);
        }
    }
}

const TEMP_LABELS: [(&str, [&str; 3]); 6] = [
    ("steady", ["steady", "спокойный", "estável"]),
    ("methodical", ["methodical", "методичный", "metódico"]),
    ("warm", ["warm", "тёплый", "acolhedor"]),
    ("inquisitive", ["inquisitive", "любопытный", "curioso"]),
    ("vigilant", ["vigilant", "внимательный", "atento"]),
    ("pragmatic", ["pragmatic", "практичный", "pragmático"]),
];

const TEMP_VOICE: [(&str, [&str; 3]); 6] = [
    (
        "steady",
        [
            "stays calm and does not dramatise",
            "держится спокойно и не драматизирует",
            "mantém a calma e não dramatiza",
        ],
    ),
    (
        "methodical",
        [
            "says first what is done, then what comes next",
            "сначала говорит, что уже сделано, потом что дальше",
            "diz primeiro o que foi feito, depois o que vem",
        ],
    ),
    (
        "warm",
        [
            "is gentle and supportive",
            "мягко поддерживает и ободряет",
            "é gentil e dá apoio",
        ],
    ),
    (
        "inquisitive",
        [
            "is curious, wants to know why and what for",
            "всё интересно: зачем и почему, расспрашивает",
            "tem curiosidade, quer saber o porquê e para quê",
        ],
    ),
    (
        "vigilant",
        [
            "notices the risk first",
            "первым делом замечает риск",
            "repara primeiro no risco",
        ],
    ),
    (
        "pragmatic",
        [
            "gets to what it gives in practice",
            "сразу к тому, что это даёт на деле",
            "vai ao que isso dá na prática",
        ],
    ),
];

const MOTIV_LABELS: [(&str, [&str; 3]); 8] = [
    (
        "map-quiet-routes",
        ["quiet routes", "тихие маршруты", "rotas calmas"],
    ),
    (
        "keep-crew-steady",
        [
            "crew steadiness",
            "спокойствие экипажа",
            "equilíbrio da tripulação",
        ],
    ),
    (
        "master-hull-craft",
        ["hull craft", "ремесло корпуса", "ofício do casco"],
    ),
    (
        "preserve-ship-log",
        ["ship chronicle", "судовой журнал", "diário da nave"],
    ),
    (
        "build-reliable-watches",
        ["reliable watches", "надёжные вахты", "turnos confiáveis"],
    ),
    (
        "bring-ark-safe",
        ["safe passage", "безопасный путь", "travessia segura"],
    ),
    (
        "mentor-newcomers",
        [
            "welcoming newcomers",
            "поддержка новичков",
            "apoio a novatos",
        ],
    ),
    (
        "refine-daily-order",
        ["daily order", "повседневный порядок", "ordem diária"],
    ),
];

fn lookup(table: &[(&str, [&'static str; 3])], key: &str, l: usize) -> Option<&'static str> {
    table.iter().find(|(k, _)| *k == key).map(|(_, w)| w[l])
}

/// Purely descriptive tone snippet appended to `character_lines`.
pub fn character_suffix(bio: &Biography, lang: usize) -> String {
    let items = [
        (
            &TEMP_LABELS[..],
            &bio.temperament,
            ["manner", "склад", "jeito"][lang.min(2)],
        ),
        (
            &MOTIV_LABELS[..],
            &bio.motivation,
            ["focus", "ориентир", "foco"][lang.min(2)],
        ),
    ];
    let parts: Vec<String> = items
        .into_iter()
        .filter_map(|(table, key, label)| lookup(table, key, lang).map(|v| format!("{label}: {v}")))
        .collect();
    if parts.is_empty() {
        String::new()
    } else {
        format!("; {}", parts.join("; "))
    }
}

/// The temperament as a way of speaking, for the model.
pub fn voice_suffix(bio: &Biography, lang: usize) -> String {
    lookup(&TEMP_VOICE, &bio.temperament, lang.min(2))
        .map(|phrase| format!("; {phrase}"))
        .unwrap_or_default()
}
