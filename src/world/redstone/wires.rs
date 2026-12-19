//! Poudre de redstone : liaisons, forme affichée et calcul des niveaux d'un réseau.

use super::*;

impl Redstone {
    /// La poudre en `p` se relie-t-elle à ce qui est du côté `f` (horizontal) ?
    pub(super) fn wire_links(&self, w: &World, data: &GameData, p: Pos, f: usize) -> bool {
        let n = step(p, f);
        let s = w.get(n.0, n.1, n.2);
        let i = self.info(data, s);
        match i.kind {
            Kind::Wire
            | Kind::Torch
            | Kind::Lever
            | Kind::Button
            | Kind::Plate(_)
            | Kind::Detector
            | Kind::Block
            | Kind::Source(_)
            | Kind::Plugin
            | Kind::Daylight
            | Kind::Target
            | Kind::TrappedChest
            | Kind::Hook
            | Kind::Comparator => return true,
            Kind::Repeater => {
                return diode_output(data, s)
                    .map(|o| o == f || o == opposite(f))
                    .unwrap_or(false)
            }
            Kind::Observer => return observer_facing(data, s).map(opposite) == Some(opposite(f)),
            _ => {}
        }
        if !i.conductor && self.kind_at(w, data, step(n, DOWN)) == Kind::Wire {
            return true;
        }
        !self.conductor_at(w, data, step(p, UP)) && self.kind_at(w, data, step(n, UP)) == Kind::Wire
    }

    /// Côtés vers lesquels la poudre envoie son signal. Seule, elle forme une croix et
    /// alimente ses quatre côtés (comme dans Bedrock) ; reliée d'un seul côté, elle file
    /// tout droit.
    pub(super) fn wire_points(&self, w: &World, data: &GameData, p: Pos) -> Vec<usize> {
        let links: Vec<usize> = SIDES
            .iter()
            .copied()
            .filter(|f| self.wire_links(w, data, p, *f))
            .collect();
        match links.len() {
            0 => SIDES.to_vec(),
            1 => vec![links[0], opposite(links[0])],
            _ => links,
        }
    }

    /// La poudre en `p` dessinée comme le jeu l'attend : depuis la 1.26, Bedrock ne la relie plus
    /// de lui-même à ses voisines, il lit `redstone_north`… (`none`, `side` ou `up` quand elle
    /// grimpe le flanc d'un bloc). Seule, elle forme une croix ; reliée d'un seul côté, elle
    /// file tout droit (comme `wire_points`). None : rien à changer, ou des données sans ces états.
    pub(super) fn wire_shape(&self, w: &World, data: &GameData, p: Pos, s: u32) -> Option<u32> {
        let points = self.wire_points(w, data, p);
        let roof = self.conductor_at(w, data, step(p, UP));
        let mut props: Vec<(&str, Prop)> = Vec::with_capacity(4);
        for f in SIDES {
            let key = match f {
                NORTH => "redstone_north",
                SOUTH => "redstone_south",
                WEST => "redstone_west",
                _ => "redstone_east",
            };
            let n = step(p, f);
            let value = if !points.contains(&f) {
                "none"
            } else if !roof
                && self.conductor_at(w, data, n)
                && self.kind_at(w, data, step(n, UP)) == Kind::Wire
            {
                "up"
            } else {
                "side"
            };
            props.push((key, Prop::Str(value.to_string())));
        }
        let next = data.with_props(s, &props)?;
        (next != s).then_some(next)
    }

    /// La forme que doit prendre tout de suite la poudre en `p` (None si ce n'est pas de la
    /// poudre ou si elle l'a déjà) : le serveur l'envoie dès la pose, sans attendre le tick.
    pub fn wire_shape_now(&self, w: &World, data: &GameData, p: Pos) -> Option<u32> {
        let s = w.get(p.0, p.1, p.2);
        if self.info(data, s).kind != Kind::Wire {
            return None;
        }
        self.wire_shape(w, data, p, s)
    }

    /// Poudres reliées directement à celle-ci (même hauteur, marche montante ou descendante).
    pub(super) fn wire_neighbours(&self, w: &World, data: &GameData, p: Pos) -> Vec<Pos> {
        let mut out = Vec::new();
        let roof = self.conductor_at(w, data, step(p, UP));
        for f in SIDES {
            let n = step(p, f);
            let i = self.info(data, w.get(n.0, n.1, n.2));
            if i.kind == Kind::Wire {
                out.push(n);
                continue;
            }
            if !i.conductor && self.kind_at(w, data, step(n, DOWN)) == Kind::Wire {
                out.push(step(n, DOWN));
            }
            if !roof && self.kind_at(w, data, step(n, UP)) == Kind::Wire {
                out.push(step(n, UP));
            }
        }
        out
    }

    /// Recalcule d'un coup tout le réseau de poudre qui passe par `start`.
    pub(super) fn solve_wires(&mut self, w: &mut World, data: &GameData, now: u64, start: Pos) {
        let mut nodes = vec![start];
        let mut index: HashMap<Pos, usize> = HashMap::from([(start, 0)]);
        let mut edges: Vec<Vec<usize>> = Vec::new();
        let mut i = 0;
        while i < nodes.len() {
            let mut list = Vec::new();
            for n in self.wire_neighbours(w, data, nodes[i]) {
                let j = match index.get(&n) {
                    Some(j) => *j,
                    None if nodes.len() < MAX_NETWORK => {
                        index.insert(n, nodes.len());
                        nodes.push(n);
                        nodes.len() - 1
                    }
                    None => continue,
                };
                list.push(j);
            }
            edges.push(list);
            i += 1;
        }
        // Signal venu d'ailleurs que de la poudre, puis propagation (−1 par bloc)
        let mut power: Vec<u8> = nodes
            .iter()
            .map(|p| {
                (0..6)
                    .map(|f| self.input(w, data, *p, f, true))
                    .max()
                    .unwrap_or(0)
            })
            .collect();
        let mut heap: BinaryHeap<(u8, usize)> = power
            .iter()
            .enumerate()
            .filter(|(_, l)| **l > 1)
            .map(|(i, l)| (*l, i))
            .collect();
        while let Some((level, i)) = heap.pop() {
            if level != power[i] {
                continue;
            }
            for &j in &edges[i] {
                if power[j] < level - 1 {
                    power[j] = level - 1;
                    if power[j] > 1 {
                        heap.push((power[j], j));
                    }
                }
            }
        }
        for p in &nodes {
            self.solved.insert(*p);
        }
        for (i, p) in nodes.iter().enumerate() {
            let s = w.get(p.0, p.1, p.2);
            if signal(data, s) != power[i] {
                if let Some(next) =
                    data.with_props(s, &[("redstone_signal", Prop::Int(power[i] as i32))])
                {
                    self.set(w, data, now, *p, next);
                }
            }
        }
    }
}
