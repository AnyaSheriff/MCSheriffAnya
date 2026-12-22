// Только собственные этапы; оригинал наблюдается по конечному сохранению мира.
use super::*;
use crate::gameplay_catalog::{Catalog, Kind, Profile};
use serde_json::json;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

const SEEDS: [i64; 4] = [1_792_932_773_345_722_119, 100_554_032_945_340, 42, -20_261_116];
const CHUNKS: [(i32, i32); 12] = [
    (512, 512), (512, 513), (513, 512), (513, 513),
    (-513, -513), (-513, -512), (-512, -513), (-512, -512),
    (69, -30), (70, -30), (69, -31), (70, -31),
];
const EARLY_STAGES: [&str; 4] = ["initial_fill", "ore_host_prep", "ores", "underground_dig"];
const STAGES: [&str; 22] = [
    "base_underground", "dungeons", "mineshaft", "stronghold", "ruined_portal",
    "shipwreck", "ocean_ruin", "trail_ruins", "trees", "vegetation", "structure_terrain",
    "abandoned_camp", "village", "mansion", "temples", "pillager_outpost", "ocean",
    "monument", "cave_biomes", "ancient_city", "trial_chambers", "final",
];

fn state_hash(chunk: &Chunk) -> String {
    let mut hash = Sha256::new();
    hash.update(b"mcsa-stage-blockstates-v1:y,z,x:i32be\n");
    for y in MIN_Y..MIN_Y + WORLD_HEIGHT {
        for z in 0..CHUNK_SIZE { for x in 0..CHUNK_SIZE {
            hash.update(chunk.block(x, y, z).to_be_bytes());
        } }
    }
    format!("{:x}", hash.finalize())
}

fn biome_hash(chunk: &Chunk) -> String {
    let mut hash = Sha256::new();
    hash.update(b"mcsa-stage-biomes-v1:qy,qz,qx:u16be\n");
    for value in &chunk.biomes { hash.update(value.to_be_bytes()); }
    format!("{:x}", hash.finalize())
}

// RLE сохраняет все высоты, включая воздух; состояние, а не только имя блока.
fn profile(chunk: &Chunk, x: i32, z: i32) -> Vec<[i32; 3]> {
    let mut result = Vec::new();
    let mut start = MIN_Y;
    let mut state = chunk.block(x, start, z);
    for y in MIN_Y + 1..MIN_Y + WORLD_HEIGHT {
        let next = chunk.block(x, y, z);
        if next != state {
            result.push([start, y - 1, state]);
            start = y;
            state = next;
        }
    }
    result.push([start, MIN_Y + WORLD_HEIGHT - 1, state]);
    result
}

fn snapshot(stage: &str, chunk: &Chunk) -> serde_json::Value {
    let catalog = Catalog::new(Profile::Preview26_3);
    let mut columns = Vec::new();
    let mut names = BTreeMap::new();
    for x in 0..CHUNK_SIZE { for z in 0..CHUNK_SIZE {
        let runs = profile(chunk, x, z);
        for run in &runs {
            names.entry(run[2]).or_insert_with(|| {
                catalog.name(Kind::State, run[2]).unwrap_or_else(|error| {
                    panic!("этап {stage}, локальная колонка ({x},{z}), Y={}..={}, состояние {}: {error:?}", run[0], run[1], run[2])
                })
            });
        }
        columns.push(json!({"local": [x, z], "runs": runs}));
    } }
    let biomes: Vec<_> = chunk.biomes.iter().map(|id| {
        terrain::Biome::by_number(*id as usize).expect("известный биом").name()
    }).collect();
    json!({"stage": stage, "blockstates_sha256": state_hash(chunk),
        "biome_ids_sha256": biome_hash(chunk), "biome_ids": chunk.biomes, "biomes": biomes,
        "state_names": names, "columns": columns})
}

fn assert_identical(ordinary: &Chunk, traced: &Chunk) {
    // Сравнение каждого состояния, включая пустые секции; хеши — дополнительный контроль.
    for y in MIN_Y..MIN_Y + WORLD_HEIGHT {
        for z in 0..CHUNK_SIZE { for x in 0..CHUNK_SIZE {
            assert_eq!(ordinary.block(x, y, z), traced.block(x, y, z), "({x},{y},{z})");
        } }
    }
    assert_eq!(ordinary.biomes, traced.biomes);
    assert_eq!(state_hash(ordinary), state_hash(traced));
    assert_eq!(biome_hash(ordinary), biome_hash(traced));
}

#[test]
fn submerged_mine_keeps_its_ceiling_and_two_open_blocks() {
    let generator = Generator::Normal(Terrain::new(SEEDS[0], Style::Vanilla).with_preview(true));
    let (x, z) = (-1749_i32, 99_i32);
    let (lx, lz) = (x.rem_euclid(CHUNK_SIZE), z.rem_euclid(CHUNK_SIZE));
    let mut checked = Vec::new();
    Chunk::generated_observed(&generator, x.div_euclid(CHUNK_SIZE), z.div_euclid(CHUNK_SIZE), |stage, chunk| {
        if !matches!(stage, "dungeons" | "mineshaft" | "final") { return; }
        checked.push(stage);
        let at = |y| crate::blocks::block_at_state(chunk.block(lx, y, lz));
        assert!(crate::blocks::full_cube(chunk.block(lx, 49, lz)));
        if stage == "dungeons" {
            assert!(terrain::supports_sea(chunk, lx, 49, lz));
            assert_eq!(at(49), Some("gravel"));
            return;
        }
        // Тонкий слой гравия над ходом заменён на камень на той же высоте.
        assert_eq!(at(49), Some("stone"), "{stage}");
        for y in 47..=48 {
            assert_eq!(at(y), Some("cave_air"), "{stage}");
        }
        for y in 50..=terrain::SEA {
            assert!(matches!(at(y), Some("water" | "seagrass" | "tall_seagrass" | "kelp" | "kelp_plant")),
                "{stage}: над шахтой на Y {y} обнаружен блок {:?}", at(y));
        }
    });
    assert_eq!(checked, ["dungeons", "mineshaft", "final"]);
}

#[test]
fn beaches_keep_their_sand_and_air_pockets_after_carving() {
    // Здесь на первом берегу после обновления соседей песок опускался
    // на три блока. На втором до захода игрока держался над пустотой.
    let generator = Generator::Normal(Terrain::new(SEEDS[0], Style::Vanilla).with_preview(true));
    for (x, z, top, gap) in [(2707_i32, -1245_i32, 60, 3), (2658, -1124, 61, 2)] {
        let chunk = Chunk::generated(&generator, x.div_euclid(CHUNK_SIZE), z.div_euclid(CHUNK_SIZE));
        let at = |y| crate::blocks::block_at_state(chunk.block(x.rem_euclid(CHUNK_SIZE), y, z.rem_euclid(CHUNK_SIZE)));
        for y in top + 1..=terrain::SEA {
            assert!(matches!(at(y), Some("water" | "seagrass" | "tall_seagrass")), "({x},{y},{z})");
        }
        for y in top - 2..=top {
            assert_eq!(at(y), Some("sand"), "({x},{y},{z})");
        }
        assert_eq!(at(top - 3), Some("sandstone"), "({x},{z})");
        for y in top - 3 - gap..top - 3 {
            assert_eq!(at(y), Some("air"), "({x},{y},{z})");
        }
    }
}

#[test]
fn submerged_structures_keep_a_floor_across_chunk_edges() {
    // В этих чанках были зазоры под водой у жеод, разрушенных порталов и лагеря.
    let mut wet = 0;
    for (seed, cx, cz) in [
        (SEEDS[0], -48, 57), (SEEDS[1], 11, -15), (SEEDS[0], -25, 58),
        (SEEDS[1], 9, 16), (SEEDS[0], 20, 54), (SEEDS[0], 21, 54),
        (SEEDS[0], 20, 55), (SEEDS[0], 21, 55),
    ] {
        let generator = Generator::Normal(Terrain::new(seed, Style::Vanilla).with_preview(true));
        let chunk = Chunk::generated(&generator, cx, cz);
        for x in 0..CHUNK_SIZE { for z in 0..CHUNK_SIZE {
            let block = |y| crate::blocks::block_at_state(chunk.block(x, y, z));
            let mut y = terrain::SEA;
            while y > MIN_Y && matches!(block(y), Some("water" | "bubble_column" | "kelp" | "kelp_plant" | "seagrass" | "tall_seagrass")) {
                y -= 1;
            }
            if y == terrain::SEA { continue; }
            wet += 1;
            assert!(!matches!(block(y), Some("air" | "cave_air" | "void_air")),
                "вода над воздухом, сид {seed}, чанк ({cx}, {cz}), блок ({x}, {y}, {z})");
        } }
    }
    assert!(wet > 256, "проверено всего {wet} водных столбцов");
}

#[test]
fn cold_ocean_shelves_keep_deep_water_and_short_slopes() {
    // В сохранениях 26.3 берём середины клеток 4×4 в двух квадратах
    // 25×25 чанков. Считаем воду от Y 62, включая водоросли. Сравнение
    // с чистым рельефом приближённое из-за пещер и построек [проверить].
    let terrain = Terrain::new(SEEDS[0], Style::Vanilla).with_preview(true);
    for (cx, cz, water, shallow, mean, step) in [
        (159, -161, 4331, 1366, 11.33, 1.51),
        (181, -73, 9392, 707, 14.37, 0.99),
    ] {
        let x0 = (cx - 12) * CHUNK_SIZE;
        let z0 = (cz - 12) * CHUNK_SIZE;
        let side = 25 * CHUNK_SIZE;
        let grid = terrain.relief_grid(x0, z0, x0 + side - 1, z0 + side - 1);
        let (mut wet, mut shoal, mut total) = (0_i32, 0, 0);
        let (mut pairs, mut change) = (0, 0);
        for z in (z0 + 2..z0 + side).step_by(4) {
            let mut last = 0;
            for x in (x0 + 2..x0 + side).step_by(4) {
                let depth = terrain::SEA - grid.top(x, z);
                if depth > 0 {
                    wet += 1;
                    shoal += i32::from(depth <= 7);
                    total += depth;
                    if last > 0 {
                        pairs += 1;
                        change += (depth - last).abs();
                    }
                }
                last = depth;
            }
        }
        assert!((wet - water).abs() * 10 <= water && pairs > 3000, "{cx} {cz}: вода {wet}, пары {pairs}");
        let fraction = f64::from(shoal) / f64::from(wet);
        let avg = f64::from(total) / f64::from(wet);
        let slope = f64::from(change) / f64::from(pairs);
        assert!((fraction - f64::from(shallow) / f64::from(water)).abs() <= 0.15,
            "{cx} {cz}: мелководье {shoal}/{wet}");
        assert!((avg - mean).abs() <= 3.0, "{cx} {cz}: средняя глубина {avg}");
        assert!((slope - step).abs() <= 0.5, "{cx} {cz}: перепад через четыре блока {slope}");
    }
}

// Срезы сохранений 26.3. Для каждой полосы взяты по три квадрата 8×8
// чанков на каждом из двух сидов. Шаг 4, точка в центре клетки.
// Проверяем рельеф до пещер и построек, поэтому оставляем запас.
fn shoreline_sample(
    tiles: [[(i32, i32); 3]; 2],
    select: impl Fn(&terrain::Climate) -> bool,
) -> (i32, i32, i32) {
    let (mut total, mut wet, mut depth) = (0, 0, 0);
    for (seed, squares) in SEEDS.into_iter().zip(tiles) {
        let terrain = Terrain::new(seed, Style::Vanilla).with_preview(true);
        for (cx, cz) in squares {
            let (x0, z0) = (cx * CHUNK_SIZE, cz * CHUNK_SIZE);
            let side = 8 * CHUNK_SIZE;
            let grid = terrain.relief_grid(x0, z0, x0 + side - 1, z0 + side - 1);
            for z in (z0 + 2..z0 + side).step_by(4) {
                for x in (x0 + 2..x0 + side).step_by(4) {
                    if !select(&terrain.climate_at(x, z)) { continue; }
                    total += 1;
                    let water = (terrain::SEA - grid.top(x, z)).max(0);
                    wet += i32::from(water > 0);
                    depth += water;
                }
            }
        }
    }
    (total, wet, depth)
}

#[test]
fn ocean_ridges_stop_below_the_waterline() {
    // Вода в 1644 из 1647 точек, средняя глубина по всей полосе 13,0.
    let tiles = [[(48, -24), (-8, 24), (56, 56)], [(24, -56), (16, -56), (-64, 40)]];
    let (n, wet, depth) = shoreline_sample(tiles, |c| {
        (-0.21..-0.18).contains(&c.continent) && c.peaks_valleys() > 0.2
    });
    assert!(n > 1500 && wet * 10 >= n * 9, "вода {wet}/{n}");
    assert!((n * 10..=n * 16).contains(&depth), "сумма глубин {depth} на {n} точках");
}

#[test]
fn low_beach_slopes_rise_out_of_the_water() {
    // Вода в 240 из 1434 точек. Раньше в этой полосе почти весь берег затапливало.
    let tiles = [[(56, 8), (0, 24), (-128, -40)], [(-48, -8), (-40, 0), (-56, -8)]];
    let (n, wet, _) = shoreline_sample(tiles, |c| {
        (-0.16..-0.13).contains(&c.continent) && (-0.5..0.2).contains(&c.peaks_valleys())
    });
    let share = f64::from(wet) / f64::from(n);
    assert!(n > 1300 && (0.05..=0.3).contains(&share), "вода {wet}/{n}");
}

#[test]
fn river_mouth_spreads_onto_the_low_banks() {
    // Вода в 1169 из 1516 точек, средняя глубина с учётом сухих берегов 3,1.
    let tiles = [[(48, 40), (-64, -72), (-64, 16)], [(88, 56), (0, 16), (104, 56)]];
    let (n, wet, depth) = shoreline_sample(tiles, |c| {
        (-0.1..0.09).contains(&c.continent) && (-0.88..-0.78).contains(&c.peaks_valleys())
            && (-0.24..0.3).contains(&c.erosion)
    });
    let share = f64::from(wet) / f64::from(n);
    let avg = f64::from(depth) / f64::from(n);
    assert!(n > 1300 && (0.6..=0.9).contains(&share), "вода {wet}/{n}");
    assert!((1.5..=5.0).contains(&avg), "глубина {avg}");
}

#[test]
fn coastal_bay_stays_open_behind_a_dry_bar() {
    // В сохранении 26.3 из 289 точек в бухте 281 под водой. На перемычке
    // между бухтой и морем сухие 149 из 153. Отдельно проверяем обе стороны.
    let terrain = Terrain::new(SEEDS[0], Style::Vanilla).with_preview(true);
    let grid = terrain.relief_grid(3020, -1000, 3100, -913);
    let wet = |x, z| grid.top(x, z) < terrain::SEA;
    let row = |z| (3055..=3071).filter(|&x| wet(x, z)).count();
    let bay: usize = (-948..=-932).map(row).sum();
    let bar: usize = (-977..=-969).map(row).sum();
    assert!(bay >= 245, "в бухте вода в {bay} точках из 289");
    assert!(bar <= 20, "перемычку залило в {bar} точках из 153");
    assert!(terrain::SEA - grid.top(3063, -940) >= 2);
    assert!(wet(3063, -995) && wet(3063, -920));
    assert!(!wet(3020, -940) && !wet(3100, -940));
}

#[test]
fn outer_beach_keeps_a_strip_above_water() {
    // В сохранениях 26.3 вода в 176 из 1048 точек у кромки суши.
    // Высоты здесь проверяем до нанесения поверхностного слоя.
    let tiles = [[(-56, -48), (56, 72), (48, 56)], [(56, -80), (-40, -24), (-40, 0)]];
    let (n, wet, _) = shoreline_sample(tiles, |c| {
        (-0.17..-0.155).contains(&c.continent) && c.weirdness.abs() > 0.26 && c.erosion < 0.3
    });
    let share = f64::from(wet) / f64::from(n);
    assert!(n > 900 && (0.10..=0.24).contains(&share), "вода {wet}/{n}");
}

#[test]
fn flat_estuaries_are_shallower_than_gorges() {
    // В этих пологих устьях на двух сидах 26.3 вода в 1025 из 2089 точек,
    // средняя глубина по затопленной части 3,46 блока. Льда в выборке нет.
    let tiles = [[(48, -16), (48, 8), (56, -8)], [(-56, 56), (-56, 48), (-64, 80)]];
    let (n, wet, depth) = shoreline_sample(tiles, |c| {
        (-0.16..-0.11).contains(&c.continent) && c.weirdness.abs() < 0.24 && c.erosion > 0.39
    });
    let share = f64::from(wet) / f64::from(n);
    assert!(n > 1900 && (0.35..=0.63).contains(&share), "вода {wet}/{n}");
    let avg = f64::from(depth) / f64::from(wet);
    assert!((2.0..=5.5).contains(&avg), "глубина {avg}");
}

#[test]
fn lowland_rivers_have_a_shallower_centre_than_gorges() {
    // По трём участкам 8×8 чанков на каждом из двух сидов. В готовых
    // сохранениях 26.3 у оси реки в среднем 7,88 и 20,44 блока воды.
    let lowland = [[(-32, 0), (-72, -16), (24, 24)], [(40, 0), (112, -32), (56, 80)]];
    let (n, wet, depth) = shoreline_sample(lowland, |c| {
        c.weirdness.abs() < 0.018 && c.erosion > 0.0 && c.erosion < 0.35
            && (0.1..0.43).contains(&c.continent)
    });
    let average = f64::from(depth) / f64::from(n);
    assert!(n > 1200 && wet * 100 >= 98 * n && (6.0..=9.5).contains(&average),
        "равнина: вода {wet}/{n}, глубина {average}");

    let gorges = [[(-80, 16), (-56, 24), (-96, 40)], [(56, 48), (-32, -80), (-24, -56)]];
    let (n, wet, depth) = shoreline_sample(gorges, |c| {
        c.weirdness.abs() < 0.03 && c.erosion > -0.32 && c.erosion < -0.205
            && c.continent > -0.07 && c.continent < 0.45
    });
    let average = f64::from(depth) / f64::from(n);
    assert!(n > 800 && wet * 100 >= 98 * n && (15.0..=25.0).contains(&average),
        "ущелье: вода {wet}/{n}, глубина {average}");
}

#[test]
fn lowland_rivers_keep_their_shallow_edges() {
    // Вода в 715 из 946 точек. Средняя глубина с сухими берегами 2,55.
    let tiles = [[(-72, 0), (-72, -16), (24, 24)], [(40, 0), (64, 80), (56, -32)]];
    let (n, wet, depth) = shoreline_sample(tiles, |c| {
        c.weirdness.abs() > 0.039 && c.weirdness.abs() < 0.061
            && c.erosion > 0.0 && c.erosion < 0.35
            && (0.1..0.43).contains(&c.continent)
    });
    let share = f64::from(wet) / f64::from(n);
    let average = f64::from(depth) / f64::from(n);
    assert!(n > 900 && (0.6..=0.93).contains(&share), "вода {wet}/{n}");
    assert!((1.5..=3.7).contains(&average), "глубина {average}");
}

fn river_reach(
    terrain: &Terrain,
    (x0, z0): (i32, i32),
    start: (i32, i32),
) -> std::collections::HashSet<(i32, i32)> {
    let side = 9 * CHUNK_SIZE;
    let grid = terrain.relief_grid(x0, z0, x0 + side - 1, z0 + side - 1);
    let mut reached = std::collections::HashSet::new();
    let mut todo = vec![start];
    while let Some((x, z)) = todo.pop() {
        if !(x0..x0 + side).contains(&x) || !(z0..z0 + side).contains(&z)
            || grid.top(x, z) >= terrain::SEA || !reached.insert((x, z))
        {
            continue;
        }
        todo.extend([(x - 1, z), (x + 1, z), (x, z - 1), (x, z + 1)]);
    }
    reached
}

#[test]
fn river_passes_four_shoals_without_submerging_the_banks() {
    // У каждой пары в сохранении 26.3 путь проходит по воде в пределах
    // окна. Выход за границу и диагональный контакт за проход не считаем.
    let terrain = Terrain::new(SEEDS[0], Style::Vanilla).with_preview(true);
    let reached = river_reach(&terrain, (-80, -48), (-45, 3));
    for (x, z) in [(-45, 3), (-14, 17), (-60, 43), (-29, 10)] {
        assert!(reached.contains(&(x, z)) && reached.contains(&(x + 64, z)),
            "разрыв реки на пути от X {x} по Z {z}");
    }
    // Не даём пройти тесту за счёт затопления соседних склонов.
    assert!((6000..=9200).contains(&reached.len()), "площадь русла {}", reached.len());
}

#[test]
fn neighbouring_pools_keep_their_divide() {
    // Здесь на втором сиде в сохранении 26.3 глубина 2 и 5 блоков.
    // Две разные заводи сливались при одинаковой ширине русла на всей суше.
    let terrain = Terrain::new(SEEDS[1], Style::Vanilla).with_preview(true);
    let reached = river_reach(&terrain, (1808, -352), (1840, -304));
    assert!(!reached.is_empty());
    assert!(terrain.column_at(1904, -272).height < terrain::SEA);
    assert!(!reached.contains(&(1904, -272)));
}

#[test]
fn shoreline_crosses_four_chunks_at_the_axis() {
    // В сохранении 26.3 глубина в углах этих чанков 5–7 блоков.
    // Раньше гребень суши перекрывал здесь всю полосу воды.
    let terrain = Terrain::new(SEEDS[0], Style::Vanilla).with_preview(true);
    let z0 = 24 * CHUNK_SIZE;
    let grid = terrain.relief_grid(-CHUNK_SIZE, z0 - CHUNK_SIZE, CHUNK_SIZE - 1, z0 + CHUNK_SIZE - 1);
    for x in [-1, 0] {
        for z in [z0 - 1, z0] {
            let top = grid.top(x, z);
            assert_eq!(terrain.column_at(x, z).height, top, "{x} {z}");
            assert!((3..=10).contains(&(terrain::SEA - top)), "{x} {z}, дно {top}");
        }
    }
}

#[test]
fn ocean_floor_is_independent_of_the_neighbouring_grid() {
    let terrain = Terrain::new(SEEDS[0], Style::Vanilla).with_preview(true);
    let (x0, z0) = (181 * CHUNK_SIZE, -73 * CHUNK_SIZE);
    let both = terrain.relief_grid(x0 - CHUNK_SIZE, z0 - CHUNK_SIZE, x0 + 15, z0 + 15);
    for (x, z) in [(x0 - 1, z0), (x0, z0 - 1), (x0, z0), (x0 - 1, z0 - 1)] {
        let top = both.top(x, z);
        assert!(top < terrain::SEA);
        assert_eq!(terrain.column_at(x, z).height, top, "{x} {z}");
    }
}

#[test]
fn aquifer_floor_stops_at_the_overhang_without_sealing_the_passage() {
    for (x, z, floor) in [(260_i32, -344_i32, 58), (976, -150, 60)] {
        let terrain = Terrain::new(SEEDS[0], Style::Vanilla).with_preview(true);
        let col = terrain.column_at(x, z);
        assert!(col.height > terrain::SEA);
        let grid = terrain.relief_grid(x, z, x, z);
        let caves = terrain.cave_grid(x, z, x, z, col.height);
        assert!(grid.solid(x, floor, z) && !grid.solid(x, floor - 1, z));
        assert!(caves.hollow(x, floor, z, col.height - floor));
        let before_ores = terrain.block_with(
            &col, &caves, Some(&grid), (x, floor, z), true, col.height,
        );
        assert_eq!(crate::blocks::block_at_state(before_ores), Some("stone"));
        let generator = Generator::Normal(terrain);
        let chunk = Chunk::generated(&generator, x.div_euclid(CHUNK_SIZE), z.div_euclid(CHUNK_SIZE));
        let at = |y| chunk.block(x.rem_euclid(CHUNK_SIZE), y, z.rem_euclid(CHUNK_SIZE));
        for y in floor + 1..=terrain::SEA {
            assert_eq!(crate::blocks::block_at_state(at(y)), Some("water"), "{x} {y} {z}");
        }
        assert!(crate::blocks::full_cube(at(floor)), "нет дна на {x} {floor} {z}");
        for y in 56..floor {
            assert_eq!(at(y), AIR, "перекрыт проход на {x} {y} {z}");
        }
    }
}

#[test]
fn swamp_camp_path_stays_at_the_waterline() {
    let generator = Generator::Normal(Terrain::new(1_792_939_653_127_071_019, Style::Vanilla).with_preview(true));
    let (x, z) = (2009_i32, -886_i32);
    let chunk = Chunk::generated(&generator, x.div_euclid(CHUNK_SIZE), z.div_euclid(CHUNK_SIZE));
    let path = chunk.block(x.rem_euclid(CHUNK_SIZE), terrain::SEA, z.rem_euclid(CHUNK_SIZE));
    assert_eq!(crate::blocks::block_at_state(path), Some("dirt_path"));
}

#[test]
fn observer_reads_all_stages_without_changing_flat_chunk() {
    let ordinary = Chunk::generated(&Generator::Flat, 0, 0);
    let mut stages = Vec::new();
    let traced = Chunk::generated_observed(&Generator::Flat, 0, 0, |stage, chunk| {
        stages.push(stage);
        // Полное чтение внутри callback тоже не должно менять результат.
        let _ = (state_hash(chunk), biome_hash(chunk));
    });
    assert_eq!(stages, STAGES);
    assert_identical(&ordinary, &traced);
}

#[test]
fn profile_preserves_air_and_state_changes_on_same_block_name() {
    let mut chunk = Chunk::new();
    let water = crate::blocks::state_by_name("water").unwrap();
    chunk.put_generated(0, 0, 0, water, true);
    chunk.put_generated(0, 1, 0, water + 1, true);
    let runs = profile(&chunk, 0, 0);
    assert_eq!(runs, vec![[MIN_Y, -1, 0], [0, 0, water], [1, 1, water + 1], [2, MIN_Y + WORLD_HEIGHT - 1, 0]]);
    assert_eq!(crate::blocks::block_at_state(water), crate::blocks::block_at_state(water + 1));
}

#[test]
fn snapshot_names_preview_states_and_keeps_raw_id() {
    let mut chunk = Chunk::new();
    let slab = crate::gameplay_catalog::WHITE_SLAB_FIRST_STATE;
    let spike = Catalog::new(Profile::Preview26_3).default_state("sulfur_spike").unwrap().unwrap();
    for (y, state) in [(0, slab), (1, spike)] {
        assert!(crate::blocks::block_at_state(state).is_none());
        chunk.put_generated(0, y, 0, state, true);
    }
    let trace = snapshot("final", &chunk);
    for (run, state, name) in [(1, slab, "white_concrete_slab"), (2, spike, "sulfur_spike")] {
        let y = run - 1;
        assert_eq!(trace["state_names"][state.to_string().as_str()], json!(name));
        assert_eq!(trace["columns"][0]["runs"][run], json!([y, y, state]));
    }
    assert_eq!(trace["blockstates_sha256"], json!(state_hash(&chunk)));
}

#[test]
#[ignore]
fn worldgen_stage_trace_263_export() {
    assert_eq!(std::env::var("MCSA_A6_DENSITY").as_deref(), Ok("0"), "только обычный путь плотности");
    let path = std::env::var("MCSA_WORLDGEN_STAGE_OUTPUT").expect("MCSA_WORLDGEN_STAGE_OUTPUT");
    export_worldgen_stages(fs::File::create(path).unwrap(), &SEEDS, &CHUNKS);
}

// Локальная диагностика вокруг точки пролёта. Фиксированный набор CI выше не меняется.
#[test]
#[ignore]
fn worldgen_flight_263_trace_columns() {
    assert_eq!(std::env::var("MCSA_A6_DENSITY").as_deref(), Ok("0"), "только обычный путь плотности");
    let focus = std::env::var("MCSA_FLIGHT_FOCUS").expect("MCSA_FLIGHT_FOCUS=seed,x,z");
    let mut parts = focus.split(',');
    let seed: i64 = parts.next().unwrap().parse().expect("сид");
    let mut coordinate = || {
        let value: i32 = parts.next().unwrap().parse().expect("координата");
        assert!((-29_999_900..=29_999_900).contains(&value));
        value.div_euclid(CHUNK_SIZE)
    };
    let (cx, cz) = (coordinate(), coordinate());
    assert!(parts.next().is_none());
    let chunks: Vec<_> = (cx - 1..=cx + 1)
        .flat_map(|x| (cz - 1..=cz + 1).map(move |z| (x, z)))
        .collect();
    let path = std::env::var("MCSA_FLIGHT_TRACE").expect("MCSA_FLIGHT_TRACE");
    export_worldgen_stages(fs::File::create_new(path).unwrap(), &[seed], &chunks);
}

fn export_worldgen_stages(file: fs::File, seeds: &[i64], chunks: &[(i32, i32)]) {
    let mut out = flate2::write::GzEncoder::new(file, flate2::Compression::fast());
    for &seed in seeds {
        for &(cx, cz) in chunks {
            let generator = Generator::Normal(Terrain::new(seed, Style::Vanilla).with_preview(true));
            let ordinary = Chunk::generated(&generator, cx, cz);
            let mut stages = Vec::new();
            let mut rows = Vec::new();
            let mut early_stages = Vec::new();
            let base = Chunk::underground_generated_observed(&generator, cx, cz, |stage, chunk| {
                early_stages.push(stage);
                rows.push(snapshot(stage, chunk));
            });
            assert_eq!(early_stages, EARLY_STAGES);
            assert_identical(&underground::base_chunk(&generator, cx, cz), &base);
            let traced = Chunk::generated_observed(&generator, cx, cz, |stage, chunk| {
                if stage == "base_underground" {
                    assert_identical(&base, chunk);
                }
                stages.push(stage);
                rows.push(snapshot(stage, chunk));
            });
            assert_eq!(stages, STAGES);
            assert_identical(&ordinary, &traced);
            let Generator::Normal(terrain) = &generator else { unreachable!() };
            let from_x = cx * CHUNK_SIZE - 1;
            let from_z = cz * CHUNK_SIZE - 1;
            let grid = terrain.relief_grid(from_x, from_z, from_x + CHUNK_SIZE + 1, from_z + CHUNK_SIZE + 1);
            let mut columns = Vec::new();
            for x in cx * CHUNK_SIZE..(cx + 1) * CHUNK_SIZE {
                for z in cz * CHUNK_SIZE..(cz + 1) * CHUNK_SIZE {
                    let climate = terrain.climate_at(x, z);
                    columns.push(json!({"column": [x, z], "grid_top": grid.top(x, z),
                        "relief_surface_cap_wobble_rugged": terrain.stage_trace_relief(x, z),
                        "climate_continent_erosion_weirdness_temperature_humidity": [climate.continent, climate.erosion,
                            climate.weirdness, climate.temperature, climate.humidity]}));
                }
            }
            serde_json::to_writer(&mut out, &json!({"schema": 3, "version": "26.3", "seed": seed,
                "chunk": [cx, cz], "density_router": false, "holdout": SEEDS[2..].contains(&seed),
                "identity": {"equal_blockstates": true, "equal_biomes": true,
                    "compared_blockstates": WORLD_HEIGHT * CHUNK_SIZE * CHUNK_SIZE,
                    "compared_biomes": ordinary.biomes.len(), "ordinary_blockstates_sha256": state_hash(&ordinary),
                    "ordinary_biome_ids_sha256": biome_hash(&ordinary)},
                "diagnostic_columns": columns, "stages": rows})).unwrap();
            writeln!(out).unwrap();
        }
    }
    out.finish().unwrap();
}
