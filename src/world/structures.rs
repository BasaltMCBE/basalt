//! Structures du terrain vanilla : villages, pyramides du désert, temples de la jungle,
//! mines abandonnées, avant-postes de pillards, cités antiques, ruines de piste et chambres
//! des épreuves.
//!
//! Si les plans officiels du jeu sont fournis (voir `templates`), les villages, avant-postes,
//! cités antiques et ruines de piste sont assemblés avec eux. Sinon, et pour les autres
//! structures, chaque structure est reconstruite à la main, au plus près de celle du jeu.
//!
//! Comme le reste du terrain, tout se déduit de la graine. Une structure est d'abord
//! calculée en entier (un « plan » : les blocs rangés par chunk, et ses coffres), une seule
//! fois, puis chaque chunk qu'elle touche y prend sa part au moment de sa génération. Les
//! emplacements suivent une grille comme dans le jeu : un village au plus par carré de 34
//! chunks de côté, un temple par carré de 32, et une mine dans environ 0,4 % des chunks.
//!
//! Les coffres sont vides dans le terrain : leur butin est tiré au premier clic du joueur
//! (`loot`), à partir de leur position, donc le même pour une graine donnée.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use super::generator::{mix, Palette, Rng, SEA_LEVEL};
use super::templates::{pick as pick_plan, Layout, Rules, Templates};
use super::vanilla::{Vanilla, B};
use super::{MAX_Y, MIN_Y};

mod locate;
mod loot;
mod mansion;
mod mineshaft;
mod official;
mod recent;
mod strongholds;
mod temples;
mod village;
pub use locate::*;
pub use loot::*;
use mansion::*;
use mineshaft::*;
use official::*;
use recent::*;
pub use strongholds::*;
use temples::*;
use village::*;
mod handmade;

/// Une structure calculée : ses blocs et ses coffres, rangés par chunk.
#[derive(Default)]
pub struct Plan {
    blocks: HashMap<(i32, i32), Vec<(u8, i16, u8, u32)>>,
    /// Colonnes (x, z locaux, hauteur) au-dessus desquelles les arbres sont abattus
    clear: HashMap<(i32, i32), Vec<(u8, u8, i16)>>,
    chests: HashMap<(i32, i32), Vec<(u8, i16, u8, Loot)>>,
    beds: HashMap<(i32, i32), Vec<(u8, i16, u8, u8)>>,
    /// Cloches (x local, y, z local) : le cœur d'un village
    bells: HashMap<(i32, i32), Vec<(u8, i16, u8)>>,
    /// Zones (x min, z min, x max, z max) où aucun arbre ne pousse : un arbre dont le pied y
    /// tombe n'est pas dessiné du tout, plutôt que coupé
    no_trees: Vec<(i32, i32, i32, i32)>,
    /// Pièces rigides dont le relief épouse la base
    pads: Vec<super::vanilla::Pad>,
    /// Générateurs de monstres (x local, y, z local, créature)
    spawners: HashMap<(i32, i32), Vec<(u8, i16, u8, &'static str)>>,
    /// Habitants posés une fois pour toutes (grands gardiens, sorcière, illageois…)
    mobs: HashMap<(i32, i32), Vec<((i32, i32, i32), &'static str)>>,
    /// Endroits où naissent les créatures propres à la structure (gardiens, sorcières,
    /// pillards), et lesquelles
    spawns: Vec<((i32, i32, i32), &'static str)>,
}

impl Plan {
    /// Générateurs de monstres de la structure dans ce chunk.
    pub fn spawners_in(&self, cx: i32, cz: i32) -> &[(u8, i16, u8, &'static str)] {
        self.spawners
            .get(&(cx, cz))
            .map(|v| v.as_slice())
            .unwrap_or(&[])
    }

    /// Pièces dont le terrain doit épouser la base.
    pub fn pads(&self) -> &[super::vanilla::Pad] {
        &self.pads
    }
    /// Blocs de la structure qui tombent dans ce chunk : (x, y, z locaux, état).
    pub fn blocks_in(&self, cx: i32, cz: i32) -> &[(u8, i16, u8, u32)] {
        self.blocks
            .get(&(cx, cz))
            .map(|v| v.as_slice())
            .unwrap_or(&[])
    }

    /// Vrai si un arbre dont le pied est en (x, z) gênerait la structure.
    pub fn blocks_tree(&self, x: i32, z: i32) -> bool {
        self.no_trees
            .iter()
            .any(|&(x0, z0, x1, z1)| x >= x0 && x <= x1 && z >= z0 && z <= z1)
    }

    /// Cloches de la structure dans ce chunk.
    pub fn bells_in(&self, cx: i32, cz: i32) -> &[(u8, i16, u8)] {
        self.bells
            .get(&(cx, cz))
            .map(|v| v.as_slice())
            .unwrap_or(&[])
    }

    /// Lits de la structure dans ce chunk, avec leur couleur.
    pub fn beds_in(&self, cx: i32, cz: i32) -> &[(u8, i16, u8, u8)] {
        self.beds
            .get(&(cx, cz))
            .map(|v| v.as_slice())
            .unwrap_or(&[])
    }

    /// Colonnes de ce chunk où les arbres sont abattus au-dessus d'une hauteur.
    pub fn clear_in(&self, cx: i32, cz: i32) -> &[(u8, u8, i16)] {
        self.clear
            .get(&(cx, cz))
            .map(|v| v.as_slice())
            .unwrap_or(&[])
    }

    /// Coffres de la structure dans ce chunk, avec leur table de butin.
    pub fn chests_in(&self, cx: i32, cz: i32) -> &[(u8, i16, u8, Loot)] {
        self.chests
            .get(&(cx, cz))
            .map(|v| v.as_slice())
            .unwrap_or(&[])
    }

    /// Habitants de la structure posés dans ce chunk.
    pub fn mobs_in(&self, cx: i32, cz: i32) -> &[((i32, i32, i32), &'static str)] {
        self.mobs
            .get(&(cx, cz))
            .map(|v| v.as_slice())
            .unwrap_or(&[])
    }

    /// Endroits où naissent les créatures propres à la structure.
    pub fn spawns(&self) -> &[((i32, i32, i32), &'static str)] {
        &self.spawns
    }

    /// Plan vide : rien à construire ici (biome ou terrain refusé).
    pub fn is_empty(&self) -> bool {
        self.blocks.is_empty()
    }
}

// --- Emplacements -----------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
enum Kind {
    Village,
    DesertPyramid,
    JungleTemple,
    Mineshaft,
    PillagerOutpost,
    TrailRuins,
    TrialChambers,
    AncientCity,
    Shipwreck,
    OceanRuin,
    Igloo,
    RuinedPortal,
    /// Squelette fossile enfoui (désert, marais) : un chunk sur 64, comme les mines
    Fossil,
    Mansion,
    /// Fort : en anneaux autour du centre du monde, comme dans le jeu (voir `strongholds`)
    Stronghold,
    /// Monument océanique : océans profonds
    Monument,
    /// Cabane de sorcière : marais
    SwampHut,
    /// Trésor enfoui : un chunk de plage sur cent
    BuriedTreasure,
    /// Puits du désert : un chunk de désert sur mille
    DesertWell,
    /// Donjon : une salle sous terre, un chunk sur huit
    Dungeon,
}

/// Structures placées sur une grille : (sorte, espacement, séparation, sel, portée en chunks).
const GRID: [(Kind, i32, i32, u64, i32); 14] = [
    (Kind::Monument, 32, 5, 10_387_313, 4),
    (Kind::SwampHut, 32, 8, 14_357_620, 1),
    (Kind::Village, 34, 8, 10_387_312, 6),
    (Kind::DesertPyramid, 32, 8, 14_357_617, 2),
    (Kind::JungleTemple, 32, 8, 14_357_619, 2),
    (Kind::PillagerOutpost, 32, 8, 165_745_296, 2),
    (Kind::TrailRuins, 34, 8, 83_469_867, 6),
    (Kind::TrialChambers, 34, 12, 94_251_327, 4),
    (Kind::AncientCity, 24, 8, 20_083_232, 8),
    (Kind::Shipwreck, 24, 4, 165_745_295, 2),
    (Kind::OceanRuin, 20, 8, 14_357_621, 3),
    (Kind::Igloo, 32, 8, 14_357_618, 1),
    (Kind::RuinedPortal, 40, 15, 34_222_645, 2),
    (Kind::Mansion, 80, 20, 10_387_319, 8),
];

/// Plans déjà calculés (y compris « rien ici »), partagés par les fils de génération.
#[derive(Default)]
pub struct PlanCache {
    /// Deux générations : les plans récents, et ceux d'avant le dernier tri. Un plan
    /// demandé de nouveau repasse dans les récents ; les autres sont oubliés au tri suivant.
    /// (Auparavant tout était vidé d'un coup : les grandes structures proches, comme une
    /// cité antique, étaient alors recalculées en boucle.)
    plans: Mutex<(
        HashMap<(Kind, i32, i32), Arc<Plan>>,
        HashMap<(Kind, i32, i32), Arc<Plan>>,
    )>,
    /// Vrai dès qu'un chunk a été généré avec les plans officiels (sans eux, les épaves,
    /// ruines océaniques, igloos et portails en ruine n'existent pas : `/locate` le sait)
    official: std::sync::atomic::AtomicBool,
    /// Les forts du monde (chunks), calculés une fois
    strongholds: std::sync::OnceLock<Vec<(i32, i32)>>,
}

const CACHE_PLANS: usize = 2048;

/// Chunk de départ d'une structure dans une case de la grille (`spacing` chunks de côté,
/// au moins `separation` chunks entre deux structures).
fn grid_start(seed: u64, rx: i32, rz: i32, spacing: i32, separation: i32, salt: u64) -> (i32, i32) {
    let mut r = Rng::new(mix(seed, rx as i64, rz as i64, salt));
    let range = (spacing - separation) as u32;
    (
        rx * spacing + r.below(range) as i32,
        rz * spacing + r.below(range) as i32,
    )
}

/// Les structures dont un morceau tombe dans ce chunk.
pub fn near(v: &Vanilla, p: &Palette, cache: &PlanCache, cx: i32, cz: i32) -> Vec<Arc<Plan>> {
    let seed = v.seed();
    if p.templates.is_some() {
        cache
            .official
            .store(true, std::sync::atomic::Ordering::Relaxed);
    }
    let mut starts: Vec<(Kind, i32, i32)> = Vec::new();
    for (kind, spacing, separation, salt, reach) in GRID {
        let (rx0, rz0) = (cx.div_euclid(spacing), cz.div_euclid(spacing));
        for rx in rx0 - 1..=rx0 + 1 {
            for rz in rz0 - 1..=rz0 + 1 {
                let (sx, sz) = grid_start(seed, rx, rz, spacing, separation, salt);
                if (sx - cx).abs() <= reach && (sz - cz).abs() <= reach {
                    starts.push((kind, sx, sz));
                }
            }
        }
    }
    for &(sx, sz) in strongholds(v, cache) {
        if (sx - cx).abs() <= STRONGHOLD_REACH && (sz - cz).abs() <= STRONGHOLD_REACH {
            starts.push((Kind::Stronghold, sx, sz));
        }
    }
    // Trésors, puits et donjons : chacun tient dans son chunk
    for (kind, salt, odds) in [
        (Kind::BuriedTreasure, 77_003, 100),
        (Kind::DesertWell, 77_004, 1000),
        (Kind::Dungeon, 77_005, 8),
    ] {
        if mix(seed, cx as i64, cz as i64, salt).is_multiple_of(odds) {
            starts.push((kind, cx, cz));
        }
    }
    for dx in -5..=5 {
        for dz in -5..=5 {
            if mix(seed, (cx + dx) as i64, (cz + dz) as i64, 77_001) % 1000 < 4 {
                starts.push((Kind::Mineshaft, cx + dx, cz + dz));
            }
            // Fossiles : petits, un chunk de portée suffit
            if dx.abs() <= 1
                && dz.abs() <= 1
                && p.templates.is_some()
                && mix(seed, (cx + dx) as i64, (cz + dz) as i64, 77_002).is_multiple_of(64)
            {
                starts.push((Kind::Fossil, cx + dx, cz + dz));
            }
        }
    }
    let mut out = Vec::new();
    for key in starts {
        let known = cache.plans.lock().ok().and_then(|mut m| {
            if let Some(p) = m.0.get(&key) {
                return Some(p.clone());
            }
            let p = m.1.remove(&key)?;
            m.0.insert(key, p.clone());
            Some(p)
        });
        let plan = match known {
            Some(plan) => plan,
            None => {
                let plan = Arc::new(build(v, p, key));
                if let Ok(mut m) = cache.plans.lock() {
                    if m.0.len() >= CACHE_PLANS {
                        let recent = std::mem::take(&mut m.0);
                        m.1 = recent;
                    }
                    m.0.insert(key, plan.clone());
                }
                plan
            }
        };
        if !plan.is_empty() {
            out.push(plan);
        }
    }
    out
}

/// Construit le plan complet d'une structure à partir de son point de départ.
fn build(v: &Vanilla, p: &Palette, (kind, sx, sz): (Kind, i32, i32)) -> Plan {
    let mut b = Builder::new(v, p);
    let mut rng = Rng::new(mix(v.seed(), sx as i64, sz as i64, 31_337 + kind as u64));
    let (x, z) = (sx * 16 + 8, sz * 16 + 8);
    // Plans officiels du jeu, s'ils sont fournis : villages, avant-postes, cités antiques et
    // ruines de piste assemblés comme dans le jeu
    if let Some(t) = p.templates.clone() {
        if official(&mut b, &t, &mut rng, kind, sx, sz) {
            outpost_spawns(&mut b, kind, x, z);
            return b.finish();
        }
    }
    match kind {
        Kind::Village => {
            let biome = b.biome(x, z);
            if let Some(style) = Style::for_biome(biome) {
                village(&mut b, &mut rng, x, z, &style);
            }
        }
        Kind::DesertPyramid => {
            if b.biome(x, z) == B::Desert && b.top(x, z) > SEA_LEVEL {
                desert_pyramid(&mut b, x - 10, z - 10);
            }
        }
        Kind::JungleTemple => {
            if matches!(b.biome(x, z), B::Jungle | B::BambooJungle) && b.top(x, z) > SEA_LEVEL {
                jungle_temple(&mut b, &mut rng, x - 6, z - 7);
            }
        }
        Kind::Mineshaft => mineshaft(&mut b, &mut rng, x, z),
        Kind::PillagerOutpost => {
            if let Some((x, y, z)) = placed(v, kind, sx, sz) {
                pillager_outpost(&mut b, &mut rng, x - 3, y - 1, z - 3);
            }
        }
        Kind::TrailRuins => {
            if placed(v, kind, sx, sz).is_some() {
                trail_ruins(&mut b, &mut rng, x, z);
            }
        }
        Kind::TrialChambers => {
            if let Some((x, y, z)) = placed(v, kind, sx, sz) {
                trial_chambers(&mut b, &mut rng, x, y, z);
            }
        }
        Kind::AncientCity => {
            if placed(v, kind, sx, sz).is_some() {
                ancient_city(&mut b, &mut rng, x, z);
            }
        }
        Kind::Stronghold => {
            if let Some((x, y, z)) = placed(v, kind, sx, sz) {
                stronghold(&mut b, &mut rng, x, y, z);
            }
        }
        // Sans les plans du jeu, pas de version faite à la main
        // Sans les plans du jeu : les versions faites à la main
        Kind::Shipwreck => {
            if let Some(at) = placed(v, kind, sx, sz) {
                handmade::shipwreck(&mut b, &mut rng, at);
            }
        }
        Kind::OceanRuin => {
            if let Some(at) = placed(v, kind, sx, sz) {
                handmade::ocean_ruin(&mut b, &mut rng, at);
            }
        }
        Kind::Igloo => {
            if let Some(at) = placed(v, kind, sx, sz) {
                handmade::igloo(&mut b, &mut rng, at);
            }
        }
        Kind::RuinedPortal => {
            if let Some(at) = placed(v, kind, sx, sz) {
                handmade::ruined_portal(&mut b, &mut rng, at);
            }
        }
        Kind::Fossil => {
            if let Some(at) = placed(v, kind, sx, sz) {
                handmade::fossil(&mut b, &mut rng, at);
            }
        }
        Kind::Mansion => {
            if let Some(at) = placed(v, kind, sx, sz) {
                handmade::mansion(&mut b, &mut rng, at);
            }
        }
        Kind::Monument => {
            if placed(v, kind, sx, sz).is_some() {
                handmade::monument(&mut b, &mut rng, x, z);
            }
        }
        Kind::SwampHut => {
            if placed(v, kind, sx, sz).is_some() {
                handmade::swamp_hut(&mut b, &mut rng, x, z);
            }
        }
        Kind::BuriedTreasure => {
            if let Some((tx, _, tz)) = placed(v, kind, sx, sz) {
                handmade::buried_treasure(&mut b, tx, tz);
            }
        }
        Kind::DesertWell => {
            if placed(v, kind, sx, sz).is_some() {
                handmade::desert_well(&mut b, x, z);
            }
        }
        Kind::Dungeon => {
            if let Some((dx, dy, dz)) = placed(v, kind, sx, sz) {
                handmade::dungeon(&mut b, &mut rng, dx, dy, dz);
            }
        }
    }
    outpost_spawns(&mut b, kind, x, z);
    b.finish()
}

/// Les pillards naissent autour de leur avant-poste (sur le sol, à moins de 20 blocs).
fn outpost_spawns(b: &mut Builder, kind: Kind, x: i32, z: i32) {
    if kind != Kind::PillagerOutpost || b.blocks.is_empty() {
        return;
    }
    for i in 0..12 {
        let angle = i as f64 * std::f64::consts::TAU / 12.0;
        let r = if i % 2 == 0 { 9.0 } else { 16.0 };
        let (px, pz) = (
            x + (angle.cos() * r).round() as i32,
            z + (angle.sin() * r).round() as i32,
        );
        let top = b.top(px, pz);
        b.spawns.push(((px, top + 1, pz), "minecraft:pillager"));
    }
}

/// Habitants des structures posés dans ce chunk (le serveur les fait apparaître quand un
/// joueur découvre le chunk).
pub fn mobs(
    v: &Vanilla,
    p: &Palette,
    cache: &PlanCache,
    cx: i32,
    cz: i32,
) -> Vec<((i32, i32, i32), &'static str)> {
    near(v, p, cache, cx, cz)
        .iter()
        .flat_map(|plan| plan.mobs_in(cx, cz).to_vec())
        .collect()
}

/// Un endroit où faire naître une créature propre à une structure proche de (x, z) — gardien
/// d'un monument, sorcière d'une cabane, pillard d'un avant-poste — et laquelle (`pick`
/// choisit l'endroit). Seulement dans les structures déjà calculées : rien n'est bâti pour
/// répondre.
pub fn spawn_near(
    cache: &PlanCache,
    x: i32,
    z: i32,
    pick: u32,
) -> Option<((i32, i32, i32), &'static str)> {
    let plans = cache.plans.lock().ok()?;
    let close: Vec<((i32, i32, i32), &'static str)> = plans
        .0
        .values()
        .chain(plans.1.values())
        .flat_map(|p| p.spawns.iter())
        .filter(|(s, _)| (s.0 - x).abs() <= 48 && (s.2 - z).abs() <= 48)
        .copied()
        .collect();
    (!close.is_empty()).then(|| close[pick as usize % close.len()])
}

// --- Construction -----------------------------------------------------------------------

/// Directions, dans le sens des aiguilles d'une montre.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum D {
    N = 0,
    E = 1,
    S = 2,
    W = 3,
}

impl D {
    /// Direction d'après son numéro (0 nord, 1 est, 2 sud, 3 ouest).
    pub(crate) fn from(n: u8) -> D {
        [D::N, D::E, D::S, D::W][(n & 3) as usize]
    }
    /// Tourne de quarts de tour dans le sens des aiguilles d'une montre.
    pub(crate) fn turn(self, quarter: u8) -> D {
        D::from(self as u8 + quarter)
    }
    /// Pas d'un bloc dans cette direction, en (x, z).
    pub(crate) fn step(self) -> (i32, i32) {
        match self {
            D::N => (0, -1),
            D::E => (1, 0),
            D::S => (0, 1),
            D::W => (-1, 0),
        }
    }
    /// Nom utilisé par minecraft:cardinal_direction.
    pub(crate) fn name(self) -> &'static str {
        ["north", "east", "south", "west"][self as usize]
    }
    /// `weirdo_direction` d'un escalier qui monte vers cette direction
    pub(crate) fn stairs(self) -> u8 {
        match self {
            D::E => 0,
            D::W => 1,
            D::S => 2,
            D::N => 3,
        }
    }
    /// `minecraft:cardinal_direction` d'une porte dont l'extérieur est de ce côté (relevé
    /// sur les portes posées par un joueur : un quart de tour par rapport au regard)
    fn door(self) -> &'static str {
        match self {
            D::S => "east",
            D::N => "west",
            D::E => "north",
            D::W => "south",
        }
    }
    /// `facing_direction` (échelle, distributeur) tourné vers cette direction
    pub(crate) fn facing(self) -> u8 {
        match self {
            D::N => 2,
            D::S => 3,
            D::W => 4,
            D::E => 5,
        }
    }
}

/// Repère d'un bâtiment : origine et rotation. Dans le repère local, `x` va vers la droite
/// et `z` vers la façade (le « sud » local), où se trouve la porte.
#[derive(Clone, Copy)]
struct Frame {
    x: i32,
    y: i32,
    z: i32,
    rot: u8,
}

impl Frame {
    /// Position dans le monde d'un point du repère local.
    fn at(&self, lx: i32, ly: i32, lz: i32) -> (i32, i32, i32) {
        let (dx, dz) = match self.rot & 3 {
            0 => (lx, lz),
            1 => (-lz, lx),
            2 => (-lx, -lz),
            _ => (lz, -lx),
        };
        (self.x + dx, self.y + ly, self.z + dz)
    }
    /// Direction locale -> direction dans le monde.
    fn dir(&self, local: D) -> D {
        local.turn(self.rot)
    }
}

struct Builder<'a> {
    v: &'a Vanilla,
    p: &'a Palette,
    blocks: HashMap<(i32, i32, i32), u32>,
    chests: Vec<((i32, i32, i32), Loot)>,
    /// Colonnes où les arbres du terrain sont abattus, à partir d'une hauteur
    clear: Vec<(i32, i32, i32)>,
    /// Lits colorés
    beds: Vec<((i32, i32, i32), u8)>,
    /// Zones sans arbres
    no_trees: Vec<(i32, i32, i32, i32)>,
    tops: HashMap<(i32, i32), i32>,
    /// Pièces rigides déjà placées : le relief est compté adapté à leur base
    pads: Vec<super::vanilla::Pad>,
    /// Générateurs de monstres
    spawners: Vec<((i32, i32, i32), &'static str)>,
    /// Habitants posés une fois pour toutes, et endroits où naissent les créatures propres
    mobs: Vec<((i32, i32, i32), &'static str)>,
    spawns: Vec<((i32, i32, i32), &'static str)>,
}

impl<'a> Builder<'a> {
    /// Nouveau chantier vide.
    fn new(v: &'a Vanilla, p: &'a Palette) -> Builder<'a> {
        Builder {
            v,
            p,
            blocks: HashMap::new(),
            chests: Vec::new(),
            clear: Vec::new(),
            beds: Vec::new(),
            no_trees: Vec::new(),
            tops: HashMap::new(),
            pads: Vec::new(),
            spawners: Vec::new(),
            mobs: Vec::new(),
            spawns: Vec::new(),
        }
    }

    /// État d'un bloc d'après son nom ; erreur en test si le nom est absent de block_specs().
    fn id(&self, name: &str) -> u32 {
        match self.p.named.get(name) {
            Some(s) => *s,
            None => {
                debug_assert!(false, "bloc de structure non déclaré : {}", name);
                self.p.stone
            }
        }
    }

    /// Pose un état, si la hauteur est dans le monde.
    fn put(&mut self, (x, y, z): (i32, i32, i32), state: u32) {
        if (MIN_Y + 1..=MAX_Y).contains(&y) {
            self.blocks.insert((x, y, z), state);
        }
    }

    /// Pose un bloc par son nom.
    fn set(&mut self, pos: (i32, i32, i32), name: &str) {
        let s = self.id(name);
        self.put(pos, s);
    }

    /// Remplit une case d'eau.
    fn water(&mut self, pos: (i32, i32, i32)) {
        let w = self.p.water;
        self.put(pos, w);
    }

    /// Vide une case (l'air remplace le terrain).
    fn air(&mut self, pos: (i32, i32, i32)) {
        let a = self.p.air;
        self.put(pos, a);
    }

    /// Hauteur du sol (dernier bloc du relief) d'une colonne.
    fn top(&mut self, x: i32, z: i32) -> i32 {
        if let Some(t) = self.tops.get(&(x, z)) {
            return *t;
        }
        let t = self.v.column_top_with(x, z, &self.pads);
        self.tops.insert((x, z), t);
        t
    }

    /// Bloc qui couvre naturellement le sol de cette colonne : sable des plages et des
    /// déserts, pierre des côtes rocheuses, `default` (l'herbe) ailleurs.
    fn cover(&self, x: i32, z: i32, default: u32) -> u32 {
        match self.biome(x, z) {
            B::Desert | B::Beach | B::SnowyBeach | B::River | B::FrozenRiver => self.p.sand,
            B::StonyShore | B::StonyPeaks => self.p.stone,
            b if b.ocean() => self.p.sand,
            _ => default,
        }
    }

    /// Biome de surface (rapide : sans calculer la hauteur du sol).
    fn biome(&self, x: i32, z: i32) -> B {
        self.v.surface_biome_at(x, z)
    }

    /// Coffre tourné vers `front`, rempli à la première ouverture.
    fn chest(&mut self, pos: (i32, i32, i32), front: D, loot: Loot) {
        self.set(
            pos,
            &format!("chest[minecraft:cardinal_direction={}]", front.name()),
        );
        self.chests.push((pos, loot));
    }

    /// Termine le chantier : range les blocs par chunk.
    fn finish(self) -> Plan {
        // (barrières, vitres et escaliers se relient à leurs voisins à la fabrication du
        // chunk, terrain compris : voir `world::relink`)
        let mut plan = Plan::default();
        let bells: std::collections::HashSet<u32> = self
            .p
            .named
            .iter()
            .filter(|(n, _)| n.starts_with("bell[") || n.as_str() == "bell")
            .map(|(_, s)| *s)
            .collect();
        for ((x, y, z), s) in self.blocks {
            plan.blocks.entry((x >> 4, z >> 4)).or_default().push((
                (x & 15) as u8,
                y as i16,
                (z & 15) as u8,
                s,
            ));
            if bells.contains(&s) {
                plan.bells.entry((x >> 4, z >> 4)).or_default().push((
                    (x & 15) as u8,
                    y as i16,
                    (z & 15) as u8,
                ));
            }
        }
        plan.no_trees = self.no_trees;
        plan.pads = self.pads;
        for ((x, y, z), color) in self.beds {
            plan.beds.entry((x >> 4, z >> 4)).or_default().push((
                (x & 15) as u8,
                y as i16,
                (z & 15) as u8,
                color,
            ));
        }
        for (x, z, y) in self.clear {
            plan.clear.entry((x >> 4, z >> 4)).or_default().push((
                (x & 15) as u8,
                (z & 15) as u8,
                y as i16,
            ));
        }
        for ((x, y, z), loot) in self.chests {
            plan.chests.entry((x >> 4, z >> 4)).or_default().push((
                (x & 15) as u8,
                y as i16,
                (z & 15) as u8,
                loot,
            ));
        }
        for ((x, y, z), mob) in self.spawners {
            plan.spawners.entry((x >> 4, z >> 4)).or_default().push((
                (x & 15) as u8,
                y as i16,
                (z & 15) as u8,
                mob,
            ));
        }
        for (pos, mob) in self.mobs {
            plan.mobs
                .entry((pos.0 >> 4, pos.2 >> 4))
                .or_default()
                .push((pos, mob));
        }
        plan.spawns = self.spawns;
        plan
    }

    /// Socle sous un bâtiment : de la surface du terrain jusque sous le plancher.
    fn foundation(&mut self, pos: (i32, i32, i32), name: &str) {
        let (x, y, z) = pos;
        let ground = self.top(x, z);
        let s = self.id(name);
        for yy in (ground - 1).min(y - 1).max(MIN_Y + 1)..y {
            self.put((x, yy, z), s);
        }
    }
}

// --- Blocs employés ---------------------------------------------------------------------

const WOODS: [&str; 3] = ["oak", "spruce", "acacia"];
const STAIRS: [&str; 6] = [
    "oak",
    "spruce",
    "acacia",
    "stone",
    "sandstone",
    "mossy_cobblestone",
];
const DOORS: [&str; 3] = ["wooden_door", "spruce_door", "acacia_door"];
const PLAIN: [&str; 42] = [
    "oak_planks",
    "spruce_planks",
    "acacia_planks",
    "oak_log",
    "spruce_log",
    "acacia_log",
    "stripped_oak_log",
    "cobblestone",
    "mossy_cobblestone",
    "stone_bricks",
    "mossy_stone_bricks",
    "cracked_stone_bricks",
    "chiseled_stone_bricks",
    "sandstone",
    "cut_sandstone",
    "chiseled_sandstone",
    "smooth_sandstone",
    "orange_terracotta",
    "blue_terracotta",
    "white_terracotta",
    "glass",
    "crafting_table",
    "bookshelf",
    "smithing_table",
    "cartography_table",
    "fletching_table",
    "web",
    "grass_path",
    "dirt",
    "white_wool",
    "yellow_wool",
    "white_carpet",
    "oak_fence",
    "spruce_fence",
    "acacia_fence",
    "dark_oak_fence",
    "water",
    "lava",
    "stone",
    "tnt",
    "gravel",
    "coarse_dirt",
];

/// Tous les états de blocs que les structures emploient, sous la forme acceptée par la
/// palette (`nom[propriété=valeur,…]`).
pub fn block_specs() -> Vec<String> {
    let mut out: Vec<String> = PLAIN.iter().map(|s| s.to_string()).collect();
    out.extend(handmade::block_specs());
    // Portails en ruine (plans officiels)
    out.extend(
        ["obsidian", "crying_obsidian", "netherrack", "magma"]
            .iter()
            .map(|s| s.to_string()),
    );
    for m in STAIRS {
        for d in [D::N, D::E, D::S, D::W] {
            for up in 0..2 {
                out.push(format!(
                    "{}_stairs[weirdo_direction={},upside_down_bit={}]",
                    m,
                    d.stairs(),
                    up
                ));
            }
        }
    }
    for door in DOORS {
        for d in [D::N, D::E, D::S, D::W] {
            for upper in 0..2 {
                out.push(format!(
                    "{}[minecraft:cardinal_direction={},upper_block_bit={}]",
                    door,
                    d.door(),
                    upper
                ));
            }
        }
    }
    for d in [D::N, D::E, D::S, D::W] {
        out.push(format!("chest[minecraft:cardinal_direction={}]", d.name()));
        out.push(format!(
            "furnace[minecraft:cardinal_direction={}]",
            d.name()
        ));
        out.push(format!("ladder[facing_direction={}]", d.facing()));
        out.push(format!("dispenser[facing_direction={}]", d.facing()));
    }
    for d in [D::N, D::E, D::S, D::W] {
        for eye in 0..2 {
            out.push(format!(
                "end_portal_frame[minecraft:cardinal_direction={},end_portal_eye_bit={}]",
                d.name(),
                eye
            ));
        }
        out.push(format!(
            "stone_brick_stairs[weirdo_direction={},upside_down_bit=0]",
            d.stairs()
        ));
    }
    out.extend(
        ["iron_bars", "mob_spawner", "bookshelf", "web", "lava"]
            .iter()
            .map(|s| s.to_string()),
    );
    for d in [D::N, D::E, D::S, D::W] {
        out.push(format!("vault[minecraft:cardinal_direction={}]", d.name()));
        out.push(format!(
            "deepslate_brick_stairs[weirdo_direction={},upside_down_bit=0]",
            d.stairs()
        ));
    }
    for d in [D::N, D::E, D::S, D::W] {
        for block in [
            "blast_furnace",
            "smoker",
            "lectern",
            "stonecutter_block",
            "anvil",
        ] {
            out.push(format!(
                "{}[minecraft:cardinal_direction={}]",
                block,
                d.name()
            ));
        }
        out.push(format!("loom[direction={}]", legacy(d)));
        out.push(format!(
            "grindstone[attachment=standing,direction={}]",
            legacy(d)
        ));
        for attachment in ["standing", "hanging", "side", "multiple"] {
            out.push(format!(
                "bell[attachment={},direction={}]",
                attachment,
                legacy(d)
            ));
        }
        for head in 0..2 {
            out.push(format!(
                "bed[direction={},head_piece_bit={}]",
                legacy(d),
                head
            ));
        }
    }
    for log in [
        "stripped_oak_log",
        "stripped_acacia_log",
        "stripped_spruce_log",
    ] {
        for axis in ["x", "z"] {
            out.push(format!("{}[pillar_axis={}]", log, axis));
        }
    }
    for count in 0..4 {
        out.push(format!("candle[candles={},lit=0]", count));
    }
    for w in WOODS {
        for axis in ["x", "z"] {
            out.push(format!("{}_log[pillar_axis={}]", w, axis));
        }
        out.push(format!("{}_slab[minecraft:vertical_half=bottom]", w));
        out.push(format!("{}_slab[minecraft:vertical_half=top]", w));
    }
    for conn in [
        "minecraft:connection_east=1,minecraft:connection_west=1",
        "minecraft:connection_north=1,minecraft:connection_south=1",
    ] {
        out.push(format!("glass_pane[{}]", conn));
    }
    out.extend(
        [
            "torch[torch_facing_direction=top]",
            "lantern[hanging=0]",
            "lantern[hanging=1]",
            "rail[rail_direction=0]",
            "rail[rail_direction=1]",
            "farmland[moisturized_amount=7]",
            "wheat[growth=7]",
            "wheat[growth=4]",
            "carrots[growth=7]",
            "potatoes[growth=7]",
            "beetroot[growth=7]",
            "hay_block[pillar_axis=y]",
            "hay_block[pillar_axis=x]",
            "snow_layer[height=0]",
            "cobblestone_wall[wall_post_bit=1]",
            "cobblestone_slab[minecraft:vertical_half=bottom]",
            "stone_brick_slab[minecraft:vertical_half=bottom]",
            "sandstone_slab[minecraft:vertical_half=bottom]",
            "stone_pressure_plate",
            "cauldron[cauldron_liquid=water,fill_level=6]",
            "composter",
            "barrel[facing_direction=1]",
            "bell[attachment=standing]",
            "vine[vine_direction_bits=1]",
            "vine[vine_direction_bits=2]",
            "vine[vine_direction_bits=4]",
            "vine[vine_direction_bits=8]",
            "tripwire_hook[direction=0]",
            "lever[lever_direction=north]",
            "campfire[extinguished=0]",
            "flower_pot",
            // Structures récentes
            "dark_oak_log",
            "dark_oak_planks",
            "birch_planks",
            "dark_oak_log[pillar_axis=x]",
            "dark_oak_slab[minecraft:vertical_half=bottom]",
            "carved_pumpkin[minecraft:cardinal_direction=south]",
            "mud_bricks",
            "packed_mud",
            "hardened_clay",
            "brown_terracotta",
            "red_terracotta",
            "yellow_terracotta",
            "light_gray_terracotta",
            "light_blue_terracotta",
            "cyan_terracotta",
            "purple_terracotta",
            "suspicious_gravel",
            "tuff_bricks",
            "chiseled_tuff",
            "chiseled_tuff_bricks",
            "polished_tuff",
            "waxed_cut_copper",
            "waxed_copper",
            "waxed_copper_grate",
            "waxed_copper_bulb[lit=1]",
            "chiseled_copper",
            "trial_spawner",
            "decorated_pot",
            "reinforced_deepslate",
            "deepslate_bricks",
            "cracked_deepslate_bricks",
            "deepslate_tiles",
            "cracked_deepslate_tiles",
            "polished_deepslate",
            "chiseled_deepslate",
            "cobbled_deepslate",
            "deepslate_brick_wall[wall_post_bit=1]",
            "deepslate_tile_slab[minecraft:vertical_half=bottom]",
            "soul_lantern[hanging=0]",
            "soul_lantern[hanging=1]",
            "sculk",
            "sculk_sensor",
            "sculk_shrieker[can_summon=1]",
            "sculk_catalyst",
            "gray_wool",
            "light_blue_wool",
            // Villages actuels
            "grass_block",
            "poppy",
            "dandelion",
            "stripped_oak_log",
            "stripped_acacia_log",
            "stripped_spruce_log",
            "snow",
            "packed_ice",
            "blue_ice",
            "lime_terracotta",
            "light_gray_wool",
            "cactus",
            "brewing_stand",
            "red_carpet",
            "yellow_carpet",
            "pumpkin[minecraft:cardinal_direction=south]",
            "sweet_berry_bush[growth=3]",
            "spruce_slab[minecraft:vertical_half=bottom]",
            "acacia_slab[minecraft:vertical_half=bottom]",
            "suspicious_sand",
            "sand",
        ]
        .iter()
        .map(|s| s.to_string()),
    );
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plugin_loot_tables_have_names_and_roll() {
        let t = plugin_loot::Table {
            rolls: (2, 2),
            entries: vec![plugin_loot::Entry {
                item: "minecraft:diamond".into(),
                min: 1,
                max: 3,
                weight: 1,
                meta: 0,
            }],
        };
        assert!(plugin_loot::register("Essai:Tresor", t));
        let l = Loot::from_name("essai:tresor").expect("table de plugin");
        assert_eq!(l.name(), "essai:tresor");
        assert_eq!(Loot::from_name("essai:tresor"), Some(l));
        let got = plugin_loot::roll(&plugin_loot::get("essai:tresor").unwrap(), 1, (0, 0, 0));
        assert_eq!(got.len(), 2);
        assert!(got
            .iter()
            .all(|g| g.1 == "minecraft:diamond" && (1..=3).contains(&g.2)));
        assert!(loot(l, 1, (0, 0, 0)).is_empty());
        assert_eq!(Loot::from_name("minecraft:nothing"), None);
        plugin_loot::remove("essai:tresor");
        assert!(plugin_loot::get("essai:tresor").is_none());
    }

    #[test]
    fn frames_rotate_like_directions() {
        for rot in 0..4u8 {
            let f = Frame {
                x: 0,
                y: 0,
                z: 0,
                rot,
            };
            let (x, _, z) = f.at(0, 0, 1);
            assert_eq!((x, z), f.dir(D::S).step(), "rotation {}", rot);
            let (x, _, z) = f.at(1, 0, 0);
            assert_eq!((x, z), f.dir(D::E).step(), "rotation {}", rot);
        }
    }

    #[test]
    fn loot_is_stable_and_fits_a_chest() {
        let a = loot(Loot::DesertPyramid, 42, (10, 20, 30));
        assert_eq!(a, loot(Loot::DesertPyramid, 42, (10, 20, 30)));
        assert!(!a.is_empty() && a.len() <= 27);
        let mut slots: Vec<usize> = a.iter().map(|i| i.0).collect();
        slots.dedup();
        assert!(slots.iter().all(|s| *s < 27));
    }

    #[test]
    fn strongholds_sit_in_rings_around_the_centre() {
        let list = stronghold_chunks(12345);
        assert_eq!(list.len(), 128);
        assert_eq!(list, stronghold_chunks(12345));
        assert_ne!(list, stronghold_chunks(54321));
        // Les trois premiers entre 1 280 et 2 816 blocs du centre, les suivants plus loin
        for (i, (x, z)) in list.iter().enumerate() {
            let d = ((x * x + z * z) as f64).sqrt() * 16.0;
            if i < 3 {
                assert!((1280.0..=2816.0).contains(&d), "fort {} à {} blocs", i, d);
            } else {
                assert!(d > 1280.0 + 1024.0, "fort {} à {} blocs", i, d);
            }
        }
    }

    /// Un fort : les douze cadres de son portail autour d'un bassin de lave, trois coffres,
    /// un générateur de poissons d'argent ; /locate le trouve.
    #[test]
    fn a_stronghold_has_its_portal_room() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("data");
        let Ok(data) = crate::data::GameData::load(&dir) else {
            return;
        };
        let p = Palette::new(&|n| data.state_from_spec(n));
        let v = Vanilla::new(12345);
        let (sx, sz) = stronghold_chunks(12345)[0];
        let plan = build(&v, &p, (Kind::Stronghold, sx, sz));
        let ring = placed(&v, Kind::Stronghold, sx, sz).unwrap();
        let mut blocks: HashMap<(i32, i32, i32), u32> = HashMap::new();
        for ((cx, cz), list) in &plan.blocks {
            assert!((cx - sx).abs() <= STRONGHOLD_REACH && (cz - sz).abs() <= STRONGHOLD_REACH);
            for (x, y, z, st) in list {
                blocks.insert((cx * 16 + *x as i32, *y as i32, cz * 16 + *z as i32), *st);
            }
        }
        let name = |pos: (i32, i32, i32)| {
            blocks
                .get(&pos)
                .and_then(|s| data.block_name(*s))
                .unwrap_or("")
                .to_string()
        };
        let frames = (-2..=2)
            .flat_map(|dx| (-2..=2).map(move |dz| (dx, dz)))
            .filter(|(dx, dz)| {
                name((ring.0 + dx, ring.1, ring.2 + dz)) == "minecraft:end_portal_frame"
            })
            .count();
        assert_eq!(frames, 12);
        for dx in -1..=1 {
            for dz in -1..=1 {
                assert_eq!(
                    name((ring.0 + dx, ring.1 - 1, ring.2 + dz)),
                    "minecraft:lava"
                );
                assert_eq!(name((ring.0 + dx, ring.1, ring.2 + dz)), "minecraft:air");
            }
        }
        let loots: Vec<Loot> = plan.chests.values().flatten().map(|c| c.3).collect();
        for want in [
            Loot::StrongholdCorridor,
            Loot::StrongholdCrossing,
            Loot::StrongholdLibrary,
        ] {
            assert!(loots.contains(&want), "{:?}", want);
        }
        let spawners: Vec<_> = plan.spawners.values().flatten().collect();
        assert_eq!(spawners.len(), 1);
        assert_eq!(spawners[0].3, "minecraft:silverfish");
        // Sous terre
        assert!(ring.1 < v.surface(ring.0, ring.2).0);
        // /locate le trouve, depuis le centre du monde
        let near = locate(&v, Target::Stronghold, 0, 0).unwrap();
        let best = stronghold_chunks(12345)
            .iter()
            .take(3)
            .map(|&(x, z)| placed(&v, Kind::Stronghold, x, z).unwrap())
            .min_by_key(|p| (p.0 as i64).pow(2) + (p.2 as i64).pow(2))
            .unwrap();
        assert_eq!(near, best);
        assert_eq!(
            Target::parse("minecraft:stronghold"),
            Some(Target::Stronghold)
        );
    }

    /// Sur la graine 12345 : un village, une pyramide, un temple et une mine connus se
    /// génèrent avec leurs coffres, et le monde retrouve ces coffres à leur place.
    #[test]
    fn known_structures_are_built_with_their_chests() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("data");
        let Ok(data) = crate::data::GameData::load(&dir) else {
            return;
        };
        let p = Palette::new(&|n| data.state_from_spec(n));
        let v = Vanilla::new(12345);
        let count = |plan: &Plan| plan.chests.values().map(|c| c.len()).sum::<usize>();
        let village = build(&v, &p, (Kind::Village, 46, -17));
        assert!(
            village.blocks.values().map(|b| b.len()).sum::<usize>() > 3000,
            "village trop petit"
        );
        assert!(count(&village) >= 1);
        let pyramid = build(&v, &p, (Kind::DesertPyramid, 71, -31));
        assert_eq!(count(&pyramid), 4);
        assert_eq!(count(&build(&v, &p, (Kind::JungleTemple, -120, 151))), 2);
        assert!(!build(&v, &p, (Kind::Mineshaft, 0, 10)).is_empty());
        // Hors désert, pas de pyramide
        assert!(build(&v, &p, (Kind::DesertPyramid, 46, -17)).is_empty());
        // Le monde retrouve un coffre de la pyramide ; remplacé par un joueur, il n'en est plus un
        let ((cx, cz), list) = pyramid.chests.iter().next().unwrap();
        let (x, y, z, _) = list[0];
        let pos = (cx * 16 + x as i32, y as i32, cz * 16 + z as i32);
        let mut world =
            super::super::World::with_generator(super::super::generator::Generator::new(
                super::super::generator::Kind::Vanilla,
                12345,
                Palette::new(&|n| data.state_from_spec(n)),
            ));
        assert_eq!(world.structure_chest(pos), Some(Loot::DesertPyramid));
        assert!(data
            .block_name(world.get(pos.0, pos.1, pos.2))
            .unwrap()
            .ends_with("chest"));
        let air = world.air;
        world.set(pos.0, pos.1, pos.2, air);
        assert_eq!(world.structure_chest(pos), None);
    }

    /// `/locate` retrouve les structures connues de la graine 12345 (celles que génère
    /// `build`), et un biome.
    #[test]
    fn locate_finds_generated_structures() {
        let v = Vanilla::new(12345);
        let p = Palette::new(&|_| None);
        for what in [
            Target::Village,
            Target::DesertPyramid,
            Target::JungleTemple,
            Target::Mineshaft,
        ] {
            let (x, _, z) =
                locate(&v, what, 0, 0).unwrap_or_else(|| panic!("{:?} introuvable", what));
            let kind = match what {
                Target::Village => Kind::Village,
                Target::DesertPyramid => Kind::DesertPyramid,
                Target::JungleTemple => Kind::JungleTemple,
                _ => Kind::Mineshaft,
            };
            assert!(
                !build(&v, &p, (kind, (x - 8) >> 4, (z - 8) >> 4)).is_empty(),
                "{:?} indiquée en {} {} mais absente",
                what,
                x,
                z
            );
        }
        let (x, _, z) = locate_biome(&v, B::Desert, 0, 0).expect("pas de désert");
        assert_eq!(v.surface_biome_at(x, z), B::Desert);
        assert_eq!(Target::parse("minecraft:village"), Some(Target::Village));
        assert_eq!(Target::parse("temple"), Some(Target::Temple));
    }

    /// Les structures récentes : trouvées par `/locate`, construites avec ce qui les
    /// caractérise (générateurs et coffres-forts, cadre de deepslate renforcé, gravier
    /// suspect, coffre au sommet de la tour).
    #[test]
    fn recent_structures_are_found_and_built() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("data");
        let Ok(data) = crate::data::GameData::load(&dir) else {
            return;
        };
        let p = Palette::new(&|n| data.state_from_spec(n));
        let v = Vanilla::new(12345);
        for (what, kind, signature, chests) in [
            (
                Target::PillagerOutpost,
                Kind::PillagerOutpost,
                "dark_oak_fence",
                1,
            ),
            (Target::TrailRuins, Kind::TrailRuins, "suspicious_gravel", 0),
            (Target::TrialChambers, Kind::TrialChambers, "vault", 3),
            (
                Target::AncientCity,
                Kind::AncientCity,
                "reinforced_deepslate",
                2,
            ),
        ] {
            let started = std::time::Instant::now();
            let (x, y, z) =
                locate(&v, what, 0, 0).unwrap_or_else(|| panic!("{:?} introuvable", what));
            let found_in = started.elapsed();
            let plan = build(&v, &p, (kind, (x - 8) >> 4, (z - 8) >> 4));
            let names: Vec<&str> = plan
                .blocks
                .values()
                .flatten()
                .filter_map(|b| data.block_name(b.3))
                .collect();
            let has = |n: &str| {
                names
                    .iter()
                    .any(|b| b.trim_start_matches("minecraft:") == n)
            };
            let count = plan.chests.values().map(|c| c.len()).sum::<usize>();
            eprintln!(
                "{:?} en {} {} {} ({} blocs, {} coffres, trouvé en {:?})",
                what,
                x,
                y,
                z,
                names.len(),
                count,
                found_in
            );
            assert!(has(signature), "{:?} sans {}", what, signature);
            if what == Target::TrialChambers {
                // Le monde lui-même contient la structure : générateur au centre du hall
                let world =
                    super::super::World::with_generator(super::super::generator::Generator::new(
                        super::super::generator::Kind::Vanilla,
                        12345,
                        Palette::new(&|n| data.state_from_spec(n)),
                    ));
                assert_eq!(
                    data.block_name(world.get(x, y + 2, z)),
                    Some("minecraft:trial_spawner")
                );
            }
            assert!(count >= chests, "{:?} : {} coffres", what, count);
        }
    }

    /// Avec les plans officiels (s'ils sont présents) : chaque structure est assemblée de
    /// plusieurs pièces, avec ses blocs typiques et ses coffres.
    #[test]
    fn official_plans_are_assembled() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("data");
        let Ok(data) = crate::data::GameData::load(&dir) else {
            return;
        };
        let path =
            std::env::var("BASALT_STRUCTURES").unwrap_or_else(|_| "/tmp/vs/structures".into());
        let Ok(t) = Templates::load(std::path::Path::new(&path), &|n| data.state_from_spec(n))
        else {
            eprintln!("plans absents : test ignoré");
            return;
        };
        let p =
            Palette::new(&|n| data.state_from_spec(n)).with_templates(Some(std::sync::Arc::new(t)));
        let v = Vanilla::new(12345);
        for (what, kind, signature, chests) in [
            (Target::Village, Kind::Village, "bell", 1),
            (
                Target::PillagerOutpost,
                Kind::PillagerOutpost,
                "dark_oak_fence",
                1,
            ),
            (Target::TrailRuins, Kind::TrailRuins, "suspicious_gravel", 0),
            (Target::AncientCity, Kind::AncientCity, "sculk_shrieker", 2),
            (Target::Shipwreck, Kind::Shipwreck, "chest", 1),
            (Target::OceanRuin, Kind::OceanRuin, "chest", 1),
            (Target::Igloo, Kind::Igloo, "snow", 0),
            (Target::RuinedPortal, Kind::RuinedPortal, "netherrack", 0),
            (Target::Mansion, Kind::Mansion, "dark_oak_planks", 3),
        ] {
            // Le monde sait qu'il a les plans (sinon `locate` ignore ces structures)
            near(&v, &p, &v.structures, 0, 0);
            let (x, _, z) =
                locate(&v, what, 0, 0).unwrap_or_else(|| panic!("{:?} introuvable", what));
            let plan = build(&v, &p, (kind, (x - 8) >> 4, (z - 8) >> 4));
            let names: Vec<&str> = plan
                .blocks
                .values()
                .flatten()
                .filter_map(|b| data.block_name(b.3))
                .collect();
            let has = |n: &str| {
                names
                    .iter()
                    .any(|b| b.trim_start_matches("minecraft:") == n)
            };
            let count = plan.chests.values().map(|c| c.len()).sum::<usize>();
            eprintln!("{:?} : {} blocs, {} coffres", what, names.len(), count);
            assert!(has(signature), "{:?} sans {}", what, signature);
            assert!(count >= chests, "{:?} : {} coffres", what, count);
            // Plus de jigsaw ni de bloc de structure dans le monde
            assert!(!has("jigsaw") && !has("structure_block"));
        }
        // Un fossile, dans le premier chunk de désert ou de marais qui en a un
        let fossil = (0..4000)
            .map(|i| (i % 64 - 32, i / 64 - 32))
            .find_map(|(cx, cz)| {
                (mix(v.seed(), cx as i64, cz as i64, 77_002).is_multiple_of(64)
                    && placed(&v, Kind::Fossil, cx, cz).is_some())
                .then(|| build(&v, &p, (Kind::Fossil, cx, cz)))
            });
        if let Some(plan) = fossil {
            assert!(
                plan.blocks
                    .values()
                    .flatten()
                    .any(|b| data.block_name(b.3) == Some("minecraft:bone_block")),
                "fossile sans os"
            );
        }
        // Le monde généré contient bien le village, sans erreur
        let (x, y, z) = locate(&v, Target::Village, 0, 0).unwrap();
        let world = super::super::World::with_generator(super::super::generator::Generator::new(
            super::super::generator::Kind::Vanilla,
            12345,
            p.clone(),
        ));
        assert_ne!(world.get(x, y - 1, z), p.air);
        // Les lits gardent leur couleur : envoyée avec le chunk
        let plan = build(&v, &p, (Kind::Village, (x - 8) >> 4, (z - 8) >> 4));
        let (&(cx, cz), beds) = plan
            .beds
            .iter()
            .find(|(_, b)| !b.is_empty())
            .expect("des lits");
        assert!(
            plan.beds.values().flatten().any(|b| b.3 != 14),
            "pas que des lits rouges"
        );
        let (bx, by, bz, _) = beds[0];
        world.get(cx * 16 + bx as i32, by as i32, cz * 16 + bz as i32);
        let (_, payload) = world.chunk_payload(cx, cz);
        assert!(
            payload.windows(3).any(|w| w == b"Bed"),
            "couleur des lits absente du chunk"
        );
        // Épave : ses escaliers et dalles gardent l'eau de la mer
        let (x, _, z) = locate(&v, Target::Shipwreck, 0, 0).unwrap();
        let plan = build(&v, &p, (Kind::Shipwreck, (x - 8) >> 4, (z - 8) >> 4));
        let wet = plan
            .blocks
            .iter()
            .flat_map(|((cx, cz), list)| {
                list.iter()
                    .map(move |b| (cx * 16 + b.0 as i32, b.1 as i32, cz * 16 + b.2 as i32))
            })
            .filter(|&(x, y, z)| {
                world.get(x, y, z);
                world.is_wet(x, y, z)
            });
        assert!(wet.count() > 10, "épave sans eau dans ses blocs");
    }

    /// Tout le butin des structures existe dans le jeu.
    #[test]
    fn loot_items_exist() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("data");
        let Ok(data) = crate::data::GameData::load(&dir) else {
            return;
        };
        for kind in [
            Loot::Village,
            Loot::DesertPyramid,
            Loot::JungleTemple,
            Loot::Mineshaft,
            Loot::PillagerOutpost,
            Loot::AncientCity,
            Loot::TrialCorridor,
            Loot::TrialSupply,
            Loot::ShipwreckSupply,
            Loot::ShipwreckTreasure,
            Loot::ShipwreckMap,
            Loot::OceanRuin,
            Loot::Igloo,
            Loot::RuinedPortal,
            Loot::WoodlandMansion,
            Loot::NetherFortress,
            Loot::BastionOther,
            Loot::BastionBridge,
            Loot::BastionHoglinStable,
            Loot::BastionTreasure,
            Loot::BuriedTreasure,
            Loot::Dungeon,
            Loot::StrongholdCorridor,
            Loot::StrongholdCrossing,
            Loot::StrongholdLibrary,
            Loot::EndCity,
        ] {
            for (name, ..) in table(kind).0 {
                assert!(
                    data.item(&format!("minecraft:{}", name)).is_some()
                        || data.item(name).is_some(),
                    "objet inconnu : {}",
                    name
                );
            }
        }
    }

    /// Palette de test, avec les plans officiels si `OFFICIAL` est défini (et les plans
    /// présents, voir `templates`).
    fn test_palette(data: &crate::data::GameData) -> Palette {
        let p = Palette::new(&|n| data.state_from_spec(n));
        if std::env::var("OFFICIAL").is_err() {
            return p;
        }
        let path =
            std::env::var("BASALT_STRUCTURES").unwrap_or_else(|_| "/tmp/vs/structures".into());
        let t = Templates::load(std::path::Path::new(&path), &|n| data.state_from_spec(n))
            .ok()
            .map(std::sync::Arc::new);
        p.with_templates(t)
    }

    /// Vue de dessus du monde généré autour d'un village de taïga (arbres compris), dans
    /// /tmp/world-village.txt (x z y nom). `OFFICIAL=1 cargo test world_around_village -- --ignored`
    #[test]
    #[ignore]
    fn world_around_village() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("data");
        let data = crate::data::GameData::load(&dir).unwrap();
        let p = test_palette(&data);
        let v = Vanilla::new(12345);
        let mut found = None;
        'search: for r in 0..40i32 {
            for (dx, dz) in ring(r) {
                let (sx, sz) = grid_start(v.seed(), dx, dz, 34, 8, 10_387_312);
                if matches!(
                    v.surface_biome_at(sx * 16 + 8, sz * 16 + 8),
                    B::Taiga | B::SnowyTaiga
                ) && placed(&v, Kind::Village, sx, sz).is_some()
                {
                    found = Some((sx * 16 + 8, sz * 16 + 8));
                    break 'search;
                }
            }
        }
        let (x, z) = found.unwrap();
        eprintln!("village de taïga en {} {}", x, z);
        let mut out = String::new();
        for cx in (x >> 4) - 5..=(x >> 4) + 5 {
            for cz in (z >> 4) - 5..=(z >> 4) + 5 {
                let col = v.generate(&p, cx, cz);
                for lx in 0..16 {
                    for lz in 0..16 {
                        let mut y = MAX_Y;
                        while y > MIN_Y && col.get(lx, y, lz) == p.air {
                            y -= 1;
                        }
                        let n = data
                            .block_name(col.get(lx, y, lz))
                            .unwrap_or("?")
                            .trim_start_matches("minecraft:");
                        out.push_str(&format!(
                            "{} {} {} {}\n",
                            cx * 16 + lx as i32,
                            y,
                            cz * 16 + lz as i32,
                            n
                        ));
                    }
                }
            }
        }
        std::fs::write("/tmp/world-village.txt", out).unwrap();
    }

    /// Écrit les blocs d'une structure récente dans /tmp/plan-<sorte>.txt (x y z nom), pour
    /// les dessiner. `cargo test plan_files -- --ignored`
    #[test]
    #[ignore]
    fn plan_files() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("data");
        let data = crate::data::GameData::load(&dir).unwrap();
        let p = test_palette(&data);
        let v = Vanilla::new(12345);
        for (what, kind, label) in [
            (Target::PillagerOutpost, Kind::PillagerOutpost, "outpost"),
            (Target::TrailRuins, Kind::TrailRuins, "trail"),
            (Target::TrialChambers, Kind::TrialChambers, "trial"),
            (Target::AncientCity, Kind::AncientCity, "city"),
            (Target::Shipwreck, Kind::Shipwreck, "shipwreck"),
            (Target::OceanRuin, Kind::OceanRuin, "oceanruin"),
            (Target::Igloo, Kind::Igloo, "igloo"),
            (Target::RuinedPortal, Kind::RuinedPortal, "portal"),
            (Target::Mansion, Kind::Mansion, "mansion"),
        ] {
            near(&v, &p, &v.structures, 0, 0);
            let (x, _, z) = locate(&v, what, 0, 0).unwrap();
            let started = std::time::Instant::now();
            let plan = build(&v, &p, (kind, (x - 8) >> 4, (z - 8) >> 4));
            eprintln!(
                "{} : {} blocs en {:?}",
                label,
                plan.blocks.values().map(|b| b.len()).sum::<usize>(),
                started.elapsed()
            );
            let mut out = String::new();
            for ((cx, cz), list) in &plan.blocks {
                for (bx, y, bz, s) in list {
                    let n = data
                        .block_name(*s)
                        .unwrap_or("?")
                        .trim_start_matches("minecraft:");
                    out.push_str(&format!(
                        "{} {} {} {}\n",
                        cx * 16 + *bx as i32,
                        y,
                        cz * 16 + *bz as i32,
                        n
                    ));
                }
            }
            std::fs::write(format!("/tmp/plan-{}.txt", label), out).unwrap();
        }
    }

    /// Écrit un village de chaque biome (et une pyramide) dans /tmp/village-<biome>.txt.
    /// `cargo test village_files -- --ignored`
    #[test]
    #[ignore]
    fn village_files() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("data");
        let data = crate::data::GameData::load(&dir).unwrap();
        let p = test_palette(&data);
        let v = Vanilla::new(
            std::env::var("SEED")
                .ok()
                .and_then(|s| s.parse().ok())
                .unwrap_or(12345),
        );
        let mut done: Vec<String> = Vec::new();
        let write = |plan: &Plan, label: &str| {
            let mut out = String::new();
            for ((cx, cz), list) in &plan.blocks {
                for (bx, y, bz, s) in list {
                    let n = data
                        .block_name(*s)
                        .unwrap_or("?")
                        .trim_start_matches("minecraft:");
                    out.push_str(&format!(
                        "{} {} {} {}\n",
                        cx * 16 + *bx as i32,
                        y,
                        cz * 16 + *bz as i32,
                        n
                    ));
                }
            }
            std::fs::write(format!("/tmp/village-{}.txt", label), out).unwrap();
        };
        'search: for r in 0..60i32 {
            for (dx, dz) in ring(r) {
                let (sx, sz) = grid_start(v.seed(), dx, dz, 34, 8, 10_387_312);
                let biome = v.surface_biome_at(sx * 16 + 8, sz * 16 + 8);
                let Some(style) = Style::for_biome(biome) else {
                    continue;
                };
                let label = format!("{:?}", style.theme).to_lowercase();
                if done.contains(&label) {
                    continue;
                }
                let plan = build(&v, &p, (Kind::Village, sx, sz));
                if plan.blocks.values().map(|b| b.len()).sum::<usize>() < 3000 {
                    continue;
                }
                eprintln!("village {} en {} {}", label, sx * 16 + 8, sz * 16 + 8);
                write(&plan, &label);
                done.push(label);
                if done.len() == 5 {
                    break 'search;
                }
            }
        }
        let (x, _, z) = locate(&v, Target::DesertPyramid, 0, 0).unwrap();
        write(
            &build(&v, &p, (Kind::DesertPyramid, (x - 8) >> 4, (z - 8) >> 4)),
            "pyramid",
        );
    }

    /// Un village a sa cloche, et le plan sait où elle est (le golem de fer y apparaît).
    #[test]
    fn a_village_knows_its_bell() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("data");
        let data = crate::data::GameData::load(&dir).unwrap();
        let p = test_palette(&data);
        let v = Vanilla::new(4818530737973287857);
        let (x, _, z) = locate(&v, Target::Village, 8800, 3930).unwrap();
        let plan = build(&v, &p, (Kind::Village, (x - 8) >> 4, (z - 8) >> 4));
        let bells: usize = plan.bells.values().map(|b| b.len()).sum();
        assert_eq!(bells, 1, "une cloche par village");
        // Elle est bien parmi les blocs du plan, à la même place
        let (chunk, list) = plan.bells.iter().next().unwrap();
        let (bx, by, bz) = list[0];
        let state = plan
            .blocks_in(chunk.0, chunk.1)
            .iter()
            .find(|(x, y, z, _)| (*x, *y, *z) == (bx, by, bz))
            .map(|b| b.3)
            .unwrap();
        assert_eq!(data.block_name(state), Some("minecraft:bell"));
    }

    /// Cherche et dessine (vue de dessus) une structure de chaque sorte.
    #[test]
    #[ignore]
    fn dump_structures() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("data");
        let data = crate::data::GameData::load(&dir).unwrap();
        let p = Palette::new(&|n| data.state_from_spec(n));
        let seed: u64 = std::env::var("SEED")
            .ok()
            .and_then(|s| s.parse().ok())
            .unwrap_or(12345);
        let v = Vanilla::new(seed);
        for (kind, spacing, sep, salt) in [
            (Kind::Village, 34, 8, 10_387_312u64),
            (Kind::DesertPyramid, 32, 8, 14_357_617),
            (Kind::JungleTemple, 32, 8, 14_357_619),
            (Kind::Mineshaft, 1, 0, 0),
        ] {
            let mut found = None;
            'search: for r in 0..40i32 {
                for rx in -r..=r {
                    for rz in -r..=r {
                        if rx.abs() != r && rz.abs() != r {
                            continue;
                        }
                        let (sx, sz) = if kind == Kind::Mineshaft {
                            if mix(seed, rx as i64, rz as i64, 77_001) % 1000 >= 4 {
                                continue;
                            }
                            (rx, rz)
                        } else {
                            grid_start(seed, rx, rz, spacing, sep, salt)
                        };
                        let plan = build(&v, &p, (kind, sx, sz));
                        if !plan.is_empty() {
                            found = Some((sx, sz, plan));
                            break 'search;
                        }
                    }
                }
            }
            let Some((sx, sz, plan)) = found else {
                eprintln!("{:?} : aucune trouvée", kind);
                continue;
            };
            let count: usize = plan.blocks.values().map(|v| v.len()).sum();
            let chests: usize = plan.chests.values().map(|v| v.len()).sum();
            eprintln!(
                "{:?} en chunk {} {} (bloc {} {}) : {} blocs, {} coffres",
                kind,
                sx,
                sz,
                sx * 16 + 8,
                sz * 16 + 8,
                count,
                chests
            );
            let mut top: HashMap<(i32, i32), (i16, u32)> = HashMap::new();
            for ((cx, cz), list) in &plan.blocks {
                for (x, y, z, s) in list {
                    if *s == p.air {
                        continue;
                    }
                    let key = (cx * 16 + *x as i32, cz * 16 + *z as i32);
                    let e = top.entry(key).or_insert((*y, *s));
                    if *y > e.0 {
                        *e = (*y, *s);
                    }
                }
            }
            let (minx, maxx) = (
                top.keys().map(|k| k.0).min().unwrap(),
                top.keys().map(|k| k.0).max().unwrap(),
            );
            let (minz, maxz) = (
                top.keys().map(|k| k.1).min().unwrap(),
                top.keys().map(|k| k.1).max().unwrap(),
            );
            if kind == Kind::Mineshaft {
                let room = plan
                    .blocks
                    .get(&(sx, sz))
                    .and_then(|l| l.iter().find(|b| b.0 == 8 && b.2 == 8).map(|b| b.1));
                eprintln!(
                    "  étendue {}..{} x {}..{}, salle vers y = {:?}",
                    minx, maxx, minz, maxz, room
                );
                continue;
            }
            for z in minz..=maxz {
                let mut line = String::new();
                for x in minx..=maxx {
                    line.push(match top.get(&(x, z)) {
                        None => ' ',
                        Some((_, s)) => {
                            let n = data.block_names.get(s).map(|s| s.as_str()).unwrap_or("?");
                            if n.contains("path")
                                || n.contains("smooth_sandstone") && kind == Kind::Village
                            {
                                '='
                            } else if n.contains("stairs") || n.contains("slab") {
                                '^'
                            } else if n.contains("water") {
                                '~'
                            } else if n.contains("farmland")
                                || n.contains("wheat")
                                || n.contains("carrot")
                                || n.contains("potato")
                                || n.contains("beetroot")
                            {
                                ','
                            } else if n.contains("fence") || n.contains("torch") {
                                'i'
                            } else if n.contains("terracotta") {
                                'T'
                            } else if n.contains("chest") {
                                'C'
                            } else {
                                '#'
                            }
                        }
                    });
                }
                eprintln!("{}", line);
            }
        }
    }

    /// Coupes horizontales d'un bâtiment du village trouvé par `dump_structures`.
    #[test]
    #[ignore]
    fn dump_layers() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("data");
        let data = crate::data::GameData::load(&dir).unwrap();
        let p = Palette::new(&|n| data.state_from_spec(n));
        let v = Vanilla::new(12345);
        let plan = build(&v, &p, (Kind::Village, 46, -17));
        let mut all: HashMap<(i32, i32, i32), u32> = HashMap::new();
        for ((cx, cz), list) in &plan.blocks {
            for (x, y, z, s) in list {
                all.insert((cx * 16 + *x as i32, *y as i32, cz * 16 + *z as i32), *s);
            }
        }
        let (x0, z0): (i32, i32) = (
            std::env::var("LX")
                .ok()
                .and_then(|s| s.parse().ok())
                .unwrap_or(736),
            std::env::var("LZ")
                .ok()
                .and_then(|s| s.parse().ok())
                .unwrap_or(-272),
        );
        let ys: Vec<i32> = all
            .keys()
            .filter(|(x, _, z)| (*x - x0).abs() < 12 && (*z - z0).abs() < 12)
            .map(|k| k.1)
            .collect();
        let (ymin, ymax) = (*ys.iter().min().unwrap(), *ys.iter().max().unwrap());
        for y in ymin..=ymax {
            eprintln!("y = {}", y);
            for z in z0 - 11..=z0 + 11 {
                let mut line = String::new();
                for x in x0 - 11..=x0 + 11 {
                    line.push(match all.get(&(x, y, z)) {
                        None => ' ',
                        Some(s) if *s == p.air => '.',
                        Some(s) => {
                            let n = data
                                .block_names
                                .get(s)
                                .map(|s| s.as_str())
                                .unwrap_or("?")
                                .trim_start_matches("minecraft:");
                            match n {
                                _ if n.contains("door") => 'D',
                                _ if n.contains("stairs") => '^',
                                _ if n.contains("slab") => '-',
                                _ if n.contains("log") => 'L',
                                _ if n.contains("planks") => 'P',
                                _ if n.contains("glass") => 'G',
                                _ if n.contains("cobble") => 'c',
                                _ if n.contains("path") => '=',
                                _ if n.contains("water") => '~',
                                _ if n.contains("fence") => 'i',
                                _ if n.contains("chest") => 'C',
                                _ if n.contains("lantern") || n.contains("torch") => '*',
                                _ => n.chars().next().unwrap_or('?').to_ascii_uppercase(),
                            }
                        }
                    });
                }
                eprintln!("{}", line);
            }
        }
    }
}
