//! F05: persistent per-member biography, temperament, wardrobe style, and bounded personal memory.
//! Pure deterministic helpers derived from `(seed, member_id, traits)`.

use super::{Person, Traits, fnv, mix};
use serde::{Deserialize, Serialize};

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

/// The outfits there are (`contract/outfits.json`), one line for each.
pub fn outfits() -> &'static [String] {
    static OUTFITS: std::sync::LazyLock<Vec<String>> = std::sync::LazyLock::new(|| {
        let file = include_str!("../contract/outfits.json");
        serde_json::from_str::<std::collections::BTreeMap<String, serde_json::Value>>(file)
            .expect("outfits.json")
            .into_keys()
            .collect()
    });
    &OUTFITS
}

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
    let wardrobe_style = outfits()[(mix(&mut z) as usize) % outfits().len()].clone();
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
    let fresh = biography_for(seed, &person.id, &person.traits, person.biography.joined_at);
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
