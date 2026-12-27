//! Steps that change something of the ship or of oneself: a piece of furniture, the clothes.

use super::{
    Effect, biography,
    decision::Act,
    find::{self, Goal},
    places::Placement,
    steps::{HAND, Refused, Run},
};

impl Run<'_> {
    pub(super) fn wear(&mut self, outfit: &str) -> Refused {
        let all = biography::outfits();
        if !all.iter().any(|o| o == outfit) {
            let all = all.join(", ");
            return Err(format!("There is no outfit \"{outfit}\"; there are {all}."));
        }
        let step = self.step("wear", HAND);
        let p = self.me();
        p.biography.wardrobe_style = outfit.to_owned();
        p.step = Some(step);
        Ok(())
    }

    pub(super) fn shift(
        &mut self,
        act: &Act,
        what: &str,
        to: (Option<f64>, Option<f64>, Option<i64>),
    ) -> Refused {
        let me = self.st.people[self.i].clone();
        let named = find::plain(what)
            .parse::<u32>()
            .ok()
            .filter(|code| self.cx.catalog.furniture.contains_key(code));
        let code = named
            .or_else(|| find::place(self.st, self.cx, &me, what)?.furniture)
            .ok_or_else(|| format!("\"{what}\" is not a piece that can be moved."))?;
        let carried = self
            .cx
            .places
            .iter()
            .find(|p| p.furniture == Some(code))
            .ok_or_else(|| format!("There is no \"{what}\" aboard."))?;
        if to == (None, None, None) {
            return Err("Say where to move it: x, y or turn.".into());
        }
        let goal = Goal {
            room: carried.room,
            at: carried.approach,
            place: None,
        };
        if !self.reach(goal, act)? {
            return Ok(());
        }
        let now = self.cx.layout.iter().find(|p| p.code == code);
        let pivot = self.cx.catalog.furniture[&code];
        let placement = Placement {
            code,
            room: carried.room,
            x: to.0.unwrap_or_else(|| now.map_or(pivot[0], |p| p.x)),
            y: to.1.unwrap_or_else(|| now.map_or(pivot[1], |p| p.y)),
            turn: to
                .2
                .unwrap_or_else(|| now.map_or(0, |p| p.turn))
                .rem_euclid(4),
            hidden: None,
            by: Some(me.id.clone()),
        };
        let step = self.step("move", HAND);
        self.me().step = Some(step);
        self.effects.push(Effect::Move {
            who: me.id,
            name: me.name,
            from: now.cloned(),
            to: placement,
        });
        Ok(())
    }
}
