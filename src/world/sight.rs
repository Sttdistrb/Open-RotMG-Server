use super::*;
use std::sync::OnceLock;

/// Sight radius of line-of-sight worlds: a circle of 15 tiles around the player's tile. On 2012 minimaps the reveal
/// frontier keeps 15 tiles from the player in every direction, no farther along the diagonals:
/// https://www.youtube.com/watch?v=Igu8lFDRHg0&t=45 (2012-08-29, Tomb of the Ancients),
/// https://www.youtube.com/watch?v=czYguQ9HzTc&t=37 (2012-09-07, Ocean Trench).
pub(super) const LINE_OF_SIGHT_RADIUS: i32 = 15;
/// Tile radius of the other worlds' reveal.
pub(super) const VIEW_RADIUS: i32 = 20;

/// Worlds revealed by line of sight. Release 7.0 server data (early 2013) gives Ocean Trench and Tomb of the Ancients no
/// `<Visibility>` in `dungeons.xml` and the Manor `<Visibility>LineOfSight</Visibility>`. In 2012 a room ahead appears as
/// a cone through its doorway and a corridor only as far down as the player sees:
/// https://www.youtube.com/watch?v=Igu8lFDRHg0&t=45 (2012-08-29), https://www.youtube.com/watch?v=czYguQ9HzTc&t=6
/// (2012-09-07). The Manor's hall pillars cast shadows: https://www.youtube.com/watch?v=ECewmY2L-qw&t=5 (2012-09-04).
pub(super) const LINE_OF_SIGHT_WORLDS: &[&str] = &[
    "Ocean Trench",
    "Tomb of the Ancients",
    "Manor of the Immortals",
];

/// Worlds revealed by room sight, Release 7.0's `<Visibility>Path</Visibility>`. In Davy Jones's Locker a room behind a
/// closed gate stays black on the minimap until it opens: https://www.youtube.com/watch?v=2C8h5dswJmg&t=282
/// (2012-10-02), https://www.youtube.com/watch?v=3BJGr4JLXu0&t=103 (2012-08-13). In the Mad Lab the minimap stays black
/// north of Dr Terrible's room while its Lab Emergency Walls (BlocksSight) stand, though the Horrific Creation's room
/// lies in sight range: https://www.youtube.com/watch?v=C4sKt3Se0T0&t=40 (2012-09-27).
pub(super) const PATH_WORLDS: &[&str] = &[
    "Snake Pit",
    crate::dungeon::davy::NAME,
    crate::dungeon::lab::NAME,
];

/// How a world reveals terrain and actors to its players.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Visibility {
    /// Every tile within [`VIEW_RADIUS`].
    Full,
    /// Room sight: a flood from the player through tiles that do not block sight, within [`VIEW_RADIUS`].
    Path,
    /// Rays from the player's tile, stopped by tiles that block sight, within [`LINE_OF_SIGHT_RADIUS`].
    LineOfSight,
}

/// The tiles one player sees: a bitmap over the square window around the tile the sight was cast from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Sight {
    x0: i32,
    y0: i32,
    side: i32,
    bits: Vec<u64>,
    count: usize,
}

impl Sight {
    fn new(center: (i32, i32), radius: i32) -> Self {
        let side = 2 * radius + 1;
        Self {
            x0: center.0 - radius,
            y0: center.1 - radius,
            side,
            bits: vec![0; ((side * side) as usize).div_ceil(64)],
            count: 0,
        }
    }
    fn slot(&self, x: i32, y: i32) -> Option<usize> {
        let (dx, dy) = (x - self.x0, y - self.y0);
        ((0..self.side).contains(&dx) && (0..self.side).contains(&dy))
            .then(|| (dy * self.side + dx) as usize)
    }
    /// Adds a tile; false when it was already in sight.
    fn insert(&mut self, x: i32, y: i32) -> bool {
        let slot = self.slot(x, y).expect("sight tile outside its window");
        let (word, bit) = (slot / 64, 1u64 << (slot % 64));
        let fresh = self.bits[word] & bit == 0;
        self.bits[word] |= bit;
        self.count += usize::from(fresh);
        fresh
    }
    pub(super) fn contains(&self, &(x, y): &(i16, i16)) -> bool {
        self.slot(x.into(), y.into())
            .is_some_and(|slot| self.bits[slot / 64] & (1 << (slot % 64)) != 0)
    }
    pub(super) fn count(&self) -> usize {
        self.count
    }
}

/// The tile offsets a ray crosses after the centre, nearest first, ending at its target.
type Ray = Box<[(i8, i8)]>;

/// One ray per tile offset within [`LINE_OF_SIGHT_RADIUS`] (a disc of tile centres): one step per tile along the major
/// axis, the minor axis rounded half away from zero so the rays mirror exactly in every octant.
fn rays() -> &'static [Ray] {
    static RAYS: OnceLock<Vec<Ray>> = OnceLock::new();
    RAYS.get_or_init(|| {
        let r = LINE_OF_SIGHT_RADIUS;
        let round = |a: i32, b: i32| (2 * a + b * a.signum()) / (2 * b);
        (-r..=r)
            .flat_map(|y| (-r..=r).map(move |x| (x, y)))
            .filter(|&(x, y)| (x, y) != (0, 0) && x * x + y * y <= r * r)
            .map(|(x, y)| {
                let steps = x.abs().max(y.abs());
                (1..=steps)
                    .map(|i| (round(x * i, steps) as i8, round(y * i, steps) as i8))
                    .collect()
            })
            .collect()
    })
}

impl World {
    /// Void ground, tiles off the map and tiles holding a BlocksSight object (walls, closed doors, bookshelves).
    fn tile_blocks_sight(&self, x: i32, y: i32) -> bool {
        x < 0
            || y < 0
            || x >= self.map.width
            || y >= self.map.height
            || self.map.cells[(y * self.map.width + x) as usize].ground == 0xff
            || self
                .entities_at(Pos {
                    x: x as f32 + 0.5,
                    y: y as f32 + 0.5,
                })
                .any(|e| self.content.objects[&e.kind].blocks_sight)
    }

    pub(super) fn room_sight(&self, center: (i32, i32)) -> Sight {
        // Reveal the enclosing wall face, not unopened rooms: https://www.youtube.com/watch?v=gWLn80rNsxU&t=30
        let mut seen = Sight::new(center, VIEW_RADIUS);
        seen.insert(center.0, center.1);
        let mut queue = VecDeque::from([center]);
        while let Some((x, y)) = queue.pop_front() {
            for dy in -1..=1 {
                for dx in -1..=1 {
                    let (x, y) = (x + dx, y + dy);
                    if x < 0
                        || y < 0
                        || x >= self.map.width
                        || y >= self.map.height
                        || (x - center.0).pow(2) + (y - center.1).pow(2) > VIEW_RADIUS * VIEW_RADIUS
                        || !seen.insert(x, y)
                    {
                        continue;
                    }
                    if !self.tile_blocks_sight(x, y) {
                        queue.push_back((x, y));
                    }
                }
            }
        }
        seen
    }

    /// Tiles in line of sight of `center`, within [`LINE_OF_SIGHT_RADIUS`]. A ray runs from the centre to every tile
    /// of the disc and shows each tile it crosses up to and including the first one that blocks sight, so walls show
    /// their faces and a corner hides what lies beyond it. A ray that would squeeze between two blocking tiles touching
    /// at a corner stops there and shows both.
    pub(super) fn line_of_sight(&self, center: (i32, i32)) -> Sight {
        let r = LINE_OF_SIGHT_RADIUS;
        let side = 2 * r + 1;
        // Each window tile is looked up once; the rays then only read this grid.
        let mut blocks = vec![false; (side * side) as usize];
        for dy in -r..=r {
            for dx in -r..=r {
                blocks[((dy + r) * side + dx + r) as usize] =
                    self.tile_blocks_sight(center.0 + dx, center.1 + dy);
            }
        }
        let blocked =
            |dx: i8, dy: i8| blocks[((i32::from(dy) + r) * side + i32::from(dx) + r) as usize];
        let (width, height) = (self.map.width, self.map.height);
        let mut sight = Sight::new(center, r);
        let mut show = |dx: i8, dy: i8| {
            let (x, y) = (center.0 + i32::from(dx), center.1 + i32::from(dy));
            if x >= 0 && y >= 0 && x < width && y < height {
                sight.insert(x, y);
            }
        };
        show(0, 0);
        'rays: for ray in rays() {
            let (mut px, mut py) = (0, 0);
            for &(x, y) in ray.iter() {
                if x != px && y != py && blocked(x, py) && blocked(px, y) {
                    show(x, py);
                    show(px, y);
                    continue 'rays;
                }
                show(x, y);
                if blocked(x, y) {
                    continue 'rays;
                }
                (px, py) = (x, y);
            }
        }
        sight
    }

    pub(super) fn visibility(&self) -> Visibility {
        let name = self.name.as_str();
        if LINE_OF_SIGHT_WORLDS.contains(&name) {
            Visibility::LineOfSight
        } else if PATH_WORLDS.contains(&name) {
            Visibility::Path
        } else {
            Visibility::Full
        }
    }

    /// Radius of the terrain a player is sent around their tile.
    pub(super) fn sight_radius(&self) -> i32 {
        match self.visibility() {
            Visibility::LineOfSight => LINE_OF_SIGHT_RADIUS,
            Visibility::Full | Visibility::Path => VIEW_RADIUS,
        }
    }

    /// The tiles a player standing on `center` sees, or None where every tile within [`VIEW_RADIUS`] is visible.
    pub(super) fn sight_from(&self, center: (i32, i32)) -> Option<Sight> {
        match self.visibility() {
            Visibility::Full => None,
            Visibility::Path => Some(self.room_sight(center)),
            Visibility::LineOfSight => Some(self.line_of_sight(center)),
        }
    }

    /// A BlocksSight object appeared or vanished: every player's sight is cast again on their next update.
    pub(super) fn invalidate_sight(&mut self) {
        if self.visibility() != Visibility::Full {
            for p in self.players.values_mut() {
                p.tile_scan = None;
            }
        }
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;

    /// Casts teleport item `kind` from `owner`'s ability slot at `target`, with 252 MP and the cooldown ready.
    pub(in crate::world) fn blink(w: &mut World, owner: i32, kind: u16, target: Pos) -> Result<()> {
        let p = w.players.get_mut(&owner).unwrap();
        p.character.items[1] = kind.into();
        p.character.mp = 252;
        p.ability_ready_ms = 0;
        let item = w.content.get(kind)?.clone();
        let slot = Slot {
            object: owner,
            slot: 1,
            kind: kind.into(),
        };
        w.activate_ability(owner, slot, &item, target)
    }
    /// Asserts a refused blink spent neither mana nor cooldown and left the caster in place.
    pub(in crate::world) fn refused(w: &mut World, owner: i32, kind: u16, target: Pos) {
        let from = w.players[&owner].pos;
        let error = blink(w, owner, kind, target).unwrap_err();
        assert!(error.to_string().contains("out of sight"), "{error}");
        let p = &w.players[&owner];
        assert_eq!((p.pos.x, p.pos.y), (from.x, from.y));
        assert_eq!((p.character.mp, p.ability_ready_ms), (252, 0));
    }

    const CLOAK: u16 = 0xa5a;

    /// An Ocean Trench world drawn from `rows`: `#` an Ocean Wall on floor, `.` floor, anything else void. Returns the
    /// world and a player standing on `@` (floor).
    fn trench(rows: &[&str]) -> (World, i32) {
        let (fixture, _) = super::super::movement_tests::fixture(0x2e, false);
        let (w, h) = (rows[0].len(), rows.len());
        let mut map = (*fixture.map).clone();
        map.width = w as i32;
        map.height = h as i32;
        map.cells = vec![map.cells[0].clone(); w * h];
        let start = rows
            .iter()
            .enumerate()
            .find_map(|(y, row)| row.find('@').map(|x| (x as f32 + 0.5, y as f32 + 0.5)))
            .unwrap();
        // The player enters on `@`, so nothing is revealed from anywhere else first.
        map.spawns = vec![start];
        let wall = fixture
            .content
            .objects
            .values()
            .find(|o| o.name == "Ocean Wall")
            .unwrap()
            .kind;
        for (y, row) in rows.iter().enumerate() {
            assert_eq!(row.len(), w);
            for (x, c) in row.bytes().enumerate() {
                let cell = &mut map.cells[y * w + x];
                match c {
                    b'#' => cell.object = Some(wall),
                    b'.' | b'@' => {}
                    _ => cell.ground = 0xff,
                }
            }
        }
        let mut world = World::new(fixture.content.clone(), Arc::new(map)).unwrap();
        world.name = "Ocean Trench".into();
        assert_eq!(world.visibility(), Visibility::LineOfSight);
        let character = fixture.players.values().next().unwrap().character.clone();
        let player = world.enter(character, None).unwrap();
        let at = world.players[&player].pos;
        assert_eq!((at.x, at.y), start);
        world.updates(player, true).unwrap();
        (world, player)
    }

    fn seen(w: &World, player: i32, x: i16, y: i16) -> bool {
        w.players[&player].tiles.contains(&(x, y))
    }

    fn wall_at(w: &World, x: i16, y: i16) -> i32 {
        w.entities
            .values()
            .find(|e| {
                (e.pos.x as i16, e.pos.y as i16) == (x, y)
                    && w.content.objects[&e.kind].blocks_sight
            })
            .unwrap()
            .id
    }

    #[test]
    fn open_ground_reveals_a_disc_of_fifteen_tiles() {
        let mut rows = vec![".".repeat(41); 41];
        rows[20] = format!("{}@{}", ".".repeat(20), ".".repeat(20));
        let rows: Vec<&str> = rows.iter().map(String::as_str).collect();
        let (w, player) = trench(&rows);
        for y in 0..41 {
            for x in 0..41 {
                let inside = (x - 20) * (x - 20) + (y - 20) * (y - 20) <= 15 * 15;
                assert_eq!(seen(&w, player, x, y), inside, "({x}, {y})");
            }
        }
        // Along the axes 15 tiles, along the diagonals 10 (10² + 10² ≤ 15²): a circle, not a square or a diamond.
        assert!(seen(&w, player, 35, 20) && !seen(&w, player, 36, 20));
        assert!(seen(&w, player, 30, 30) && !seen(&w, player, 31, 31));
    }

    #[test]
    fn a_corridor_reveals_to_the_radius_and_no_further() {
        let wall = "#".repeat(40);
        let floor = format!("#{}#", ".".repeat(38));
        let start = format!("#.@{}#", ".".repeat(36));
        let rows = [
            "........................................",
            &wall,
            &floor,
            &start,
            &floor,
            &wall,
            "........................................",
        ];
        let (w, player) = trench(&rows);
        // The player stands on (2, 3): the corridor shows to x = 17, 15 tiles on.
        assert!((2..=17).all(|x| seen(&w, player, x, 3)));
        assert!(!seen(&w, player, 18, 3));
        // Its walls show where seen; the floor beyond them does not.
        assert!(seen(&w, player, 10, 1) && seen(&w, player, 10, 5));
        assert!((0..40).all(|x| !seen(&w, player, x, 0) && !seen(&w, player, x, 6)));
    }

    #[test]
    fn a_corner_hides_what_lies_beyond_it() {
        // A 3-wide corridor runs east, then turns north at x = 13..=15.
        let rows = [
            "############.....",
            "############...##",
            "############...##",
            "############...##",
            "############...##",
            "############...##",
            "############...##",
            "############...##",
            "############...##",
            "#..............##",
            "#.@............##",
            "#..............##",
            "#################",
        ];
        let (w, player) = trench(&rows);
        // The player stands on (2, 10): the corridor to the bend and its end wall are in sight.
        assert!(seen(&w, player, 14, 9) && seen(&w, player, 15, 10));
        // The northern leg past the inner corner is not, though it lies within 15 tiles...
        let hidden = (13, 2);
        assert!((hidden.0 - 2i32).pow(2) + (hidden.1 - 10i32).pow(2) <= 15 * 15);
        assert!(!seen(&w, player, hidden.0 as i16, hidden.1 as i16));
        // ...where room sight would have flooded round the corner.
        assert!(
            w.room_sight((2, 10))
                .contains(&(hidden.0 as i16, hidden.1 as i16))
        );
    }

    #[test]
    fn a_room_behind_a_wall_stays_hidden_until_the_wall_falls() {
        // Two rooms joined by nothing: a single wall line at x = 8 between them.
        let rows = [
            "#################",
            "#.......#.......#",
            "#.......#.......#",
            "#...@...#.......#",
            "#.......#.......#",
            "#.......#.......#",
            "#################",
        ];
        let (mut w, player) = trench(&rows);
        assert!(seen(&w, player, 8, 3), "the wall face shows");
        assert!((9..=16).all(|x| (1..6).all(|y| !seen(&w, player, x, y))));
        const PIRATE: u16 = 0x600;
        let pirate = w
            .spawn_entity(PIRATE, Pos { x: 12.5, y: 3.5 }, vec![])
            .unwrap();
        w.updates(player, false).unwrap();
        assert!(
            !w.players[&player].known.contains(&pirate),
            "an actor behind the wall leaked"
        );
        // Removing one wall tile opens a window: the player is rescanned without moving.
        w.remove_entity(wall_at(&w, 8, 3));
        assert_eq!(w.players[&player].tile_scan, None);
        w.updates(player, false).unwrap();
        assert!(seen(&w, player, 9, 3) && seen(&w, player, 15, 3));
        assert!(w.players[&player].known.contains(&pirate));
        // Tiles still behind the remaining wall stay dark.
        assert!(!seen(&w, player, 9, 1));
    }

    #[test]
    fn revealed_tiles_and_walls_stay_revealed_after_the_player_moves_on() {
        let rows = [
            "###########################",
            "#.........................#",
            "#.@.......................#",
            "#.........................#",
            "#############.#############",
            "............#.#............",
            "............#.#............",
            "............#.#............",
            "............###............",
        ];
        let (mut w, player) = trench(&rows);
        let first: BTreeSet<_> = w.players[&player].tiles.clone();
        let west_wall = wall_at(&w, 0, 2);
        assert!(first.contains(&(0, 2)) && w.players[&player].known.contains(&west_wall));
        // Down the side passage the west end of the room is out of sight, yet stays on the client.
        w.players.get_mut(&player).unwrap().pos = Pos { x: 13.5, y: 7.5 };
        w.updates(player, false).unwrap();
        let p = &w.players[&player];
        assert!(!p.sight_tiles.as_ref().unwrap().contains(&(0, 2)));
        assert!(first.is_subset(&p.tiles));
        assert!(
            p.known.contains(&west_wall),
            "a wall the player has seen was dropped from the client"
        );
    }

    #[test]
    fn a_blink_to_an_unseen_tile_is_refused() {
        let rows = [
            "#################",
            "#.......#.......#",
            "#.......#.......#",
            "#...@...#.......#",
            "#.......#.......#",
            "#.......#.......#",
            "#################",
        ];
        let (mut w, player) = trench(&rows);
        refused(&mut w, player, CLOAK, Pos { x: 11.5, y: 3.5 });
        blink(&mut w, player, CLOAK, Pos { x: 6.5, y: 2.5 }).unwrap();
        let p = &w.players[&player];
        assert_eq!((p.pos.x, p.pos.y), (6.5, 2.5));
    }

    #[test]
    fn line_of_sight_worlds_are_named_and_others_keep_their_mode() {
        let (mut w, _) = super::super::movement_tests::fixture(0x2e, false);
        for (name, mode) in [
            ("Ocean Trench", Visibility::LineOfSight),
            ("Tomb of the Ancients", Visibility::LineOfSight),
            ("Manor of the Immortals", Visibility::LineOfSight),
            (crate::dungeon::davy::NAME, Visibility::Path),
            (crate::dungeon::lab::NAME, Visibility::Path),
            ("Snake Pit", Visibility::Path),
            ("Realm of the Mad God", Visibility::Full),
        ] {
            w.name = name.into();
            assert_eq!(w.visibility(), mode, "{name}");
        }
    }

    /// Recompute cost on generated maps. Run with `cargo test --release -- --ignored --nocapture sight_cost`.
    #[test]
    #[ignore]
    fn sight_cost() {
        let content = Arc::new(Content::load(std::path::Path::new("data")).unwrap());
        for (name, map) in [
            (
                "Ocean Trench",
                crate::dungeon::trench::generate(&content, 7).unwrap(),
            ),
            (
                "Tomb of the Ancients",
                crate::dungeon::tomb::generate(&content, 7).unwrap(),
            ),
            (
                "Manor of the Immortals",
                crate::dungeon::manor::generate(&content, 7).unwrap(),
            ),
        ] {
            let mut w = World::new(content.clone(), Arc::new(map)).unwrap();
            w.name = name.into();
            let floor: Vec<(i32, i32)> = (0..w.map.height)
                .flat_map(|y| (0..w.map.width).map(move |x| (x, y)))
                .filter(|&(x, y)| {
                    w.walkable(Pos {
                        x: x as f32 + 0.5,
                        y: y as f32 + 0.5,
                    })
                })
                .collect();
            let started = std::time::Instant::now();
            let mut tiles = 0;
            for &tile in &floor {
                tiles += w.line_of_sight(tile).count();
            }
            let los = started.elapsed() / floor.len() as u32;
            let started = std::time::Instant::now();
            for &tile in &floor {
                tiles += w.room_sight(tile).count();
            }
            let path = started.elapsed() / floor.len() as u32;
            eprintln!(
                "{name}: {} floor tiles, line of sight {los:?} per recompute, room sight {path:?} ({tiles} tiles)",
                floor.len()
            );
        }
    }
}
