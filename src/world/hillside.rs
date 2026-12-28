//! Родники на открытых склонах обычного мира 26.3.
//! https://minecraft.wiki/w/Spring — «single source block». Кладём один
//! источник. Путь до подножия определяют обычные такты воды, в том числе
//! за границей чанка. Частота по сохранённым участкам [проверить].

use super::{AIR, CHUNK_SIZE, Chunk, terrain::SEA, underground::hash};

const SIDES: [(i32, i32); 4] = [(1, 0), (-1, 0), (0, 1), (0, -1)];

pub(super) fn spring(chunk: &mut Chunk, seed: i64, cx: i32, cz: i32, height: impl Fn(i32, i32) -> i32) {
    let bits = hash(seed as u64, cx, 0, cz, 0xD6B2_6E31);
    if !bits.is_multiple_of(32) { return; }
    let state = |name| crate::blocks::state_by_name(name).expect("материал склона");
    let bank = [state("stone"), state("granite"), state("diorite"), state("andesite"), state("dirt")];
    let grass = state("grass_block");
    // Весь карман проверяем внутри чанка. Никаких запросов к соседним
    // чанкам: порядок их создания не влияет на выбор источника.
    let mut best: Option<(u64, i32, i32, i32)> = None;
    for x in 1..CHUNK_SIZE - 1 {
        for z in 1..CHUNK_SIZE - 1 {
            let y = height(x, z) - 1;
            if !(SEA + 4..super::MIN_Y + super::WORLD_HEIGHT - 1).contains(&y) { continue; }
            let solid = |dx, dy, dz| bank.contains(&chunk.block(x + dx, y + dy, z + dz));
            if !solid(0, 0, 0) || !solid(0, -1, 0)
                || !(solid(0, 1, 0) || chunk.block(x, y + 1, z) == grass) { continue; }
            let mut outlets = 0;
            let enclosed = SIDES.iter().all(|&(dx, dz)| {
                if solid(dx, 0, dz) { return true; }
                // Выход ведёт на открытый склон, не в пещеру или шахту.
                let floor = height(x + dx, z + dz);
                if !(1..=6).contains(&(y - floor)) || floor <= SEA { return false; }
                let foot = chunk.block(x + dx, floor, z + dz);
                if foot != grass && !bank.contains(&foot) { return false; }
                outlets += 1;
                (floor + 1..=y + 1).all(|h| chunk.block(x + dx, h, z + dz) == AIR)
            });
            if !enclosed || outlets != 1 { continue; }
            let key = hash(bits, x, y, z, 0x7B82_4EA3);
            if best.is_none_or(|(old, ..)| key < old) { best = Some((key, x, y, z)); }
        }
    }
    if let Some((_, x, y, z)) = best {
        chunk.put_generated(x, y, z, state("water"), true);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spring_needs_a_single_open_outlet_and_wakes_water() {
        let seed = (0..4096).find(|&s| hash(s, -2, 0, 3, 0xD6B2_6E31).is_multiple_of(32)).unwrap() as i64;
        let stone = crate::blocks::state_by_name("stone").unwrap();
        let water = crate::blocks::state_by_name("water").unwrap();
        let height = |x, z| if (x, z) == (8, 8) { 81 } else { 77 };
        let mut base = Chunk::new();
        for (x, y, z) in [(8, 79, 8), (8, 80, 8), (8, 81, 8), (7, 80, 8),
            (8, 80, 7), (8, 80, 9), (9, 77, 8), (7, 77, 8)] {
            base.put_generated(x, y, z, stone, true);
        }
        let mut chunk = base.clone();
        spring(&mut chunk, seed, -2, 3, height);
        assert_eq!(chunk.block(8, 80, 8), water);
        assert_eq!(chunk.block(9, 80, 8), AIR);
        assert_eq!(chunk.fluids_to_wake(-2, 3), [((-24, 80, 56), crate::fluids::Kind::Water.delay())]);
        let grass = crate::blocks::state_by_name("short_grass").unwrap();
        for (x, y, z, block) in [(8, 79, 8, AIR), (8, 81, 8, AIR), (7, 80, 8, AIR), (9, 80, 8, grass),
            (9, 77, 8, AIR), (9, 80, 8, stone), (9, 81, 8, stone)] {
            let mut closed = base.clone();
            closed.put_generated(x, y, z, block, true);
            spring(&mut closed, seed, -2, 3, height);
            assert_eq!(closed.block(8, 80, 8), stone);
        }
    }
}
