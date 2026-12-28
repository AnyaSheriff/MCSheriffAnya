// Регрессии по координатам мира владельца; снимки генерируются только в tmp.
use super::*;

const SEED: i64 = 1_792_932_773_345_722_119;

#[test]
#[ignore]
fn export_terrain_263_regression() {
    let out = std::env::var("TERRAIN_263_OUTPUT").expect("TERRAIN_263_OUTPUT");
    let plan: serde_json::Value = serde_json::from_str(include_str!("../../testdata/world-profile/terrain-26.3-plan.json")).unwrap();
    let generator = Generator::Normal(Terrain::new(SEED, Style::Vanilla).with_preview(true));
    for pair in plan["chunks"].as_array().unwrap() {
        let (cx, cz) = (pair[0].as_i64().unwrap() as i32, pair[1].as_i64().unwrap() as i32);
        let chunk = Chunk::generated(&generator, cx, cz);
        region::write(std::path::Path::new(&out), cx, cz, &chunk.to_bytes()).unwrap();
    }
}

#[test]
fn random_section_mask_does_not_survive_chunk_replacement() {
    let mut world = World::in_memory();
    world.ensure(0, 0);
    let revision = world.chunk_revision(0, 0).unwrap();
    world.random_sections.insert((0, 0), (revision, 0));
    let mut chunk = Chunk::new();
    chunk.put_generated(0, 64, 0, crate::blocks::state_by_name("grass_block").unwrap(), true);
    chunk.put_generated(0, 65, 0, crate::blocks::state_by_name("stone").unwrap(), true);
    let chunk = Chunk::from_bytes(&chunk.to_bytes()).expect("загрузка сохранённого чанка");
    world.insert_chunk(0, 0, chunk, true, &[]);
    assert!(!world.random_sections.contains_key(&(0, 0)));
    let start = world.watch_events(0);
    for _ in 0..16 { crate::farming::random_ticks(&mut world, &[(0, 0)], 0, 4096); }
    assert_eq!(crate::blocks::block_at_state(world.get_block(0, 64, 0)), Some("dirt"));
    let (events, _) = world.events_since(start, 0);
    assert!(events.iter().any(|event| matches!(event, WorldEvent::Change(change)
        if (change.x, change.y, change.z) == (0, 64, 0)
            && crate::blocks::block_at_state(change.state) == Some("dirt"))));
}

#[test]
fn reported_cliff_is_continuous_and_independent_of_chunk_order() {
    let generator = Generator::Normal(Terrain::new(SEED, Style::Vanilla).with_preview(true));
    let Generator::Normal(terrain) = &generator else { unreachable!() };
    let grid = terrain.relief_grid(1088, -512, 1151, -449);
    let jump = (grid.top(1117, -477) - grid.top(1117, -476)).abs();
    assert!(jump <= 7, "прежний перепад 18, сейчас {jump}");
    let places = [(69, -30), (70, -30), (69, -31), (70, -31)];
    let first: Vec<_> = places.iter().map(|&(cx, cz)| Chunk::generated(&generator, cx, cz)).collect();
    // Другой профиль с тем же семенем не должен отравить кэши высот/чанков.
    let old = Generator::Normal(Terrain::new(SEED, Style::Vanilla));
    for &(cx, cz) in &places { let _ = Chunk::generated(&old, cx, cz); }
    for (i, &(cx, cz)) in places.iter().enumerate().rev() {
        let again = Chunk::generated(&generator, cx, cz);
        assert_eq!(first[i].sections, again.sections, "порядок чанков ({cx},{cz})");
        for x in 0..16 { for z in 0..16 {
            assert_eq!(terrain.column_at(cx * 16 + x, cz * 16 + z).height,
                grid.top(cx * 16 + x, cz * 16 + z));
        } }
    }
}

#[test]
fn village_floors_do_not_bury_grass() {
    let terrain = Terrain::new(SEED, Style::Vanilla).with_preview(true);
    // Координаты биомов меняются с фазами климата: пол проверяется у
    // действительной деревни, а не на месте прежнего старта.
    let (cx,cz) = village::nearest(&terrain,village::Kind::Plains,0,0,8).expect("равнинная деревня");
    let generator = Generator::Normal(terrain);
    let mut floors = 0;
    for (cx, cz) in [(cx,cz),(cx+1,cz),(cx,cz+1),(cx+1,cz+1)] {
        let chunk = Chunk::generated(&generator, cx, cz);
        for x in 0..16 { for z in 0..16 { for y in 40..160 {
            if matches!(crate::blocks::block_at_state(chunk.block(x, y + 1, z)), Some("dirt_path" | "farmland" | "dirt" | "stone")) {
                floors += 1;
                assert_ne!(crate::blocks::block_at_state(chunk.block(x, y, z)), Some("grass_block"), "под полом ({},{y},{})",cx*16+x,cz*16+z);
            }
        } } }
    }
    assert!(floors > 20, "пустая выборка пола {floors}");
}

#[test]
fn high_forest_keeps_its_soil_across_the_old_stone_cutoff() {
    use terrain::Biome;
    let terrain = Terrain::new(SEED, Style::Vanilla).with_preview(true);
    let old = Terrain::new(SEED, Style::Vanilla);
    let plateau = Column { biome: Biome::SavannaPlateau, ..Column::flat(132) };
    assert_eq!(old.surface(&plateau, -1320, 132, 2190, 0), None);
    let cliff = Column { biome: Biome::WindsweptSavanna, ..plateau };
    assert_eq!(terrain.surface(&cliff, -1320, 132, 2190, 0), None);
    let cold = Column { biome: Biome::Taiga, ..Column::flat(180) };
    let x = (-128..128).find(|&x| terrain.snow_falls(&cold, x, 181, 0)).unwrap();
    assert_eq!(terrain.surface(&cold, x, 180, 0, 0), Some("grass_block[snowy=true]"));
    for biome in [Biome::Forest, Biome::DarkForest, Biome::Taiga, Biome::SparseJungle, Biome::Plains,
                  Biome::Savanna, Biome::SavannaPlateau, Biome::PaleGarden] {
        for height in [112, 113, 114, 132] {
            for steep in [false, true] {
                let col = Column { biome, steep, ..Column::flat(height) };
                for (depth, expected) in [(0, Some("grass_block")), (1, Some("dirt")),
                    (2, Some("dirt")), (3, Some("dirt")), (4, None)] {
                    let cliff = steep && height > 112
                        && matches!(biome, Biome::Savanna | Biome::SavannaPlateau | Biome::PaleGarden);
                    assert_eq!(terrain.surface(&col, -1320, height - depth, 2190, depth),
                        if cliff { None } else { expected }, "{col:?}");
                }
                if height > 113 {
                    assert_eq!(old.surface(&col, -1320, height, 2190, 0), None);
                }
                let peak = Column { biome: Biome::StonyPeaks, ..col };
                assert!(matches!(terrain.surface(&peak, -1320, height, 2190, 0), None | Some("calcite")));
            }
        }
    }
}

#[test]
fn forest_soil_runs_across_the_chunk_border_beside_stony_peaks() {
    let generator = Generator::Normal(Terrain::new(SEED, Style::Vanilla).with_preview(true));
    // В 0.2.12-alpha по обе стороны границы на Y=121 был голый камень.
    for (cx, x) in [(-86, 15), (-85, 0)] {
        let chunk = Chunk::generated(&generator, cx, 133);
        assert_eq!(crate::blocks::block_at_state(chunk.block(x, 121, 12)), Some("grass_block"));
        for y in 118..=120 {
            assert_eq!(crate::blocks::block_at_state(chunk.block(x, y, 12)), Some("dirt"));
        }
    }
}

#[test]
fn humid_hills_keep_ledges_but_reduce_abrupt_drops_for_new_worlds() {
    for (seed, cx, cz, side) in [(SEED, 17, -51, 9), (1_792_939_653_127_071_019, -587, 624, 11)] {
        let fresh = Terrain::new(seed, Style::Vanilla).with_preview(true);
        let mut previous = Terrain::new(seed, Style::Vanilla).with_preview(true);
        previous.hills = terrain::Hills::Legacy;
        let (x0, z0) = (cx * 16, cz * 16);
        let (x1, z1) = (x0 + side * 16 - 1, z0 + side * 16 - 1);
        let sample = |t: &Terrain| {
            let grid = t.relief_grid(x0, z0, x1, z1);
            let mut count = 0;
            let mut peak = MIN_Y;
            for z in z0..=z1 {
                for x in x0..=x1 {
                    let y = grid.top(x, z);
                    peak = peak.max(y);
                    if x > x0 && (grid.top(x - 1, z) - y).abs() >= 8 { count += 1; }
                    if z > z0 && (grid.top(x, z - 1) - y).abs() >= 8 { count += 1; }
                }
            }
            (peak, count)
        };
        let (_, old) = sample(&previous);
        let (peak, new) = sample(&fresh);
        assert!(new > 50 && new * 4 < old * 3, "{cx},{cz}: {old} → {new}");
        assert_eq!(sample(&previous).1, old);
        // У широкого гребня выше вершина, но меньше обрывов, чем при первом сглаживании.
        previous.hills = terrain::Hills::Gentle;
        let (low, cliffs) = sample(&previous);
        assert!(peak > low && new <= cliffs, "{cx},{cz}: высота {low} → {peak}, обрывы {cliffs} → {new}");
    }
}

#[test]
fn windswept_ridge_keeps_cliffs_without_a_wall_of_spires() {
    let terrain = Terrain::new(SEED, Style::Vanilla).with_preview(true);
    // В сохранении 26.3 у этого хребта максимум 129 и 759 перепадов
    // на 8 блоков среди горизонтальных пар. Допуск включает входы в пещеры.
    let (left, north, right, south) = (7 * 16, -39 * 16, 20 * 16 - 1, -26 * 16 - 1);
    let grid = terrain.relief_grid(left, north, right, south);
    let mut peak = MIN_Y;
    let mut jumps = 0;
    for z in north..=south {
        for x in left..=right {
            let h = grid.top(x, z);
            peak = peak.max(h);
            if x > left && (h - grid.top(x - 1, z)).abs() >= 8 { jumps += 1; }
            if z > north && (h - grid.top(x, z - 1)).abs() >= 8 { jumps += 1; }
        }
    }
    assert!((105..=155).contains(&peak), "вершина {peak}");
    assert!((300..=1600).contains(&jumps), "перепады {jumps}");
    for (x, z) in [(127, -545), (128, -545), (127, -544), (128, -544)] {
        assert_eq!(terrain.column_at(x, z).height, grid.top(x, z));
    }
}

#[test]
fn steep_grove_keeps_snow_and_soil_beside_exposed_peaks() {
    use terrain::Biome;
    let terrain = Terrain::new(SEED, Style::Vanilla).with_preview(true);
    let old = Terrain::new(SEED, Style::Vanilla);
    let grove = Column { biome: Biome::Grove, steep: true, ..Column::flat(130) };
    let crag = Column { biome: Biome::JaggedPeaks, ..grove };
    let mut bare = 0;
    let mut soil = [0; 5];
    for x in (-128..128).step_by(4) {
        for z in (-128..128).step_by(4) {
            assert_eq!(old.surface(&grove, x, 130, z, 0), None);
            assert_eq!(terrain.surface(&crag, x, 130, z, 0), None);
            match terrain.surface(&grove, x, 130, z, 0) {
                None => {
                    bare += 1;
                    assert_eq!(terrain.surface(&grove, x, 129, z, 1), None);
                }
                Some("snow_block" | "powder_snow") => {
                    let mut layers = 0;
                    for depth in 1..=5 {
                        if let Some(block) = terrain.surface(&grove, x, 130 - depth, z, depth) {
                            assert_eq!(block, "dirt");
                            layers += 1;
                            assert_eq!(depth, layers, "разрыв слоя земли");
                        }
                    }
                    soil[layers as usize] += 1;
                }
                other => panic!("покров рощи {other:?}"),
            }
        }
    }
    assert!((120..=730).contains(&bare), "голый камень {bare}/4096");
    assert_eq!(soil[0], 0);
    assert!(soil[1..].iter().all(|count| *count > 0), "земля {soil:?}");
}

#[test]
fn frozen_peak_exposes_more_packed_ice_on_steep_slopes() {
    use terrain::Biome;
    let terrain = Terrain::new(SEED, Style::Vanilla).with_preview(true);
    let mut ice = [0; 2];
    for steep in [false, true] {
        let col = Column { biome: Biome::FrozenPeaks, steep, ..Column::flat(150) };
        for x in (-128..128).step_by(4) {
            for z in (-128..128).step_by(4) {
                let top = terrain.surface(&col, x, 150, z, 0);
                assert!(matches!(top, Some("snow_block" | "ice" | "packed_ice")));
                ice[usize::from(steep)] += i32::from(top == Some("packed_ice"));
                assert_eq!(terrain.surface(&col, x, 149, z, 1), Some("packed_ice"));
                assert_eq!(terrain.surface(&col, x, 145, z, 5), None);
            }
        }
    }
    assert!((1300..=2500).contains(&ice[0]), "{ice:?}");
    assert!((2850..=3800).contains(&ice[1]), "{ice:?}");
}

#[test]
fn preview_emerald_uses_each_destination_biome_cell() {
    let stone = terrain::block_named("stone");
    let meadow = terrain::Biome::Meadow.number() as BiomeId;
    let cave = terrain::Biome::LushCaves.number() as BiomeId;
    let mut matched = [0; 2];

    for (cx, cz) in [(-1, 0), (0, 0)] {
        let terrain = Terrain::new(42, Style::Vanilla).with_preview(true);
        let mut chunk = Chunk::new();
        chunk.biomes.fill(cave);
        let mut positions = std::collections::BTreeMap::new();
        for (x, y, z, placement) in terrain.ore_blocks_in(cx, cz, MIN_Y + WORLD_HEIGHT - 1) {
            let only_emerald = positions.entry((x.rem_euclid(CHUNK_SIZE), y, z.rem_euclid(CHUNK_SIZE)))
                .or_insert(true);
            *only_emerald &= placement.block == "emerald_ore";
        }

        // Камень есть только там, где другие руды на блок не претендуют.
        // Клетки одного столбца меняют биом на границе слоя в четыре блока.
        let mut candidates = Vec::new();
        for ((x, y, z), only_emerald) in positions {
            if !only_emerald {
                continue;
            }
            let layer = ((y - MIN_Y) / 4) as usize;
            let in_mountain = layer.is_multiple_of(2);
            if in_mountain {
                chunk.biomes[biome_cell(layer, (x / 4) as usize, (z / 4) as usize)] = meadow;
            }
            chunk.put_generated(x, y, z, stone, true);
            candidates.push((x, y, z, in_mountain));
        }

        Generator::Normal(terrain).lay_ores(&mut chunk, cx, cz);
        for (x, y, z, in_mountain) in candidates {
            let expected = if in_mountain { "emerald_ore" } else { "stone" };
            assert_eq!(crate::blocks::block_at_state(chunk.block(x, y, z)), Some(expected));
            matched[usize::from(in_mountain)] += 1;
        }
    }

    assert!(matched.iter().all(|count| *count > 0), "{matched:?}");
}
