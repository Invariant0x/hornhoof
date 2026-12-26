//! Carries a decision out. A step takes time for the walk and a couple of seconds for a hand or a change of
//! pose. What is refused is physics only, in one short sentence the person reads next.

use std::collections::BTreeMap;

use super::{
    Context, Effect, Person, State,
    crew::{self, occupied},
    decision::{Act, Decided},
    find::{self, Goal},
    moments, places,
    places::Place,
    state::{DONE, End, Step},
};

/// Seconds for a hand or a change of pose.
pub(super) const HAND: f64 = 2.0;
/// Metres within which one reaches without getting up.
const REACH: f64 = 1.2;

pub fn poses() -> &'static BTreeMap<String, BTreeMap<String, String>> {
    static POSES: std::sync::LazyLock<BTreeMap<String, BTreeMap<String, String>>> =
        std::sync::LazyLock::new(|| {
            serde_json::from_str(include_str!("../contract/poses.json")).expect("poses.json")
        });
    &POSES
}

/// A new decision replaces what was left of the one before; the step under way is finished first.
pub fn decide(st: &mut State, who: &str, d: Decided) {
    let with = d.with.map(|names| {
        names
            .iter()
            .filter_map(|n| find::person(st, who, n).map(|p| p.id.clone()))
            .collect::<Vec<_>>()
    });
    let t = st.t;
    let Some(p) = st.people.iter_mut().find(|p| p.id == who) else {
        return;
    };
    let acts = !d.steps.is_empty();
    if acts || d.doing.is_some() {
        p.doing = d.doing.clone().unwrap_or_default();
        p.manner = d.manner;
        p.with = with.unwrap_or_default();
    } else {
        p.manner = d.manner.or(p.manner.take());
        if let Some(with) = with {
            p.with = with;
        }
    }
    if acts {
        p.halt(t);
    }
    p.until = Some(t + d.minutes.map_or(moments::LATER, |m| m * 60.0));
    p.steps = d.steps.into();
    p.told = String::new();
    p.nudged = false;
    if let Some(doing) = d.doing {
        st.event(who, "did", &[], Some(&doing));
    }
}

/// The captain's order: the same steps, before what the person had in mind. Their next turn says whose idea it was.
pub fn order(st: &mut State, who: &str, d: Decided) -> bool {
    let t = st.t;
    let Some(p) = st.people.iter_mut().find(|p| p.id == who) else {
        return false;
    };
    p.halt(t);
    let planned = std::mem::take(&mut p.steps);
    p.steps = d.steps.into_iter().chain(planned).collect();
    p.hold = false;
    p.nudged = true;
    p.told = "The captain ordered you to do this; you are free again.".into();
    st.revision += 1;
    true
}

/// Everybody goes on up to `until`: the step under way ends, the next begins.
pub fn advance(st: &mut State, cx: &Context, until: f64) -> Vec<Effect> {
    let mut run = Run {
        st,
        cx,
        i: 0,
        now: 0.0,
        effects: vec![],
    };
    for i in 0..run.st.people.len() {
        (run.i, run.now) = (i, run.st.t);
        run.person(until);
    }
    run.effects
}

pub(super) struct Run<'a> {
    pub st: &'a mut State,
    pub cx: &'a Context,
    pub i: usize,
    now: f64,
    pub effects: Vec<Effect>,
}

pub(super) type Refused = Result<(), String>;

impl Run<'_> {
    pub(super) fn me(&mut self) -> &mut Person {
        &mut self.st.people[self.i]
    }
    fn person(&mut self, until: f64) {
        let mut done = false;
        loop {
            if let Some(step) = &self.me().step {
                if step.until > until {
                    return;
                }
                let step = self.me().step.take().expect("a step");
                self.now = step.until.min(self.st.t);
                if let Err(why) = self.finish(step) {
                    self.me().refuse(why);
                }
                done = true;
                self.st.revision += 1;
            }
            let p = self.me();
            if p.hold || p.absent_since.is_some() {
                return;
            }
            let Some(act) = p.steps.pop_front() else {
                break;
            };
            // A step that cannot be done is told back, and the next one is tried all the same.
            if let Err(why) = self.start(act) {
                self.me().refuse(why);
            }
            done = true;
            self.st.revision += 1;
        }
        if done && self.me().told.is_empty() {
            self.me().told = DONE.into();
        }
    }

    /// The end of a step: only a walk has something left to do.
    fn finish(&mut self, step: Step) -> Refused {
        let Some(end) = step.end else {
            return Ok(());
        };
        let place = step.place.as_deref().and_then(|id| self.cx.place(id));
        let id = self.me().id.clone();
        let taken = place.filter(|p| occupied(self.st, p, &id));
        let from = match self.me().room == end.room {
            true => self.me().at,
            false => self.cx.catalog.center(end.room),
        };
        let p = self.me();
        (p.room, p.at) = (end.room, end.at);
        let ahead = [end.at[0] - from[0], end.at[1] - from[1]];
        if let Some(facing) = place.and_then(|p| p.facing) {
            p.facing = facing;
        } else if ahead != [0.0, 0.0] {
            p.facing = ahead[1].atan2(ahead[0]);
        }
        if let Some(taken) = taken {
            return Err(format!("The {} is taken.", taken.name));
        }
        p.place = place.map(|p| p.id.clone());
        if let Some(alarm) = &self.st.alarm
            && !alarm.rooms.contains(&end.room)
        {
            let (id, t) = (alarm.id, self.st.t);
            crew::remember_muster(&mut self.st.people[self.i], id, t);
        }
        if let Some(to) = step.to {
            let who = self.me().id.clone();
            if let Some(other) = self.st.people.iter_mut().find(|p| p.id == to) {
                other.nudged = true;
                self.st.event(&who, "came", &[("to", to.into())], None);
            }
        }
        Ok(())
    }

    pub(super) fn step(&mut self, kind: &str, seconds: f64) -> Step {
        Step {
            kind: kind.into(),
            since: self.now,
            until: self.now + seconds,
            end: None,
            thing: None,
            place: None,
            to: None,
        }
    }

    /// Starts a walk unless already there; `false` when there is nothing to walk.
    fn walk(&mut self, mut goal: Goal, to: Option<String>) -> Result<bool, String> {
        let me = self.st.people[self.i].clone();
        if !self.cx.built(goal.room) {
            return Err("That compartment is not built.".into());
        }
        let cleared = |r: &u8| self.st.alarm.as_ref().is_some_and(|a| a.rooms.contains(r));
        if cleared(&goal.room) && !cleared(&me.room) {
            return Err("The captain's muster is emptying that compartment.".into());
        }
        let place = goal.place.as_deref().and_then(|id| self.cx.place(id));
        if let Some(p) = place.filter(|p| occupied(self.st, p, &me.id)) {
            return Err(format!("The {} is taken.", p.name));
        }
        if let Some(p) = place.filter(|p| !p.single()) {
            goal.at = find::free_spot(self.st, &me.id, p);
        }
        if me.room == goal.room && places::apart(me.at, goal.at) < 0.05 {
            self.me().place = goal.place;
            return Ok(false);
        }
        let length = self.cx.catalog.way((me.room, me.at), (goal.room, goal.at));
        let mut step = self.step("go", length / self.cx.catalog.speed);
        step.end = Some(End {
            room: goal.room,
            at: goal.at,
        });
        (step.place, step.to) = (goal.place, to);
        let p = self.me();
        (p.place, p.pose, p.step) = (None, "stand".into(), Some(step));
        Ok(true)
    }

    /// Walks up first when the goal is out of reach, keeping the step for afterwards.
    pub(super) fn reach(&mut self, goal: Goal, act: &Act) -> Result<bool, String> {
        let me = &self.st.people[self.i];
        if me.room == goal.room && places::apart(me.at, goal.at) <= REACH {
            return Ok(true);
        }
        self.walk(goal, None)?;
        self.me().steps.push_front(act.clone());
        Ok(false)
    }

    fn start(&mut self, act: Act) -> Refused {
        match &act {
            Act::Go(to) => self.go(to),
            Act::Walk { room, at } => self.walk_to(room, *at),
            Act::Wear(outfit) => self.wear(outfit),
            Act::Take { thing, now } => self.take(&act, thing, now.clone()),
            Act::Put { place, now } => self.put(&act, place, now.clone()),
            Act::Give { to, now } => self.give(&act, to, now.clone()),
            Act::Pose(pose) => self.pose(&act, pose),
            Act::Move { what, x, y, turn } => self.shift(&act, what, (*x, *y, *turn)),
            Act::Build { room, beside } => {
                let number = |word: &str| {
                    find::room(self.cx, word)
                        .ok_or_else(|| format!("There is no compartment \"{word}\"."))
                };
                let room = number(room)?;
                let beside = beside.as_deref().map(number).transpose()?;
                let (who, name) = (self.me().id.clone(), self.me().name.clone());
                self.effects.push(Effect::Build {
                    who,
                    name,
                    room,
                    beside,
                });
                Ok(())
            }
            Act::Unknown(step) => Err(format!("{step} is not a step you can take.")),
        }
    }

    fn go(&mut self, to: &str) -> Refused {
        let me = self.st.people[self.i].clone();
        // The floor is wherever one stands.
        if to.trim().trim_start_matches("the ") == "floor" {
        } else if let Some(other) = find::person(self.st, &me.id, to) {
            let (goal, id) = (find::beside(self.cx, &me, other), other.id.clone());
            self.walk(goal, Some(id))?;
        } else if let Some(room) = find::room(self.cx, to) {
            if room != me.room {
                let at = crew::floor_spot(self.st, self.cx, room);
                self.walk(
                    Goal {
                        room,
                        at,
                        place: None,
                    },
                    None,
                )?;
            }
        } else if let Some(place) = find::place(self.st, self.cx, &me, to) {
            self.walk(find::to_place(place), None)?;
        } else if let Some(id) = find::thing(self.st, self.cx, &me, to) {
            let at = &self.st.thing(&id).expect("found").at;
            let goal = find::spot(self.st, self.cx, &me, at);
            self.walk(goal.ok_or("You cannot get to it.")?, None)?;
        } else {
            return Err(format!("There is no \"{to}\" aboard."));
        }
        Ok(())
    }

    fn walk_to(&mut self, room: &str, at: Option<[f64; 2]>) -> Refused {
        let room = find::room(self.cx, room)
            .ok_or_else(|| format!("There is no compartment \"{room}\"."))?;
        let drawn = &self.cx.catalog.rooms[&room];
        let inside =
            |at: [f64; 2]| (0..2).all(|i| (at[i] - drawn.at[i]).abs() <= drawn.size[i] / 2.0);
        if at.is_some_and(|at| !inside(at)) {
            return Err("That spot is outside the compartment.".into());
        }
        let at = at.unwrap_or_else(|| crew::floor_spot(self.st, self.cx, room));
        self.walk(
            Goal {
                room,
                at,
                place: None,
            },
            None,
        )?;
        Ok(())
    }

    fn pose(&mut self, act: &Act, pose: &str) -> Refused {
        let need = poses().get(pose).and_then(|p| p.get("on")).ok_or_else(|| {
            let all: Vec<&str> = poses().keys().map(String::as_str).collect();
            format!("There is no pose \"{pose}\"; there are {}.", all.join(", "))
        })?;
        let me = self.st.people[self.i].clone();
        let used = me.place.as_deref().and_then(|id| self.cx.place(id));
        let used_kind = used.map(|p| p.kind.as_str()).unwrap_or_default();
        if need == "floor" {
            if matches!(used_kind, "seat" | "bed") {
                self.me().place = None;
            }
        } else if used_kind != need && (need.as_str(), used_kind) != ("wall", "window") {
            let free = self
                .cx
                .places
                .iter()
                .filter(|p| p.kind == *need && !occupied(self.st, p, &me.id))
                .min_by(|a, b| {
                    let way =
                        |p: &Place| self.cx.catalog.way((me.room, me.at), (p.room, p.approach));
                    way(a).total_cmp(&way(b))
                })
                .ok_or_else(|| format!("There is no free {need} to use."))?;
            self.walk(find::to_place(free), None)?;
            self.me().steps.push_front(act.clone());
            return Ok(());
        }
        if me.pose != pose {
            let step = self.step("pose", HAND);
            let p = self.me();
            (p.pose, p.step) = (pose.to_owned(), Some(step));
        }
        Ok(())
    }
}
