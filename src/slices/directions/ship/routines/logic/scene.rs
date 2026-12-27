//! The world in words for the model: `how` stays the same from letter to letter, `now` says where the person
//! is, what is around and what came of their last decision.

use std::collections::BTreeMap;

use app_core::living::Scene;

use super::{Context, Person, State, biography, character, state::Spot, steps::poses};

/// `now` is kept short.
const MAX_NOW: usize = 900;

fn how(p: &Person) -> String {
    let [chrono, _, habits] = character::ways(p, 0);
    let poses: Vec<&str> = poses().keys().map(String::as_str).collect();
    format!(
        "Aboard the ship you have a body and a life of your own beside your work. The ship is as much yours as the captain's: \
the captain likes to hear what you would like to build, and you need not wait for an answer to build it. Who you are: someone who {voice}. \
{chrono}; {habits}. From a {origin}; what matters to you: {goal}. Be yourself there, as in how you speak.\n\
Saying you do something aboard does not make it happen: only this line of JSON at the end of your answer does, and you are told what came of it:\n\
{{\"action\":\"aboard\",\"steps\":[{{\"go\":\"<place>\"}},{{\"take\":\"<thing>\",\"now\":\"<how it is afterwards>\"}},{{\"pose\":\"<pose>\"}}],\"doing\":\"...\",\"manner\":\"...\",\"with\":[\"<name>\"],\"for\":<minutes>}}\n\
steps, any number, done in order, with names as they are written for you in English: go (a place, person, thing or compartment), take, put (a place or \"floor\"), give (a person), \
pose ({poses}), wear (an outfit: {outfits}), move (furniture, with x, y, turn 0-3), build (a compartment, beside one already there). now: a short word about the thing afterwards. \
doing and manner: your own words, in the language you speak with the captain. with: whom you are with. \
for: minutes until you want a moment for yourself again. Every field is optional, and what you do with your time is up to you.",
        voice = character::voice(p, 0),
        origin = p.biography.origin.replace('-', " "),
        goal = p.biography.motivation.replace('-', " "),
        poses = poses.join(", "),
        outfits = biography::outfits().join(", "),
    )
}

/// "a, b and c".
fn and(mut items: Vec<String>) -> String {
    let last = items.pop().unwrap_or_default();
    match items.is_empty() {
        true => last,
        false => format!("{} and {last}", items.join(", ")),
    }
}

/// "mug" for one, "3 mugs" for more; "2 chairs at the table".
fn counted(name: &str, count: usize) -> String {
    if count == 1 {
        return name.to_owned();
    }
    match name.split_once(" at ") {
        Some((head, rest)) => format!("{count} {head}s at {rest}"),
        None => format!("{count} {name}s"),
    }
}

/// A thing by what it is: "a mug", "a full flask", "a mug (full of tea)".
fn some(kind: &str, state: Option<&str>, count: usize) -> String {
    let (before, after) = match state {
        Some(s) if s.contains(' ') => (String::new(), format!(" ({s})")),
        Some(s) => (format!("{s} "), String::new()),
        None => (String::new(), String::new()),
    };
    match count {
        1 => format!("a {before}{kind}{after}"),
        _ => format!("{count} {before}{kind}s{after}"),
    }
}

fn thing_words(st: &State, id: &str) -> String {
    st.thing(id)
        .map_or_else(String::new, |t| some(&t.kind, t.state.as_deref(), 1))
}

/// "3 mugs and a full flask on the pilot table; a kettle on the stove".
fn things_in(st: &State, cx: &Context, room: u8) -> String {
    let mut spots: BTreeMap<String, BTreeMap<(&str, Option<&str>), usize>> = BTreeMap::new();
    for t in &st.things {
        let spot = match &t.at {
            Spot::Place { place, .. } => cx.place(place).filter(|at| at.room == room).map(|at| {
                let on = if at.kind == "storage" { "in" } else { "on" };
                format!("{on} the {}", at.name)
            }),
            Spot::Floor { room: r, .. } => (*r == room).then(|| "on the floor".to_owned()),
            Spot::Person { .. } => None,
        };
        if let Some(spot) = spot {
            let key = (t.kind.as_str(), t.state.as_deref());
            *spots.entry(spot).or_default().entry(key).or_default() += 1;
        }
    }
    let spots: Vec<String> = spots
        .into_iter()
        .map(|(spot, kinds)| {
            let kinds = kinds
                .into_iter()
                .map(|((kind, state), n)| some(kind, state, n))
                .collect();
            format!("{} {spot}", and(kinds))
        })
        .collect();
    spots.join("; ")
}

/// The free places of a compartment by name, the floor last.
fn places_in(st: &State, cx: &Context, p: &Person) -> String {
    let mut names: BTreeMap<&str, usize> = BTreeMap::new();
    for at in &cx.places {
        if at.room == p.room && !super::crew::occupied(st, at, &p.id) {
            *names.entry(at.name.as_str()).or_default() += 1;
        }
    }
    let mut out: Vec<String> = names.into_iter().map(|(n, c)| counted(n, c)).collect();
    out.push("floor".into());
    out.join(", ")
}

fn whereabouts(cx: &Context, p: &Person) -> String {
    let pose = poses().get(&p.pose).and_then(|words| words.get("word"));
    let pose = pose.map_or(p.pose.as_str(), String::as_str);
    let at = p.place.as_deref().and_then(|id| cx.place(id)).map(|at| {
        let on = if matches!(at.kind.as_str(), "seat" | "bed") {
            "on"
        } else {
            "at"
        };
        format!(" {on} the {}", at.name)
    });
    format!("{pose}{}", at.unwrap_or_default())
}

/// Who had a compartment built, as this person would say it.
fn whose(st: &State, p: &Person, by: Option<&str>) -> String {
    match by {
        None => "the captain".into(),
        Some(id) if id == p.id => "you".into(),
        Some(id) => st.person(id).map_or("a colleague", |o| &o.name).to_owned(),
    }
}

/// What the yard is building, else what came aboard last.
fn yard_news(st: &State, cx: &Context, p: &Person) -> Option<String> {
    let (what, room, by) = match (cx.building, &st.newest) {
        (Some(room), _) => ("Being built", room, super::crew::ordered_by(st, room)),
        (None, Some(n)) => ("Newest aboard", n.room, n.by.as_deref()),
        (None, None) => return None,
    };
    let name = cx.catalog.room_name(room);
    let by = whose(st, p, by);
    Some(format!("{what}: {name}, ordered by {by}. "))
}

fn now(st: &State, cx: &Context, p: &Person) -> String {
    let minutes = (7 * 60 + (st.t / 60.0) as u64) % 1440;
    let mut parts = vec![format!(
        "Ship time {:02}:{:02}. You are in the {}, {}. ",
        minutes / 60,
        minutes % 60,
        cx.catalog.room_name(p.room),
        whereabouts(cx, p),
    )];
    parts.extend(yard_news(st, cx, p));
    let at = p.place.as_deref().and_then(|id| cx.place(id));
    if at.is_some_and(|at| at.kind == "window") {
        parts.push(match cx.sailed_km {
            0 => "Through the window: the station the ship is moored at. ".into(),
            km => {
                format!("Through the window: open space; {km} km sailed. ")
            }
        });
    }
    parts.push(format!(
        "You wear the {} outfit. ",
        p.biography.wardrobe_style
    ));
    parts.push(match &p.holding {
        Some(id) => format!("In your hands: {}. ", thing_words(st, id)),
        None => "Your hands are empty. ".into(),
    });
    if !p.doing.is_empty() {
        parts.push(format!("You are: {}. ", p.doing));
    }
    if p.hold {
        parts.push("The captain asked you to stay where you are. ".into());
    }
    if !p.told.is_empty() {
        parts.push(format!("Lately: {} ", p.told));
    }
    let here: Vec<String> = st
        .people
        .iter()
        .filter(|o| o.id != p.id && o.room == p.room && o.absent_since.is_none())
        .map(|o| {
            let doing = if o.doing.is_empty() {
                String::new()
            } else {
                format!(", {}", o.doing)
            };
            format!("{} ({}{doing})", o.name, whereabouts(cx, o))
        })
        .collect();
    if !here.is_empty() {
        parts.push(format!("Here: {}. ", here.join("; ")));
    }
    let things = things_in(st, cx, p.room);
    if !things.is_empty() {
        parts.push(format!("Things: {things}. "));
    }
    parts.push(format!("Places: {}. ", places_in(st, cx, p)));
    let others: Vec<String> = cx
        .catalog
        .rooms
        .keys()
        .filter(|r| **r != p.room && cx.built(**r))
        .map(|r| cx.catalog.room_name(*r))
        .collect();
    if !others.is_empty() {
        parts.push(format!("Also aboard: {}. ", others.join(", ")));
    }
    parts.extend(cx.furniture.get(&p.room).cloned());
    let mut out = String::new();
    for part in parts {
        if out.chars().count() + part.trim_end().chars().count() <= MAX_NOW {
            out += &part;
        }
    }
    // What can be built is told whole, however much there is around.
    out += &cx.offers;
    out.trim_end().to_owned()
}

pub fn scenes(st: &State, cx: &Context) -> BTreeMap<String, Scene> {
    st.people
        .iter()
        .filter(|p| p.absent_since.is_none())
        .map(|p| {
            let scene = Scene {
                how: how(p),
                now: now(st, cx, p),
            };
            (p.id.clone(), scene)
        })
        .collect()
}
