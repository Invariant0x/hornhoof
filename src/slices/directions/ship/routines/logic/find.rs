//! What a person means by a word: an id, a name or a kind, the nearest one first.

use std::collections::BTreeSet;

use super::{Context, Person, State, crew, places, places::Place, state::Spot};

/// Where a walk ends and what is used there.
#[derive(Clone, Debug)]
pub struct Goal {
    pub room: u8,
    pub at: [f64; 2],
    pub place: Option<String>,
}

/// A word as it is looked up. An id in brackets, as `now` writes some, counts alone.
pub(super) fn plain(text: &str) -> String {
    let text = text.trim().to_lowercase();
    let bracketed = text
        .split_once('[')
        .and_then(|(_, rest)| rest.split_once(']'));
    if let Some((id, _)) = bracketed {
        return id.trim().to_owned();
    }
    text.strip_prefix("the ")
        .or_else(|| text.strip_prefix("a "))
        .or_else(|| text.strip_prefix("an "))
        .unwrap_or(&text)
        .to_owned()
}

fn metres(cx: &Context, me: &Person, room: u8, at: [f64; 2]) -> f64 {
    cx.catalog.way((me.room, me.at), (room, at))
}

pub fn person<'a>(st: &'a State, me: &str, text: &str) -> Option<&'a Person> {
    let text = plain(text);
    st.people.iter().find(|p| {
        p.id != me && p.absent_since.is_none() && (p.id == text || p.name.to_lowercase() == text)
    })
}

pub fn room(cx: &Context, text: &str) -> Option<u8> {
    let text = plain(text);
    let number = text.trim_start_matches("compartment ").parse::<u8>().ok();
    number
        .filter(|n| cx.catalog.rooms.contains_key(n))
        .or_else(|| {
            cx.catalog
                .rooms
                .iter()
                .find(|(_, r)| r.name.to_lowercase() == text)
                .map(|(n, _)| *n)
        })
}

/// A place by id, else the nearest of that name or kind, a free one before a taken one.
pub fn place<'a>(st: &State, cx: &'a Context, me: &Person, text: &str) -> Option<&'a Place> {
    let text = plain(text);
    if let Some(found) = cx.places.iter().find(|p| p.id.to_lowercase() == text) {
        return Some(found);
    }
    // "chair" is any chair, "mat" a sleeping mat; a full name comes before a part of one.
    let fits = |p: &&Place| {
        p.kind == text
            || p.name == text
            || p.name.ends_with(&format!(" {text}"))
            || p.name.starts_with(&format!("{text} at "))
    };
    let mut found: Vec<&Place> = cx.places.iter().filter(fits).collect();
    if found.is_empty() {
        found = described(cx, &text);
    }
    found.into_iter().min_by(|a, b| {
        let rank = |p: &Place| {
            (
                p.name != text,
                crew::occupied(st, p, &me.id),
                metres(cx, me, p.room, p.approach),
            )
        };
        let (a, b) = (rank(a), rank(b));
        a.0.cmp(&b.0).then(a.1.cmp(&b.1)).then(a.2.total_cmp(&b.2))
    })
}

/// The places a description speaks of ("a quiet corner at the pilot table"), if it names exactly one.
fn described<'a>(cx: &'a Context, text: &str) -> Vec<&'a Place> {
    let words: Vec<&str> = text
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .collect();
    let said = format!(" {} ", words.join(" "));
    let named: BTreeSet<&str> = cx
        .places
        .iter()
        .map(|p| p.name.as_str())
        .filter(|n| said.contains(&format!(" {n} ")))
        .collect();
    // "table" inside "pilot table" is the same words, not a second place.
    let whole: Vec<&str> = named
        .iter()
        .filter(|n| !named.iter().any(|m| m != *n && m.contains(**n)))
        .copied()
        .collect();
    match whole[..] {
        [one] => cx.places.iter().filter(|p| p.name == one).collect(),
        _ => vec![],
    }
}

/// A thing by id, else one of that kind: in my hands, else the nearest, free ones before held ones.
pub fn thing(st: &State, cx: &Context, me: &Person, text: &str) -> Option<String> {
    let text = plain(text);
    if let Some(found) = st.things.iter().find(|t| t.id == text) {
        return Some(found.id.clone());
    }
    let mine = |id: &str| me.holding.as_deref() == Some(id);
    st.things
        .iter()
        .filter(|t| t.kind == text || text.ends_with(&format!(" {}", t.kind)))
        .min_by(|a, b| {
            let rank = |t: &super::Thing| {
                let held = matches!(t.at, Spot::Person { .. });
                let far =
                    spot(st, cx, me, &t.at).map_or(f64::MAX, |g| metres(cx, me, g.room, g.at));
                (!mine(&t.id), held, far)
            };
            let (a, b) = (rank(a), rank(b));
            a.0.cmp(&b.0).then(a.1.cmp(&b.1)).then(a.2.total_cmp(&b.2))
        })
        .map(|t| t.id.clone())
}

/// Where one walks to in order to use a place.
pub fn to_place(place: &Place) -> Goal {
    let at = if place.single() {
        [place.at[0], place.at[1]]
    } else {
        place.approach
    };
    Goal {
        room: place.room,
        at,
        place: Some(place.id.clone()),
    }
}

/// The spots of a table, a counter or a window: side by side along it, all within reach of its middle.
fn side_by_side(place: &Place) -> [[f64; 2]; 5] {
    let (dx, dy) = (
        place.at[0] - place.approach[0],
        place.at[1] - place.approach[1],
    );
    let far = dx.hypot(dy);
    let along = if far > 0.01 {
        [-dy / far, dx / far]
    } else {
        [1.0, 0.0]
    };
    [0.0, 0.55, -0.55, 1.1, -1.1].map(|k| {
        [
            place.approach[0] + along[0] * k,
            place.approach[1] + along[1] * k,
        ]
    })
}

/// Whether somebody there already stands at one of its spots.
pub fn at_spot(place: &Place, room: u8, at: [f64; 2]) -> bool {
    room == place.room
        && side_by_side(place)
            .iter()
            .any(|s| places::apart(*s, at) < 0.01)
}

/// The first spot of a shared place where nobody stands or is on the way to.
pub fn free_spot(st: &State, me: &str, place: &Place) -> [f64; 2] {
    let taken = |spot: &[f64; 2]| {
        st.people.iter().filter(|p| p.id != me).any(|p| {
            let end = p.step.as_ref().and_then(|s| s.end.as_ref());
            let (room, at) = end.map_or((p.room, p.at), |e| (e.room, e.at));
            room == place.room && places::apart(at, *spot) < 0.5
        })
    };
    let spots = side_by_side(place);
    let free = spots.iter().find(|s| !taken(s));
    *free.unwrap_or(&place.approach)
}

/// Next to somebody, on the side one comes from.
pub fn beside(cx: &Context, me: &Person, other: &Person) -> Goal {
    let from = if me.room == other.room {
        me.at
    } else {
        cx.catalog.center(other.room)
    };
    let gap = places::apart(from, other.at).max(0.01);
    let share = (0.7 / gap).min(1.0);
    Goal {
        room: other.room,
        at: [
            other.at[0] + (from[0] - other.at[0]) * share,
            other.at[1] + (from[1] - other.at[1]) * share,
        ],
        place: None,
    }
}

/// Where a thing lies, to walk up to it; `None` when the person who holds it is not there.
pub fn spot(st: &State, cx: &Context, me: &Person, at: &Spot) -> Option<Goal> {
    match at {
        Spot::Floor { room, floor } => Some(Goal {
            room: *room,
            at: *floor,
            place: None,
        }),
        Spot::Person { person } => st.person(person).map(|other| beside(cx, me, other)),
        Spot::Place { place, .. } => cx.place(place).map(|p| Goal {
            room: p.room,
            at: p.approach,
            place: (!p.single()).then(|| p.id.clone()),
        }),
    }
}
