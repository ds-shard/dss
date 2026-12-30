//! Tests of the carta: one way to write each leaf, one name for each land.

use std::num::NonZeroUsize;

use proptest::prelude::*;

use super::lock::{LANDS, Locked, check, read, renew, write};
use super::{Carta, Digest, Look, Piece, Recipe, Relief};
use crate::error::DataError;
use crate::map::LandCell;
use crate::overlay::TerrainOverlay;
use crate::procgen::FractalTerrain;
use crate::terrain::{BlockPos, TerrainSource};

type TestResult = Result<(), Box<dyn std::error::Error>>;

fn threads(many: usize) -> NonZeroUsize {
    NonZeroUsize::new(many).unwrap_or(NonZeroUsize::MIN)
}

/// The size of [`wood`]: its sides are no multiple of a chunk's.
const SIZE: (u16, u16) = (200, 72);

fn recipe(seed: u64) -> Recipe {
    Recipe::new("fractal", 1, seed, SIZE)
}

/// A small land.
fn wood(seed: u64) -> Result<FractalTerrain, DataError> {
    FractalTerrain::new(seed, SIZE.0, SIZE.1)
}

fn compiled(seed: u64) -> Result<Carta, DataError> {
    Carta::compile(&recipe(seed), &wood(seed)?, threads(2))
}

/// Every block a carta gives back is the one it was compiled from.
fn assert_same_land(carta: &Carta, source: &dyn TerrainSource) -> TestResult {
    let (width, height) = source.dimensions();
    let mut blocks = 0;
    for x in (0..width).step_by(32) {
        for y in (0..height).step_by(32) {
            for (pos, (land, statics)) in carta.blocks(x, y)? {
                assert_eq!(land.cells, source.land_block(pos)?.cells, "{pos:?}");
                assert_eq!(statics, source.static_block(pos)?, "{pos:?}");
                blocks += 1;
            }
        }
    }
    assert_eq!(blocks, u32::from(width / 8) * u32::from(height / 8));
    Ok(())
}

/// The vectors a reader in another language is held to, byte by byte.
#[test]
fn a_leaf_is_written_like_this() -> TestResult {
    let relief = Relief {
        width: 2,
        height: 1,
        ground: vec![-5, 300],
        pieces: vec![vec![], vec![7, -1]],
    };
    let bytes = [
        b'R', b'E', b'L', b'F', 1, 0, 2, 1, // tag, format, size
        0xFB, 0xFF, 0x2C, 0x01, // the ground's Z
        0, 0, 2, 0, // pieces a tile
        7, 0, 0xFF, 0xFF, // their Z
    ];
    assert_eq!(relief.encode()?, bytes);
    assert_eq!(Relief::decode(&bytes)?, relief);

    let look = Look {
        width: 2,
        height: 1,
        ground: vec![9, 3],
        pieces: vec![Piece { id: 8, hue: 0 }, Piece { id: 6, hue: 0x421 }],
    };
    let bytes = [
        b'L', b'O', b'O', b'K', 1, 0, 2, 1, // tag, format, size
        2, 0, 3, 0, 9, 0, // the ground's palette
        2, 0, 0, 0, 6, 0, 0x21, 4, 8, 0, 0, 0, // the pieces' palette
        2, 0, 0, 0, // pieces
        1, 0, // the ground
        1, 0, // the pieces
    ];
    assert_eq!(look.encode()?, bytes);
    assert_eq!(Look::decode(&bytes)?, look);
    // From another program: `printf '…' | sha256sum`.
    assert_eq!(
        Digest::of(b"abc").to_string(),
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    );
    Ok(())
}

#[test]
fn another_way_to_write_the_same_leaf_is_refused() -> TestResult {
    let look = |palette: &[u8], places: &[u8]| {
        let mut bytes = b"LOOK\x01\x00\x02\x01".to_vec();
        bytes.extend([(palette.len() / 2) as u8, 0]);
        bytes.extend(palette);
        bytes.extend([0; 8]);
        bytes.extend(places);
        bytes
    };
    assert!(Look::decode(&look(&[3, 0, 9, 0], &[1, 0])).is_ok());
    for (why, bytes) in [
        ("palette out of order", look(&[9, 0, 3, 0], &[0, 1])),
        ("an entry twice", look(&[3, 0, 3, 0, 9, 0], &[2, 0])),
        ("an entry nobody uses", look(&[3, 0, 5, 0, 9, 0], &[2, 0])),
        ("a place past the palette", look(&[3, 0, 9, 0], &[2, 0])),
        ("a byte too many", look(&[3, 0, 9, 0], &[1, 0, 0])),
        ("a byte too few", look(&[3, 0, 9, 0], &[1])),
    ] {
        assert!(Look::decode(&bytes).is_err(), "{why}");
    }
    Ok(())
}

#[test]
fn more_than_256_kinds_take_two_bytes_a_place() -> TestResult {
    for kinds in [256, 257] {
        let look = Look {
            width: 32,
            height: 32,
            ground: (0..1024).map(|tile| tile % kinds).collect(),
            pieces: Vec::new(),
        };
        let bytes = look.encode()?;
        let place = if kinds == 256 { 1 } else { 2 };
        assert_eq!(bytes.len(), 18 + usize::from(kinds) * 2 + 1024 * place);
        assert_eq!(Look::decode(&bytes)?, look);
    }
    Ok(())
}

#[test]
fn a_carta_gives_back_the_land_it_was_compiled_from() -> TestResult {
    let land = wood(7)?;
    let carta = compiled(7)?;
    assert_eq!(carta.dimensions(), (200, 72));
    assert_same_land(&carta, &land)
}

/// The invariant of RFC-0068: the same recipe, the same root.
#[test]
fn neither_threads_nor_their_order_change_a_carta() -> TestResult {
    let land = wood(7)?;
    let alone = Carta::compile(&recipe(7), &land, threads(1))?;
    for many in [2, 3, 7, 32] {
        for _ in 0..4 {
            let carta = Carta::compile(&recipe(7), &land, threads(many))?;
            assert_eq!(carta, alone, "{many} threads");
            assert_eq!(carta.to_file()?, alone.to_file()?, "{many} threads");
        }
    }
    Ok(())
}

#[test]
fn a_tile_lifted_or_repainted_changes_one_chunk() -> TestResult {
    let land = wood(7)?;
    let before = compiled(7)?;
    let tile = land.land_block(BlockPos::of_tile(70, 40))?.cell(6, 0);
    let tile = tile.ok_or("no such tile")?;
    let lifted = LandCell {
        z: tile.z + 1,
        ..tile
    };
    let painted = LandCell {
        id: tile.id ^ 1,
        ..tile
    };
    for (cell, relief) in [(lifted, true), (painted, false)] {
        let mut edits = TerrainOverlay::new();
        let mut block = land.land_block(BlockPos::of_tile(70, 40))?;
        block.cells[6] = cell;
        edits.set_land_block(BlockPos::of_tile(70, 40), block);
        let after = Carta::compile(&recipe(7), &edits.over(&land), threads(2))?;
        let changed = before.diff(&after)?;
        let [it] = changed[..] else {
            return Err(format!("{changed:?}").into());
        };
        assert_eq!((it.at, it.relief, it.look), ((64, 32), relief, !relief));
        assert_ne!(before.root(), after.root());
        assert_eq!(before.relief_root() != after.relief_root(), relief);
        assert_eq!(before.look_root() == after.look_root(), relief);
        assert_eq!(before.recipe(), after.recipe(), "nothing told of the edit");
    }
    Ok(())
}

#[test]
fn a_file_holds_the_carta_and_nothing_wrong_with_it() -> TestResult {
    let small = Recipe::new("fractal", 1, 3, (40, 40));
    let land = FractalTerrain::new(3, 40, 40)?;
    assert!(
        Carta::compile(&recipe(3), &land, threads(1)).is_err(),
        "another size"
    );
    let carta = Carta::compile(&small, &land, threads(1))?;
    let file = carta.to_file()?;
    assert_eq!(Carta::from_file(&file)?, carta);

    for cut in 0..file.len() {
        assert!(Carta::from_file(&file[..cut]).is_err(), "cut at {cut}");
    }
    let longer = [&file[..], &[0]].concat();
    assert!(Carta::from_file(&longer).is_err(), "a byte too many");
    // The recipe is a claim about where the land came from, which the land cannot prove.
    let recipe = 10..42;
    for at in (0..file.len()).filter(|at| !recipe.contains(at)) {
        let mut bad = file.clone();
        bad[at] ^= 0x10;
        // zlib has bits in its header that say nothing of what it holds.
        if let Ok(read) = Carta::from_file(&bad) {
            assert_eq!(read, carta, "byte {at}");
        }
    }
    Ok(())
}

#[test]
fn a_recipe_goes_by_what_a_document_says() -> TestResult {
    let of = |source| recipe(1).with_document("isle", source);
    let said = of("a = 1\nb = [1, 2]\n")?.digest();
    assert_eq!(of("# why\nb = [ 1,2 ]\na = 1")?.digest(), said);
    for other in [
        "a = 1\nb = [2, 1]",
        "a = 1\nb = [1, 2]\nc = 0",
        "a = \"1\"\nb = [1, 2]",
    ] {
        assert_ne!(of(other)?.digest(), said, "{other}");
    }
    assert!(of("a = ").is_err());
    let named = recipe(1).with_document("other", "a = 1\nb = [1, 2]")?;
    let digests = [
        said,
        named.digest(),
        recipe(1).digest(),
        recipe(2).digest(),
        Recipe::new("fractal", 2, 1, SIZE).digest(),
        Recipe::new("fractals", 1, 1, SIZE).digest(),
        Recipe::new("fractal", 1, 1, (72, 200)).digest(),
    ];
    for (at, digest) in digests.iter().enumerate() {
        assert!(!digests[at + 1..].contains(digest), "{at}");
    }
    Ok(())
}

fn line(recipe: &str, root: &str) -> Locked {
    let digest = |it: &str| Digest::of(it.as_bytes());
    Locked {
        place: "isle".to_owned(),
        seed: 5,
        recipe: digest(recipe),
        relief: digest("relief"),
        look: digest(root),
        root: digest(root),
    }
}

#[test]
fn a_change_under_the_same_recipe_is_never_locked() -> TestResult {
    let lock = [line("recipe", "land")];
    assert_eq!(read(&write(&lock))?, lock);
    assert!(check(&lock, &lock).is_empty());

    let silent = [line("recipe", "other land")];
    let told = check(&lock, &silent).join("");
    assert!(told.contains("under the same recipe"), "{told}");
    assert!(told.contains("its look, and not its shape"), "{told}");
    assert!(renew(&lock, &silent).is_err());

    let meant = [line("new recipe", "other land")];
    assert_eq!(check(&lock, &meant).len(), 1);
    assert_eq!(read(&renew(&lock, &meant)?)?, meant);

    let idle = [line("new recipe", "land")];
    assert_eq!(
        check(&lock, &idle).len(),
        1,
        "the lock names the old recipe"
    );
    assert!(renew(&lock, &idle).is_ok());

    assert_eq!(check(&[], &lock).len(), 1, "a land that is not locked");
    assert_eq!(check(&lock, &[]).len(), 1, "a lock of no land");
    Ok(())
}

/// The shard's own land is what `data/carta.lock.toml` says, and nothing of it is lost.
#[test]
fn the_shards_land_is_what_the_lock_says() -> TestResult {
    let lock = read(include_str!("../../../../data/carta.lock.toml"))?;
    let grown = std::thread::scope(|scope| {
        let grow = |land: super::lock::Land| {
            move || -> Result<Locked, String> {
                let text = |err: DataError| err.to_string();
                let (recipe, source) = land.grow().map_err(text)?;
                let carta = Carta::compile(&recipe, &*source, threads(2)).map_err(text)?;
                assert_same_land(&carta, &*source).map_err(|err| err.to_string())?;
                Ok(Locked::of(land, &carta))
            }
        };
        let grown: Vec<_> = LANDS.map(|land| scope.spawn(grow(land))).into();
        let joined = grown.into_iter().map(|it| it.join());
        joined
            .map(|it| it.map_err(|_| "a land panicked".to_owned())?)
            .collect::<Result<Vec<Locked>, String>>()
    })?;
    let wrong = check(&lock, &grown);
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    Ok(())
}

fn leaves() -> impl Strategy<Value = (Relief, Look)> {
    let piece = (any::<i16>(), 0u16..40, 0u16..4);
    let tile = (
        any::<i16>(),
        0u16..600,
        proptest::collection::vec(piece, 0..4),
    );
    (1u8..=32, 1u8..=32)
        .prop_flat_map(move |(width, height)| {
            let tiles = usize::from(width) * usize::from(height);
            let tiles = proptest::collection::vec(tile.clone(), tiles);
            (Just(width), Just(height), tiles)
        })
        .prop_map(|(width, height, tiles)| {
            let relief = Relief {
                width,
                height,
                ground: tiles.iter().map(|it| it.0).collect(),
                pieces: tiles
                    .iter()
                    .map(|it| it.2.iter().map(|piece| piece.0).collect())
                    .collect(),
            };
            let pieces = tiles.iter().flat_map(|it| &it.2);
            let look = Look {
                width,
                height,
                ground: tiles.iter().map(|it| it.1).collect(),
                pieces: pieces.map(|&(_, id, hue)| Piece { id, hue }).collect(),
            };
            (relief, look)
        })
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]

    #[test]
    fn leaves_come_back_as_they_were((relief, look) in leaves()) {
        prop_assert_eq!(&Relief::decode(&relief.encode()?)?, &relief);
        prop_assert_eq!(&Look::decode(&look.encode()?)?, &look);
    }

    /// Whatever a leaf's bytes are changed to is refused, or is another leaf written its one way.
    #[test]
    fn a_leaf_with_a_byte_changed_is_no_second_way_to_write_it(
        (relief, look) in leaves(),
        at in any::<proptest::sample::Index>(),
        flip in 1u8..,
    ) {
        for (mut bytes, kind) in [(relief.encode()?, 0), (look.encode()?, 1)] {
            let at = at.index(bytes.len());
            bytes[at] ^= flip;
            if kind == 0 {
                if let Ok(read) = Relief::decode(&bytes) {
                    prop_assert_ne!(&read, &relief);
                    prop_assert_eq!(read.encode()?, bytes);
                }
            } else if let Ok(read) = Look::decode(&bytes) {
                prop_assert_ne!(&read, &look);
                prop_assert_eq!(read.encode()?, bytes);
            }
        }
    }

    #[test]
    fn no_bytes_make_a_reader_panic(bytes in proptest::collection::vec(any::<u8>(), 0..400)) {
        let _ = Relief::decode(&bytes);
        let _ = Look::decode(&bytes);
        let _ = Carta::from_file(&bytes);
        for tag in [&b"RELF\x01\x00"[..], b"LOOK\x01\x00", b"DSCARTA\0\x01\x00"] {
            let bytes = [tag, &bytes].concat();
            let _ = Relief::decode(&bytes);
            let _ = Look::decode(&bytes);
            let _ = Carta::from_file(&bytes);
        }
    }
}
