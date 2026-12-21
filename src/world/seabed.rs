//! Пятна на мелководье 26.3. В срезах сохранённых миров песок, гравий
//! и глина образуют округлые участки, обрезанные склоном. Размеры и число
//! попыток подобраны по ширине пятен и частоте смены материала [проверить].

use super::terrain::{Biome, Column, SEA};
use super::underground::hash;
use super::{CHUNK_SIZE, Chunk};

const SHALLOW_FLOOR: i32 = SEA - 10;

pub(super) fn shallow(height: i32) -> bool {
    (SHALLOW_FLOOR..SEA).contains(&height)
}

fn state(name: &str) -> i32 {
    crate::blocks::state_by_name(name).expect("материал дна есть в таблице")
}

/// Координаты центра относительно чанка, который сейчас заполняем.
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

    fn place(&self, chunk: &mut Chunk, column: &impl Fn(i32, i32) -> Column, dirt: i32, clay: i32) {
        let origin = column(self.x, self.z);
        let center = origin.height;
        // В 19 178 речных столбцах с 1–7 блоками воды песка около 40%.
        // Узкое русло сильнее обрезает пятна по склону, чем широкая отмель.
        let river = self.river_spread && matches!(origin.biome, Biome::River | Biome::FrozenRiver);
        let radius = self.radius + i32::from(river);

        // Центр по высоте — первый блок воды. На спуске пятно тоньше,
        // на подъёме толще. Оно не перепрыгивает на другую полку.
        let low = center + 1 - self.half_height;
        let high = center + 1 + self.half_height;
        // Центр в русле бывает глубже самой отмели. В таком случае остаётся
        // только верхний край пятна, до которого дотянулся склон [проверить].
        let reach = if river { high } else { center };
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
                let bottom = low - i32::from(river && floor.height <= SEA - 8);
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
/// радиус меньше ширины чанка, поэтому достаточно восьми соседей.
pub(super) fn deposit(
    chunk: &mut Chunk, seed: i64, chunk_x: i32, chunk_z: i32,
    column: impl Fn(i32, i32) -> Column,
) {
    let (sand, clay, gravel, dirt) = (state("sand"), state("clay"), state("gravel"), state("dirt"));
    // На мелководье трёх выборок 26.3 песок занимает 33–39% дна.
    // Радиус до шести на ровном дне сливал соседние пятна в один ковёр.
    let sand_patch = (sand, 2, 5, 2);
    let patches = [sand_patch, sand_patch, sand_patch, (clay, 1, 3, 1), (gravel, 2, 5, 2)];
    // Общий порядок материалов важен там, где пересеклись пятна разных чанков.
    for (slot, (block, min_radius, max_radius, half_height)) in patches.into_iter().enumerate() {
        for dx in -1..=1 {
            for dz in -1..=1 {
                let bits = hash(seed as u64, chunk_x + dx, 0, chunk_z + dz, 0x052a_b200 + slot as u64);
                let patch = Patch {
                    x: dx * CHUNK_SIZE + (bits & 15) as i32,
                    z: dz * CHUNK_SIZE + ((bits >> 4) & 15) as i32,
                    radius: (min_radius + (bits >> 8) % (max_radius - min_radius + 1)) as i32,
                    half_height,
                    block,
                    river_spread: block != gravel,
                };
                if patch.intersects() {
                    patch.place(chunk, &column, dirt, clay);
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
        patch.place(&mut chunk, &|x, _| Column::flat(height(x)), dirt, clay);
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
            patch.place(&mut chunk, &|x, _| Column { biome, ..Column::flat(slope(x)) }, dirt, clay);
            let here = chunk.block(0, SEA - 9, 3);
            assert_eq!(here, if biome == Biome::ColdOcean { dirt } else { sand });
            assert_eq!(chunk.block(0, SEA - 9, 4), dirt);
            assert_eq!(chunk.block(0, SEA - 8, 3), state("water"));
        }
        let mut chunk = shelf(|_| SEA - 11);
        patch.place(&mut chunk, &|_, _| Column { biome: Biome::River, ..Column::flat(SEA - 11) }, dirt, clay);
        assert_eq!(chunk.block(0, SEA - 11, 3), dirt);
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
