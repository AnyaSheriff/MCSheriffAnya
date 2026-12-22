//! Пятна на мелководье 26.3. В срезах сохранённых миров песок, гравий
//! и глина образуют округлые участки, обрезанные склоном. Размеры и число
//! попыток подобраны по ширине пятен и частоте смены материала [проверить].

use super::terrain::{Biome, Column, SEA};
use super::underground::hash;
use super::{AIR, CHUNK_SIZE, Chunk, MIN_Y};

const SHALLOW_FLOOR: i32 = SEA - 10;

pub(super) fn shallow(height: i32) -> bool {
    (SHALLOW_FLOOR..SEA).contains(&height)
}

fn state(name: &str) -> i32 {
    crate::blocks::state_by_name(name).expect("материал дна есть в таблице")
}

/// У сухого хода под водой последний блок сыпучего слоя служит
/// потолком. Закрепляем его породой, сохраняя высоту дна и весь просвет.
/// https://minecraft.wiki/w/Falling_Block — «block below is replaceable».
/// Затопленные полости оставляем как есть. Их связь с морем [проверить].
pub(super) fn support_bed(chunk: &mut Chunk, height: impl Fn(i32, i32) -> i32) {
    let (sand, gravel) = (state("sand"), state("gravel"));
    let (sandstone, stone) = (state("sandstone"), state("stone"));
    let cave_air = state("cave_air");
    let loose = |block| block == gravel || block == sand;

    for x in 0..CHUNK_SIZE {
        for z in 0..CHUNK_SIZE {
            let top = height(x, z);
            if !(MIN_Y + 1..SEA).contains(&top) {
                continue;
            }

            let mut bottom = top;
            let mut material = chunk.block(x, top, z);
            while loose(material) && bottom > MIN_Y {
                let below = chunk.block(x, bottom - 1, z);
                if (below == AIR || below == cave_air)
                    && super::terrain::supports_sea(chunk, x, top, z)
                {
                    let rock = if material == sand { sandstone } else { stone };
                    chunk.put_generated(x, bottom, z, rock, true);
                    break;
                }
                bottom -= 1;
                material = below;
            }
        }
    }
}

fn river(biome: Biome) -> bool {
    matches!(biome, Biome::River | Biome::FrozenRiver)
}

/// Координаты центра относительно чанка, который сейчас заполняем.
#[derive(Clone, Copy)]
struct Patch {
    x: i32,
    z: i32,
    radius: i32,
    half_height: i32,
    block: i32,
    river_spread: bool,
}

impl Patch {
    fn intersects(&self) -> bool {
        let dx = self.x - self.x.clamp(0, CHUNK_SIZE - 1);
        let dz = self.z - self.z.clamp(0, CHUNK_SIZE - 1);
        // Пока биом центра неизвестен, учитываем и внешний блок речного пятна.
        let reach = self.radius + i32::from(self.river_spread);
        dx * dx + dz * dz <= reach * reach
    }

    /// В среднем по двум срезам 26.3 на затопленной суше 3–4 отдельных
    /// круга песка на 10 000 блоков мелководья. Три независимых центра давали
    /// около десяти. Приближаем третье пятно к первому. Узкое русло оставляем
    /// с собственным центром, иначе песок часто уходит на берег [проверить].
    fn near_first(
        self, first: (i32, i32), bits: u64, column: &impl Fn(i32, i32) -> Column,
    ) -> Option<(Self, Column)> {
        let small = 2 + ((bits >> 8) % 3) as i32;
        let mut next = Self {
            x: first.0 + ((bits & 255) % 9) as i32 - 4,
            z: first.1 + (((bits >> 16) & 255) % 9) as i32 - 4,
            radius: self.radius.max(small),
            ..self
        };
        // Результат выбора одинаков по обе стороны шва, даже когда
        // до текущего чанка достаёт только один из двух вариантов.
        let here = self.intersects();
        let nearby = next.intersects();
        if !here && !nearby {
            return None;
        }
        let origin = column(self.x, self.z);
        if river(origin.biome) {
            return here.then_some((self, origin));
        }
        if !nearby {
            return None;
        }
        let bank = column(next.x, next.z);
        next.radius = if bank.biome.is_ocean() || river(bank.biome) { self.radius } else { small };
        next.intersects().then_some((next, bank))
    }

    fn place(
        &self, chunk: &mut Chunk, origin: Column, column: &impl Fn(i32, i32) -> Column, dirt: i32, clay: i32,
    ) {
        let center = origin.height;
        let in_river = self.river_spread && river(origin.biome);
        let river_sand = in_river && self.block != clay;
        // На глубокой кромке песок заходит на полку сбоку. В мелком русле
        // он тянется вниз по склону и сохраняет пятна радиусом два блока.
        let radius = self.radius + i32::from(in_river && (!river_sand || center <= SEA - 9));

        // Центр по высоте — первый блок воды. На спуске пятно тоньше,
        // на подъёме толще. Оно не перепрыгивает на другую полку.
        let low = center + 1 - self.half_height;
        let downhill = low - i32::from(river_sand);
        let high = center + 1 + self.half_height;
        // Центр в русле бывает глубже самой отмели. В таком случае остаётся
        // только верхний край пятна, до которого дотянулся склон [проверить].
        let reach = if in_river { high } else { center };
        if center >= SEA || reach < SHALLOW_FLOOR {
            return;
        }
        let span = |v: i32| (v - radius).max(0)..=(v + radius).min(CHUNK_SIZE - 1);
        for z in span(self.z) {
            for x in span(self.x) {
                let (dx, dz) = (x - self.x, z - self.z);
                if dx * dx + dz * dz > radius * radius {
                    continue;
                }
                let floor = column(x, z);
                let bottom = downhill - i32::from(in_river && floor.height <= SEA - 8);
                if !shallow(floor.height) || !(bottom..=high).contains(&floor.height) {
                    continue;
                }
                if matches!(floor.biome, Biome::Swamp | Biome::MangroveSwamp) && self.block != clay {
                    continue;
                }
                // Только непрерывный слой земли. Сохраняем камень, ил,
                // песчаник и уже отложенные материалы.
                for y in (low.min(floor.height)..=floor.height).rev() {
                    if chunk.block(x, y, z) != dirt {
                        break;
                    }
                    chunk.put_generated(x, y, z, self.block, true);
                }
            }
        }
    }
}

/// Каждый чанк видит одни и те же центры с обеих сторон границы. Максимальный
/// радиус 7 плюс смещение 4 меньше ширины чанка. Хватает восьми соседей.
pub(super) fn deposit(
    chunk: &mut Chunk, seed: i64, chunk_x: i32, chunk_z: i32,
    column: impl Fn(i32, i32) -> Column,
) {
    let (sand, clay, gravel, dirt) = (state("sand"), state("clay"), state("gravel"), state("dirt"));
    let sand_patch = (sand, 2, 6, 2);
    let patches = [sand_patch, sand_patch, sand_patch, (clay, 1, 3, 1), (gravel, 2, 5, 2)];
    // Общий порядок материалов важен там, где пересеклись пятна разных чанков.
    for (slot, (block, min_radius, max_radius, half_height)) in patches.into_iter().enumerate() {
        for dx in -1..=1 {
            for dz in -1..=1 {
                let draw = |i: u64| hash(seed as u64, chunk_x + dx, 0, chunk_z + dz, 0x052a_b200 + i);
                let center = |v: u64| (
                    dx * CHUNK_SIZE + (v & 15) as i32,
                    dz * CHUNK_SIZE + ((v >> 4) & 15) as i32,
                );
                let bits = draw(slot as u64);
                let (x, z) = center(bits);
                let patch = Patch {
                    x,
                    z,
                    radius: (min_radius + (bits >> 8) % (max_radius - min_radius + 1)) as i32,
                    half_height,
                    block,
                    river_spread: block != gravel,
                };
                let target = if slot == 2 {
                    patch.near_first(center(draw(0)), bits, &column)
                } else {
                    patch.intersects().then(|| (patch, column(x, z)))
                };
                if let Some((patch, origin)) = target {
                    patch.place(chunk, origin, &column, dirt, clay);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shelf(height: impl Fn(i32) -> i32) -> Chunk {
        let mut chunk = Chunk::new();
        let (water, dirt) = (state("water"), state("dirt"));
        for x in 0..CHUNK_SIZE {
            for z in 0..CHUNK_SIZE {
                let top = height(x);
                for y in top - 4..=SEA {
                    chunk.put_generated(x, y, z, if y > top { water } else { dirt }, true);
                }
            }
        }
        chunk
    }

    #[test]
    fn loose_seabed_keeps_a_rock_ceiling_without_filling_the_tunnel() {
        let (sand, gravel) = (state("sand"), state("gravel"));
        let (water, ice) = (state("water"), state("ice"));
        let mut chunk = Chunk::new();
        // Один и тот же случай у четырёх краёв чанка. На двух краях
        // верхний слой воды замёрз, под остальными открытое море.
        for (x, z) in [(0, 0), (0, 15), (15, 0), (15, 15)] {
            chunk.put_generated(x, SEA, z, if x == 0 { ice } else { water }, true);
            chunk.put_generated(x, SEA - 1, z, water, true);
            if z == 0 {
                chunk.put_generated(x, SEA - 2, z, sand, true);
                chunk.put_generated(x, SEA - 3, z, gravel, true);
                chunk.put_generated(x, SEA - 4, z, sand, true);
            } else {
                chunk.put_generated(x, SEA - 2, z, gravel, true);
                for y in SEA - 4..SEA - 2 {
                    chunk.put_generated(x, y, z, state("cave_air"), true);
                }
            }
        }

        for _ in 0..2 {
            support_bed(&mut chunk, |_, _| SEA - 2);
            for x in [0, 15] {
                for z in [0, 15] {
                    assert_eq!(chunk.block(x, SEA, z), if x == 0 { ice } else { water });
                    assert_eq!(chunk.block(x, SEA - 1, z), water);
                }
                assert_eq!(chunk.block(x, SEA - 2, 0), sand);
                assert_eq!(chunk.block(x, SEA - 3, 0), gravel);
                assert_eq!(chunk.block(x, SEA - 4, 0), state("sandstone"));
                assert_eq!(chunk.block(x, SEA - 5, 0), AIR);
                assert_eq!(chunk.block(x, SEA - 2, 15), state("stone"));
                for y in SEA - 4..SEA - 2 {
                    assert_eq!(chunk.block(x, y, 15), state("cave_air"));
                }
            }
        }
    }

    #[test]
    fn seabed_support_skips_land_pools_solid_strata_and_flooded_caves() {
        let (sand, water) = (state("sand"), state("water"));
        let mut chunk = Chunk::new();
        for x in 0..5 {
            chunk.put_generated(x, SEA - 2, 0, sand, true);
            if x > 0 { chunk.put_generated(x, SEA - 1, 0, water, true); }
            if x > 1 { chunk.put_generated(x, SEA, 0, water, true); }
        }
        chunk.put_generated(2, SEA - 3, 0, state("dirt"), true);
        chunk.put_generated(3, SEA - 3, 0, water, true);
        chunk.put_generated(4, SEA - 1, 0, state("clay"), true);
        chunk.put_generated(5, SEA, 0, sand, true);
        chunk.put_generated(6, MIN_Y, 0, sand, true);
        let before = chunk.clone();
        support_bed(&mut chunk, |x, _| match x {
            5 => SEA,
            6 => MIN_Y,
            _ => SEA - 2,
        });
        for x in 0..7 {
            for y in MIN_Y..=SEA {
                assert_eq!(chunk.block(x, y, 0), before.block(x, y, 0));
            }
        }
    }

    #[test]
    fn deposits_end_at_waterline_and_follow_the_local_slope() {
        let (dirt, sand, clay) = (state("dirt"), state("sand"), state("clay"));
        let height = |x| match x {
            4 => SEA,
            5 => 55,
            6 => 56,
            8 => 58,
            _ => 57,
        };
        let mut chunk = shelf(height);
        let patch = Patch { x: 7, z: 7, radius: 4, half_height: 2, block: sand, river_spread: true };
        chunk.put_generated(8, 57, 7, state("stone"), true);
        let column = |x, _| Column::flat(height(x));
        patch.place(&mut chunk, column(7, 7), &column, dirt, clay);
        for (x, y, block) in [
            (4, SEA, dirt), (5, 55, dirt), (6, 56, sand), (6, 57, state("water")),
            (7, 57, sand), (7, 56, sand), (7, 55, dirt),
            (8, 58, sand), (8, 57, state("stone")), (8, 56, dirt),
            (11, 57, sand), (12, 57, dirt),
        ] {
            assert_eq!(chunk.block(x, y, 7), block, "x={x}, y={y}");
        }
        assert_eq!(chunk.block(11, 57, 8), dirt, "за пределом круга");
    }

    #[test]
    fn river_deposits_can_reach_a_shelf_from_the_next_chunk() {
        let (sand, dirt, clay) = (state("sand"), state("dirt"), state("clay"));
        let patch = Patch { x: -4, z: 3, radius: 3, half_height: 2, block: sand, river_spread: true };
        assert!(patch.intersects());
        let slope = |x| if x < 0 { SEA - 11 } else { SEA - 9 };
        for biome in [Biome::River, Biome::FrozenRiver, Biome::ColdOcean] {
            let mut chunk = shelf(slope);
            let column = |x, _| Column { biome, ..Column::flat(slope(x)) };
            patch.place(&mut chunk, column(-4, 3), &column, dirt, clay);
            let here = chunk.block(0, SEA - 9, 3);
            assert_eq!(here, if biome == Biome::ColdOcean { dirt } else { sand });
            assert_eq!(chunk.block(0, SEA - 9, 4), dirt);
            assert_eq!(chunk.block(0, SEA - 8, 3), state("water"));
        }
        let mut chunk = shelf(|_| SEA - 11);
        let column = |_, _| Column { biome: Biome::River, ..Column::flat(SEA - 11) };
        patch.place(&mut chunk, column(-4, 3), &column, dirt, clay);
        assert_eq!(chunk.block(0, SEA - 11, 3), dirt);
    }

    #[test]
    fn shallow_river_sand_follows_the_bed_without_thickening_the_layer() {
        let (sand, dirt, clay) = (state("sand"), state("dirt"), state("clay"));
        let patch = Patch { x: 7, z: 7, radius: 2, half_height: 2, block: sand, river_spread: true };
        let h = SEA - 4;
        let slope = |x| match x { 8 => h - 2, 9 => h - 3, _ => h };
        for biome in [Biome::River, Biome::FrozenRiver, Biome::Plains] {
            let mut chunk = shelf(slope);
            let column = |x, _| Column { biome, ..Column::flat(slope(x)) };
            patch.place(&mut chunk, column(7, 7), &column, dirt, clay);
            assert_eq!(chunk.block(8, h - 2, 7), if biome == Biome::Plains { dirt } else { sand });
            assert_eq!(chunk.block(8, h - 3, 7), dirt);
            assert_eq!(chunk.block(9, h - 3, 7), dirt);
            assert_eq!(chunk.block(7, h - 2, 7), dirt);
            assert_eq!(chunk.block(7, h, 9), sand);
            assert_eq!(chunk.block(7, h, 10), dirt);
        }
    }

    #[test]
    fn nearby_sand_checks_both_centres_before_clipping() {
        let patch = Patch {
            x: -13, z: 6, radius: 2, half_height: 2, block: state("sand"), river_spread: true,
        };
        // Обычное пятно радиуса 2 не достаёт до чанка. У смещённого
        // радиус 4, край проходит ровно через (0, 6).
        let bits = (5 << 8) | 4;
        let at = |_, _| Column::flat(58);
        let (tip, _) = patch.near_first((-4, 10), bits, &at).unwrap();
        assert_eq!((tip.x, tip.z, tip.radius), (-4, 6, 4));
        let channel = |x, _| {
            assert_eq!(x, -13, "центр в русле должен оставаться на месте");
            Column { biome: Biome::River, ..Column::flat(58) }
        };
        assert!(patch.near_first((-4, 10), bits, &channel).is_none());
        let far = |_, _| -> Column { panic!("оба варианта за пределами чанка") };
        assert!(patch.near_first((-13, 10), bits, &far).is_none());
    }

    #[test]
    fn sand_lobe_crosses_a_negative_chunk_corner() {
        // При этом сиде первое пятно чанка (-1, -1) лежит в (-4, -1).
        // Смещённая часть с центром (0, 1) попадает во все четыре чанка.
        let sand = state("sand");
        for (biome, radius) in [(Biome::Plains, 4), (Biome::ColdOcean, 5)] {
            for (cx, cz) in [(0, 0), (-1, 0), (0, -1), (-1, -1)] {
                let mut chunk = shelf(|_| 58);
                deposit(&mut chunk, 9278, cx, cz, |_, _| Column { biome, ..Column::flat(58) });
                for x in 0..CHUNK_SIZE {
                    for z in 0..CHUNK_SIZE {
                        let (wx, wz) = (cx * CHUNK_SIZE + x, cz * CHUNK_SIZE + z);
                        if (-1..=5).contains(&wx) && (-4..=6).contains(&wz) {
                            let inside = wx * wx + (wz - 1).pow(2) <= radius * radius;
                            assert_eq!(chunk.block(x, 58, z) == sand, inside, "{biome:?} ({wx}, {wz})");
                        }
                    }
                }
            }
        }
    }

    fn flat_patch(seed: i64, cx: i32, cz: i32) -> Vec<i32> {
        let mut chunk = shelf(|_| 58);
        deposit(&mut chunk, seed, cx, cz, |_, _| Column::flat(58));
        let mut result = Vec::new();
        for z in 0..CHUNK_SIZE {
            for x in 0..CHUNK_SIZE {
                result.push(chunk.block(x, 58, z));
            }
        }
        result
    }

    #[test]
    fn patches_are_repeatable_and_cross_negative_chunk_boundaries() {
        let seed = 100_554_032_945_340;
        let first = flat_patch(seed, -1, -1);
        assert_ne!(first, flat_patch(seed + 1, -1, -1));
        const SIDE: usize = 128;
        let mut map = vec![0; SIDE * SIDE];
        for cx in -4..4 {
            for cz in -4..4 {
                let blocks = flat_patch(seed, cx, cz);
                let offset = ((cz + 4) as usize * SIDE + (cx + 4) as usize) * 16;
                let (rows, rest) = blocks.as_chunks::<16>();
                assert!(rest.is_empty());
                for (z, row) in rows.iter().enumerate() {
                    let start = offset + z * SIDE;
                    map[start..start + 16].copy_from_slice(row);
                }
            }
        }
        assert_eq!(first, flat_patch(seed, -1, -1));
        for (name, range) in [("sand", 35..=45), ("dirt", 40..=55), ("clay", 1..=8), ("gravel", 3..=15)] {
            let block = state(name);
            let coverage = map.iter().filter(|&&id| id == block).count() * 100 / map.len();
            assert!(range.contains(&coverage), "{name}: {coverage}%");
        }
        // Переход через границу чанка не должен давать сетку швов.
        for stride in [1, SIDE] {
            let mut seam = 0;
            let mut inside = 0;
            for i in stride..map.len() {
                let pos = i / stride % SIDE;
                if pos != 0 && map[i] != map[i - stride] {
                    if pos.is_multiple_of(16) { seam += 1; } else { inside += 1; }
                }
            }
            assert!((60..=240).contains(&seam), "по швам: {seam}");
            assert!((1450..=3150).contains(&inside), "внутри: {inside}");
        }
    }
}
