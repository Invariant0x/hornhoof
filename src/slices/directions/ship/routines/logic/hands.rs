//! What the hands do: take a thing, put it down, give it to somebody.

use super::{
    crew::free_slot,
    decision::Act,
    find::{self, Goal},
    places::Place,
    state::Spot,
    steps::{HAND, Refused, Run},
};

impl Run<'_> {
    fn held(&mut self) -> Result<(String, String), String> {
        let id = self.me().holding.clone().ok_or("Your hands are empty.")?;
        let kind = self
            .st
            .thing(&id)
            .map(|t| t.kind.clone())
            .unwrap_or_default();
        Ok((id, kind))
    }

    /// Moves a thing and tells of it.
    fn hand(&mut self, thing: &str, at: Spot, now: Option<String>, key: &str, to: Option<String>) {
        let mut step = self.step(key, HAND);
        step.thing = Some(thing.to_owned());
        step.to.clone_from(&to);
        if let Spot::Place { place, .. } = &at {
            step.place = Some(place.clone());
        }
        let who = self.me().id.clone();
        let mut kind = String::new();
        if let Some(t) = self.st.things.iter_mut().find(|t| t.id == thing) {
            t.at = at;
            t.state = now.or(t.state.take());
            kind.clone_from(&t.kind);
        }
        self.me().step = Some(step);
        let mut params = vec![("thing", kind.into())];
        params.extend(to.map(|to| ("to", to.into())));
        self.st.event(&who, key, &params, None);
    }

    pub(super) fn take(&mut self, act: &Act, what: &str, now: Option<String>) -> Refused {
        let me = self.st.people[self.i].clone();
        let id = find::thing(self.st, self.cx, &me, what)
            .ok_or_else(|| format!("There is no \"{what}\" aboard."))?;
        let thing = self.st.thing(&id).expect("found").clone();
        if me.holding.as_ref() == Some(&id) {
            return Ok(());
        }
        if let Spot::Person { person } = &thing.at {
            let name = self.st.person(person).map_or("Somebody", |p| &p.name);
            return Err(format!("{name} has the {} in their hands.", thing.kind));
        }
        if me.holding.is_some() {
            let (_, kind) = self.held()?;
            return Err(format!("Your hands are full: you hold a {kind}."));
        }
        let goal = find::spot(self.st, self.cx, &me, &thing.at);
        if self.reach(goal.ok_or("You cannot get to it.")?, act)? {
            self.me().holding = Some(id.clone());
            self.hand(&id, Spot::Person { person: me.id }, now, "take", None);
        }
        Ok(())
    }

    pub(super) fn put(&mut self, act: &Act, whereto: &str, now: Option<String>) -> Refused {
        let (id, kind) = self.held()?;
        let me = self.st.people[self.i].clone();
        if whereto.is_empty() || whereto.eq_ignore_ascii_case("floor") {
            self.me().holding = None;
            let floor = Spot::Floor {
                room: me.room,
                floor: me.at,
            };
            self.hand(&id, floor, now, "put", None);
            return Ok(());
        }
        if find::person(self.st, &me.id, whereto).is_some() {
            return self.give(act, whereto, now);
        }
        let place: &Place = find::place(self.st, self.cx, &me, whereto)
            .ok_or_else(|| format!("There is no \"{whereto}\" aboard."))?;
        let Some(slot) = free_slot(self.st, place) else {
            return Err(format!(
                "There is no room for the {kind} on the {}.",
                place.name
            ));
        };
        let goal = Goal {
            room: place.room,
            at: place.approach,
            place: (!place.single()).then(|| place.id.clone()),
        };
        if self.reach(goal, act)? {
            self.me().holding = None;
            let at = Spot::Place {
                place: place.id.clone(),
                slot,
            };
            self.hand(&id, at, now, "put", None);
        }
        Ok(())
    }

    pub(super) fn give(&mut self, act: &Act, to: &str, now: Option<String>) -> Refused {
        let (id, _) = self.held()?;
        let me = self.st.people[self.i].clone();
        let other = find::person(self.st, &me.id, to)
            .ok_or_else(|| format!("{to} is not aboard."))?
            .clone();
        if other.holding.is_some() {
            return Err(format!("{}'s hands are full.", other.name));
        }
        if !self.reach(find::beside(self.cx, &me, &other), act)? {
            return Ok(());
        }
        self.me().holding = None;
        let taker = Spot::Person {
            person: other.id.clone(),
        };
        if let Some(p) = self.st.people.iter_mut().find(|p| p.id == other.id) {
            (p.holding, p.nudged) = (Some(id.clone()), true);
        }
        self.hand(&id, taker, now, "give", Some(other.id));
        Ok(())
    }
}
