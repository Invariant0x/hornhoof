//! Who a person is: traits from the installation seed and the member id, and the words for them.

use super::{Person, State, Traits, biography};

const HABITS: [&str; 7] = [
    "own-mug",
    "reads-at-table",
    "tidies-others",
    "walks-after-meals",
    "quiet-corner",
    "early-tea",
    "night-snack",
];

pub fn mix(z: &mut u64) -> u64 {
    *z = z.wrapping_add(0x9E37_79B9_7F4A_7C15);
    let mut x = *z;
    x = (x ^ (x >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    x ^ (x >> 31)
}

pub fn fnv(text: &str) -> u64 {
    text.bytes().fold(0xcbf2_9ce4_8422_2325, |h, b| {
        (h ^ b as u64).wrapping_mul(0x100_0000_01b3)
    })
}

/// Character depends only on the installation seed and the member id.
pub fn traits_for(seed: u64, id: &str) -> Traits {
    let mut z = seed ^ fnv(id);
    let mut r = |n: usize| (mix(&mut z) % n as u64) as usize;
    let patience = 1 + r(5) as u8;
    let tidiness = 1 + r(5) as u8;
    let sociability = 1 + r(5) as u8;
    let chronotype = ["early", "even", "late"][r(3)].to_owned();
    let drink = ["tea", "cocoa", "water"][r(3)].to_owned();
    let a = r(HABITS.len());
    let mut b = r(HABITS.len() - 1);
    if b >= a {
        b += 1;
    }
    Traits {
        patience,
        tidiness,
        sociability,
        chronotype,
        drink,
        habits: vec![HABITS[a].to_owned(), HABITS[b].to_owned()],
    }
}

// The traits as a way of speaking, low to high: a number cannot be heard in an answer.
const TALK: [[&str; 3]; 3] = [
    [
        "speaks briefly and a bit dryly, without small talk or jokes",
        "говорит коротко и суховато, без вступлений, болтовни и шуток",
        "fala pouco e um tanto seco, sem conversa fiada nem piadas",
    ],
    [
        "speaks evenly and friendly, with a joke now and then",
        "говорит ровно и по-свойски, изредка шутит",
        "fala com calma e de modo amigável, às vezes brinca",
    ],
    [
        "speaks openly and lively, likes a joke",
        "говорит открыто и живо, любит пошутить",
        "fala de modo aberto e animado, gosta de brincar",
    ],
];
const PACE: [[&str; 3]; 3] = [
    [
        "goes straight to the conclusion and does not like dragging",
        "сразу выдаёт вывод и не любит тянуть",
        "vai direto à conclusão e não gosta de enrolar",
    ],
    [""; 3],
    [
        "is in no hurry and explains calmly",
        "не торопит и объясняет спокойно",
        "não tem pressa e explica com calma",
    ],
];
const DETAIL: [[&str; 3]; 3] = [
    [
        "speaks of the gist, roughly, without small details",
        "говорит о сути, примерно, без мелких подробностей",
        "fala do essencial, por alto, sem miudezas",
    ],
    [""; 3],
    [
        "likes exact numbers, dates and order",
        "любит точные цифры, сроки и порядок",
        "gosta de números e prazos exatos, e de ordem",
    ],
];
const CHRONO: [(&str, [&str; 3]); 3] = [
    ("early", ["early riser", "жаворонок", "madrugador"]),
    (
        "even",
        ["keeps regular hours", "ровный режим", "rotina regular"],
    ),
    ("late", ["night owl", "сова", "noturno"]),
];
const DRINK: [(&str, [&str; 3]); 3] = [
    ("tea", ["tea", "чай", "chá"]),
    ("cocoa", ["cocoa", "какао", "cacau"]),
    ("water", ["water", "воду", "água"]),
];
const HABIT: [(&str, [&str; 3]); 7] = [
    ("own-mug", ["own mug", "своя кружка", "caneca própria"]),
    (
        "reads-at-table",
        ["reads at the table", "читает за столом", "lê à mesa"],
    ),
    (
        "tidies-others",
        [
            "tidies up after others",
            "убирает за другими",
            "arruma depois dos outros",
        ],
    ),
    (
        "walks-after-meals",
        [
            "walks after meals",
            "гуляет после еды",
            "caminha depois de comer",
        ],
    ),
    (
        "quiet-corner",
        [
            "prefers a quiet corner",
            "любит тихий угол",
            "prefere um canto quieto",
        ],
    ),
    ("early-tea", ["morning tea", "утренний чай", "chá da manhã"]),
    (
        "night-snack",
        ["night snacks", "ночные перекусы", "lanches noturnos"],
    ),
];

fn word(table: &[(&str, [&str; 3])], key: &str, l: usize) -> String {
    table
        .iter()
        .find(|(k, _)| *k == key)
        .map(|(_, w)| w[l])
        .unwrap_or(key)
        .to_owned()
}

/// The traits as a way of speaking and keeping oneself, in one language (`[en, ru, pt-BR]`).
pub fn voice(p: &Person, l: usize) -> String {
    let t = &p.traits;
    let band = |v: u8| match v {
        0..=2 => 0,
        3 => 1,
        _ => 2,
    };
    let said = [
        TALK[band(t.sociability)][l],
        PACE[band(t.patience)][l],
        DETAIL[band(t.tidiness)][l],
    ];
    let parts: Vec<&str> = said.into_iter().filter(|part| !part.is_empty()).collect();
    parts.join("; ") + &biography::voice_suffix(&p.biography, l)
}

/// Their hours, drink and habits, in words.
pub fn ways(p: &Person, l: usize) -> [String; 3] {
    let t = &p.traits;
    let habits: Vec<String> = t.habits.iter().map(|h| word(&HABIT, h, l)).collect();
    [
        word(&CHRONO, &t.chronotype, l),
        word(&DRINK, &t.drink, l),
        habits.join(", "),
    ]
}

/// What a work turn hears about its own manner of speaking.
pub fn voice_lines(st: &State) -> Vec<(String, [String; 3])> {
    st.people
        .iter()
        .map(|p| (p.id.clone(), [voice(p, 0), voice(p, 1), voice(p, 2)]))
        .collect()
}

/// The character as the member card shows it.
pub fn card_line(p: &Person, l: usize) -> String {
    let t = &p.traits;
    let [chrono, drink, habits] = ways(p, l);
    let (pa, ti, so, drinks, has) = [
        ("Patience", "tidiness", "sociability", "drinks", "habits"),
        (
            "Терпение",
            "аккуратность",
            "общительность",
            "пьёт",
            "привычки",
        ),
        (
            "Paciência",
            "organização",
            "sociabilidade",
            "bebe",
            "hábitos",
        ),
    ][l];
    format!(
        "{pa} {}/5, {ti} {}/5, {so} {}/5; {chrono}; {drinks} {drink}; {has}: {habits}{}",
        t.patience,
        t.tidiness,
        t.sociability,
        biography::character_suffix(&p.biography, l)
    )
}
