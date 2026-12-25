//! The world in words for the model: `how` stays the same from letter to letter, `now` says where the person
//! is, what is around and what came of their last decision.

use std::collections::BTreeMap;

use app_core::living::Scene;

use super::{Context, Person, State, biography, character, state::Spot, steps::poses};

/// `now` is kept short.
const MAX_NOW: usize = 900;
const LISTED: usize = 6;

fn how(p: &Person) -> String {
    let [chrono, drink, habits] = character::ways(p, 0);
    let poses: Vec<&str> = poses().keys().map(String::as_str).collect();
    format!(
        "Aboard the ship you have a body and a life of your own beside your work. Who you are: someone who {voice}. \
{chrono}, drinks {drink}; {habits}. From a {origin}; what matters to you: {goal}. Be yourself there, as in how you speak.\n\
When you want to do something aboard, end your answer with one line of JSON; the world carries it out and tells you what came of it:\n\
{{\"action\":\"aboard\",\"steps\":[{{\"go\":\"window\"}},{{\"take\":\"mug\",\"now\":\"full of {drink}\"}},{{\"pose\":\"sit-floor\"}}],\"doing\":\"...\",\"manner\":\"...\",\"with\":[\"name\"],\"for\":40}}\n\
steps, any number, done in order: go (a place, person, thing or compartment), take, put (a place or \"floor\"), give (a person), \
pose ({poses}), wear (an outfit: {outfits}), move (furniture, with x, y, turn 0-3), build (a compartment, with a joint). now: a short word about the thing afterwards. \
doing and manner: your own words, in the language you speak with the captain. with: whom you are with. \
for: minutes until you want a moment for yourself again. Every field is optional, and what you do with your time is up to you.",
        voice = character::voice(p, 0),
        origin = p.biography.origin.replace('-', " "),
        goal = p.biography.motivation.replace('-', " "),
        poses = poses.join(", "),
        outfits = biography::outfits().join(", "),
    )
}

fn list(items: Vec<String>) -> String {
    let more = items.len().saturating_sub(LISTED);
    let mut out = items
        .into_iter()
        .take(LISTED)
        .collect::<Vec<_>>()
        .join("; ");
    if more > 0 {
        out += &format!("; {more} more");
    }
    out
}

fn thing_words(st: &State, id: &str) -> String {
    st.thing(id).map_or_else(String::new, |t| {
        let state = t.state.as_deref().map(|s| format!(", {s}"));
        format!("a {}{} [{}]", t.kind, state.unwrap_or_default(), t.id)
    })
}

fn place_name(cx: &Context, id: &str) -> String {
    cx.place(id)
        .map_or_else(String::new, |p| format!("{} [{}]", p.name, p.id))
}

fn whereabouts(cx: &Context, p: &Person) -> String {
    let at = p.place.as_deref().map(|id| place_name(cx, id));
    let at = at.map(|a| format!(" at the {a}")).unwrap_or_default();
    format!("{}{at}", p.pose)
}

fn now(st: &State, cx: &Context, p: &Person) -> String {
    let minutes = (7 * 60 + (st.t / 60.0) as u64) % 1440;
    let mut out = format!(
        "Ship time {:02}:{:02}. You are in the {}, {}. ",
        minutes / 60,
        minutes % 60,
        cx.catalog.room_name(p.room),
        whereabouts(cx, p),
    );
    match &p.holding {
        Some(id) => out += &format!("In your hands: {}. ", thing_words(st, id)),
        None => out += "Your hands are empty. ",
    }
    if !p.doing.is_empty() {
        out += &format!("You are: {}. ", p.doing);
    }
    if p.hold {
        out += "The captain asked you to stay where you are. ";
    }
    if !p.told.is_empty() {
        out += &format!("Lately: {} ", p.told);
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
        out += &format!("Here: {}. ", list(here));
    }
    let things: Vec<String> = st
        .things
        .iter()
        .filter_map(|t| match &t.at {
            Spot::Place { place, .. } => cx
                .place(place)
                .filter(|at| at.room == p.room)
                .map(|at| format!("{} on the {}", thing_words(st, &t.id), at.name)),
            Spot::Floor { room, .. } => {
                (*room == p.room).then(|| format!("{} on the floor", thing_words(st, &t.id)))
            }
            Spot::Person { .. } => None,
        })
        .collect();
    if !things.is_empty() {
        out += &format!("Things: {}. ", list(things));
    }
    let free: BTreeMap<&str, &str> = cx
        .places
        .iter()
        .filter(|at| at.room == p.room && !super::crew::occupied(st, at, &p.id))
        .map(|at| (at.name.as_str(), at.id.as_str()))
        .collect();
    if !free.is_empty() {
        let free = free
            .iter()
            .map(|(name, id)| format!("{name} [{id}]"))
            .collect();
        out += &format!("Places: {}. ", list(free));
    }
    if let Some(furniture) = cx.furniture.get(&p.room) {
        out += furniture;
    }
    out += &cx.offers;
    let others: Vec<String> = cx
        .catalog
        .rooms
        .keys()
        .filter(|r| **r != p.room && cx.built(**r))
        .map(|r| cx.catalog.room_name(*r))
        .collect();
    if !others.is_empty() {
        out += &format!("Also aboard: {}.", others.join(", "));
    }
    out.trim_end().chars().take(MAX_NOW).collect()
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
