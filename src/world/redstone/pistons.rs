//! Pistons : ce qu'ils poussent ou tirent (blocs collants, blocs qui cassent, limite de 12),
//! et le déplacement des blocs.

use super::*;

impl Redstone {
    /// Porte, trappe, portillon : s'ouvre quand le signal arrive, se ferme quand il part.
    /// Entre deux, la main garde la main.
    pub(super) fn opening(&mut self, w: &mut World, data: &GameData, now: u64, p: Pos, s: u32) {
        let mut on = self.receives(w, data, p, None);
        // Porte : les deux moitiés comptent ensemble
        let other = match data.prop(s, "upper_block_bit") {
            Some(Prop::Int(1)) => Some(step(p, DOWN)),
            Some(Prop::Int(0)) => Some(step(p, UP)),
            _ => None,
        };
        let other = other.filter(|o| data.block_name(w.get(o.0, o.1, o.2)) == data.block_name(s));
        if let Some(o) = other {
            on |= self.receives(w, data, o, None);
        }
        // (une seule position retient l'état de la porte : la moitié basse)
        let key = match (other, data.prop(s, "upper_block_bit")) {
            (Some(o), Some(Prop::Int(1))) => o,
            _ => p,
        };
        if !self.edge(key, on) {
            return;
        }
        if data.prop(s, "open_bit") == Some(Prop::Int(on as i32)) {
            return;
        }
        let Some(next) = data.with_props(s, &[("open_bit", Prop::Int(on as i32))]) else {
            return;
        };
        self.set(w, data, now, p, next);
        if let Some(o) = other {
            let os = w.get(o.0, o.1, o.2);
            if let Some(n) = data.with_props(os, &[("open_bit", Prop::Int(on as i32))]) {
                self.set(w, data, now, o, n);
            }
        }
        self.actions.push(Action::Toggled(p, next));
    }

    pub(super) fn piston(
        &mut self,
        w: &mut World,
        data: &GameData,
        now: u64,
        p: Pos,
        s: u32,
        sticky: bool,
    ) {
        let Some(face) = piston_facing(data, s) else {
            return;
        };
        let front = step(p, face);
        let fs = w.get(front.0, front.1, front.2);
        let extended =
            self.info(data, fs).kind == Kind::Head && piston_facing(data, fs) == Some(face);
        let want = self.receives(w, data, p, Some(face));
        if self.ask_pistons && want != extended {
            // (un piston bloqué ne demande rien : il ne bougera pas de toute façon)
            let moved = if want {
                match self.structure(w, data, p, face, true) {
                    Some(plan) => plan.moved,
                    None => return,
                }
            } else if sticky {
                // (comme au vrai retrait, la tête compte comme déjà retirée)
                self.hollow.set(Some(front));
                let plan = self.structure(w, data, p, face, false);
                self.hollow.set(None);
                plan.map(|p| p.moved).unwrap_or_default()
            } else {
                Vec::new()
            };
            self.actions.push(Action::PistonAsk {
                pos: p,
                face,
                sticky,
                extend: want,
                moved,
            });
            return;
        }
        if want && !extended {
            self.extend(w, data, now, p, face, sticky);
        } else if !want && extended {
            self.retract(w, data, now, p, face, sticky);
        }
    }

    /// Fait bouger un piston qui avait demandé (`Action::PistonAsk`) et que les plugins ont
    /// laissé faire. Il revoit son courant : s'il a changé entre-temps, il ne bouge pas.
    /// Renvoie, comme `tick`, les blocs changés et les actions.
    pub fn perform_piston(
        &mut self,
        w: &mut World,
        data: &GameData,
        now: u64,
        p: Pos,
    ) -> (Vec<(i32, i32, i32, u32)>, Vec<Action>) {
        let s = w.get(p.0, p.1, p.2);
        if let Kind::Piston(sticky) = self.info(data, s).kind {
            let ask = std::mem::replace(&mut self.ask_pistons, false);
            self.piston(w, data, now, p, s, sticky);
            self.ask_pistons = ask;
        }
        (
            std::mem::take(&mut self.changed),
            std::mem::take(&mut self.actions),
        )
    }

    /// Comment le bloc en `p` réagit à un piston (voir `PushRule`).
    pub(super) fn push_rule(&self, w: &World, data: &GameData, p: Pos) -> PushRule {
        // (un chunk pas encore généré ou chargé arrête la machine : rien n'est généré pour
        // elle, comme le jeu qui ne fait pas tourner ce qui est loin des joueurs)
        if !World::in_bounds(p.1) || !self.simulated_at(w, p) {
            return PushRule::Blocked;
        }
        if self.hollow.get() == Some(p) {
            return PushRule::Air;
        }
        let s = w.get(p.0, p.1, p.2);
        if s == self.air {
            return PushRule::Air;
        }
        // (un bloc qui porte des données : coffre, four, entonnoir… ne bouge pas encore)
        if w.tiles.get(p).is_some() {
            return PushRule::Blocked;
        }
        match self.info(data, s).kind {
            // Un piston sorti ne bouge pas ; rentré, il se pousse comme un bloc
            Kind::Piston(_) => {
                let Some(f) = piston_facing(data, s) else {
                    return PushRule::Blocked;
                };
                let ahead = step(p, f);
                return if self.kind_at(w, data, ahead) == Kind::Head {
                    PushRule::Blocked
                } else {
                    PushRule::Moves
                };
            }
            Kind::Head => return PushRule::Blocked,
            _ => {}
        }
        push_rule(data, s)
    }

    /// La case est-elle dans la distance de simulation d'un joueur (et son chunk prêt) ?
    pub(super) fn simulated_at(&self, w: &World, p: Pos) -> bool {
        let c = (p.0 >> 4, p.2 >> 4);
        if !w.is_ready(c.0, c.1) {
            return false;
        }
        match &self.simulated {
            None => true,
            Some((players, reach)) => players
                .iter()
                .any(|q| (q.0 - c.0).abs() <= *reach && (q.1 - c.1).abs() <= *reach),
        }
    }

    /// Le bloc en `p` peut-il bouger d'un cran vers `dir` ? (`crush` : un bloc fragile compte
    /// comme bougeable, il sera détruit). Comme `canPush` du jeu.
    pub(super) fn can_push(
        &self,
        w: &World,
        data: &GameData,
        p: Pos,
        dir: usize,
        crush: bool,
        extending: bool,
    ) -> bool {
        let to = step(p, dir);
        if !World::in_bounds(p.1) || !World::in_bounds(to.1) {
            return false;
        }
        match self.push_rule(w, data, p) {
            PushRule::Blocked => false,
            PushRule::PushOnly => extending,
            PushRule::Breaks => crush,
            _ => true,
        }
    }

    /// Les blocs que déplace un piston en `p` qui pousse vers `face` (`extending`) ou qui
    /// rentre (collant : il tire le bloc devant sa tête, que la tête soit déjà retirée). Blocs
    /// de slime et de miel compris : ils entraînent ce qui les touche (le miel ne colle pas au
    /// slime), 12 blocs au plus. None : le piston est bloqué.
    pub(super) fn structure(
        &self,
        w: &World,
        data: &GameData,
        p: Pos,
        face: usize,
        extending: bool,
    ) -> Option<PistonPlan> {
        let dir = if extending { face } else { opposite(face) };
        let start = if extending {
            step(p, face)
        } else {
            step(step(p, face), face)
        };
        let mut calc = Calc {
            piston: p,
            dir,
            extending,
            moved: Vec::new(),
            crushed: Vec::new(),
        };
        match self.push_rule(w, data, start) {
            PushRule::Air => return Some(calc.into_plan()),
            PushRule::Breaks => {
                if extending {
                    calc.crushed.push(start);
                }
                return Some(calc.into_plan());
            }
            _ => {}
        }
        if !self.can_push(w, data, start, dir, true, extending) {
            return if extending {
                None
            } else {
                Some(calc.into_plan())
            };
        }
        if !self.add_line(w, data, &mut calc, start, start, true)
            || !self.add_branches(w, data, &mut calc)
        {
            return if extending {
                None
            } else {
                Some(PistonPlan::default())
            };
        }
        Some(calc.into_plan())
    }

    /// Le bloc `b` colle-t-il au bloc collant `a` ?
    pub(super) fn sticks(&self, w: &World, data: &GameData, a: Pos, b: Pos) -> bool {
        let PushRule::Sticky(ka) = self.push_rule(w, data, a) else {
            return false;
        };
        match self.push_rule(w, data, b) {
            PushRule::Sticky(kb) => ka == kb,
            PushRule::Moves => true,
            _ => false,
        }
    }

    pub(super) fn add_line(
        &self,
        w: &World,
        data: &GameData,
        c: &mut Calc,
        origin: Pos,
        from: Pos,
        main: bool,
    ) -> bool {
        if self.push_rule(w, data, origin) == PushRule::Air {
            return true;
        }
        if !main && !self.sticks(w, data, from, origin) {
            return true;
        }
        if !self.can_push(w, data, origin, c.dir, false, c.extending)
            || origin == c.piston
            || c.moved.contains(&origin)
        {
            return true;
        }
        if c.moved.len() >= PUSH_LIMIT {
            return false;
        }
        c.moved.push(origin);
        // Les blocs collés derrière (du côté du piston) viennent avec
        let back = opposite(c.dir);
        let mut stuck = Vec::new();
        let mut cur = origin;
        loop {
            let next = step(cur, back);
            if !self.sticks(w, data, cur, next) {
                break;
            }
            if self.push_rule(w, data, next) == PushRule::Air
                || !self.can_push(w, data, next, c.dir, false, c.extending)
                || next == c.piston
            {
                break;
            }
            if stuck.len() + 1 + c.moved.len() > PUSH_LIMIT {
                return false;
            }
            stuck.push(next);
            cur = next;
        }
        let mut count = stuck.len();
        stuck.reverse();
        c.moved.extend(stuck);
        // Puis ce qui est devant, poussé à la file
        let mut ahead = origin;
        loop {
            ahead = step(ahead, c.dir);
            if let Some(index) = c.moved.iter().position(|q| *q == ahead) {
                // (la file rejoint des blocs déjà comptés : remise en ordre, comme le jeu)
                let len = c.moved.len();
                let mut list: Vec<Pos> = c.moved[..index].to_vec();
                list.extend_from_slice(&c.moved[len - count..]);
                list.extend_from_slice(&c.moved[index..len - count]);
                c.moved = list;
                return self.add_branches(w, data, c);
            }
            match self.push_rule(w, data, ahead) {
                PushRule::Air => return true,
                _ if !self.can_push(w, data, ahead, c.dir, true, c.extending)
                    || ahead == c.piston =>
                {
                    return false
                }
                PushRule::Breaks => {
                    c.crushed.push(ahead);
                    return true;
                }
                _ => {}
            }
            if c.moved.len() >= PUSH_LIMIT {
                return false;
            }
            c.moved.push(ahead);
            count += 1;
        }
    }

    /// Les blocs collants de la structure entraînent leurs voisins de côté.
    pub(super) fn add_branches(&self, w: &World, data: &GameData, c: &mut Calc) -> bool {
        let mut i = 0;
        while i < c.moved.len() {
            let q = c.moved[i];
            if matches!(self.push_rule(w, data, q), PushRule::Sticky(_)) {
                for f in 0..6 {
                    if f / 2 == c.dir / 2 {
                        continue;
                    }
                    if !self.add_line(w, data, c, step(q, f), q, false) {
                        return false;
                    }
                }
            }
            i += 1;
        }
        true
    }

    /// Déplace d'un cran vers `dir` les blocs du plan : les fragiles sont détruits (le serveur
    /// les fait tomber en objets), les autres glissent ensemble. Ce qui regarde les cases
    /// vidées ou remplies (observateurs compris, même déplacés) le voit.
    pub(super) fn move_blocks(
        &mut self,
        w: &mut World,
        data: &GameData,
        now: u64,
        plan: &PistonPlan,
        dir: usize,
    ) {
        let air = self.air;
        for q in &plan.crushed {
            let s = w.get(q.0, q.1, q.2);
            if s != air {
                self.actions.push(Action::Crushed(*q, s));
                self.set(w, data, now, *q, air);
            }
        }
        let states: Vec<u32> = plan.moved.iter().map(|q| w.get(q.0, q.1, q.2)).collect();
        for q in &plan.moved {
            self.set(w, data, now, *q, air);
        }
        for (q, s) in plan.moved.iter().zip(states) {
            self.set(w, data, now, step(*q, dir), s);
        }
        // Un observateur déplacé se déclenche (comme dans le jeu : mise à jour « déplacé »,
        // voir `BlockObserver` de PowerNukkitX) ; ce qui regarde une case vidée ou remplie aussi
        let mut touched: HashSet<Pos> = HashSet::new();
        for q in &plan.moved {
            let to = step(*q, dir);
            let s = w.get(to.0, to.1, to.2);
            if self.info(data, s).kind == Kind::Observer
                && data.prop(s, "powered_bit") == Some(Prop::Int(0))
            {
                self.plan(now + 2, to);
            }
        }
        for q in &plan.moved {
            touched.insert(*q);
            touched.insert(step(*q, dir));
        }
        for q in touched {
            for f in 0..6 {
                let n = step(q, f);
                let s = w.get(n.0, n.1, n.2);
                if self.info(data, s).kind == Kind::Observer
                    && observer_facing(data, s) == Some(opposite(f))
                    && data.prop(s, "powered_bit") == Some(Prop::Int(0))
                {
                    self.plan(now + 2, n);
                }
            }
        }
    }

    pub(super) fn extend(
        &mut self,
        w: &mut World,
        data: &GameData,
        now: u64,
        p: Pos,
        face: usize,
        sticky: bool,
    ) {
        let Some(plan) = self.structure(w, data, p, face, true) else {
            return;
        };
        let head = if sticky {
            "minecraft:sticky_piston_arm_collision"
        } else {
            "minecraft:piston_arm_collision"
        };
        let Some(head) = data.default_state(head).and_then(|h| {
            data.with_props(h, &[("facing_direction", Prop::Int(piston_value(face)))])
        }) else {
            return;
        };
        self.move_blocks(w, data, now, &plan, face);
        self.set(w, data, now, step(p, face), head);
        self.actions.push(Action::Piston {
            pos: p,
            face,
            sticky,
            extended: true,
        });
    }

    pub(super) fn retract(
        &mut self,
        w: &mut World,
        data: &GameData,
        now: u64,
        p: Pos,
        face: usize,
        sticky: bool,
    ) {
        let front = step(p, face);
        let air = self.air;
        self.set(w, data, now, front, air);
        if sticky {
            if let Some(plan) = self.structure(w, data, p, face, false) {
                self.move_blocks(w, data, now, &plan, opposite(face));
            }
        }
        self.actions.push(Action::Piston {
            pos: p,
            face,
            sticky,
            extended: false,
        });
    }
}
