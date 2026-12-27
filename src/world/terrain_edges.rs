//! Участок мира, уже записанный до смены рельефа в 0.2.12.
//!
//! Снимаем один раз под замком мира, до первого запроса чанка. Каждый
//! регион занимает 136 байт (адрес и 32 строки по 32 бита). Карту не
//! расширяем при сохранении: иначе с каждым запуском пояс перехода
//! уезжал бы вперёд и один чанк зависел бы от порядка обхода соседей.

use super::{REGIONS, region, write_atomically};
use crate::layout::Storage;
use aws_lc_rs::digest::{self, SHA256};
use std::collections::HashMap;
use std::fs;
use std::io::{self, Read};
use std::path::Path;

pub(super) const FILE: &str = "terrain-edges.dat";
const MAGIC: &[u8; 8] = b"MCRIDGE\x01";
const HEADER: usize = MAGIC.len() + 8;
const RECORD: usize = 8 + 32 * 4;
const SUM: usize = 32;
// Не резервируем память по произвольной длине из сохранения.
const MAX_REGIONS: usize = 262_144;
const LIMIT: usize = HEADER + MAX_REGIONS * RECORD + SUM;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Ridges {
    Current,
    Blended,
}

type Regions = HashMap<(i32, i32), [u32; 32]>;

pub(super) struct Edges {
    regions: Regions,
    key: u64,
}

fn invalid(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, format!("{}: {}", FILE, message))
}

fn snapshot(directory: &Path) -> io::Result<Regions> {
    let mut regions = Regions::new();
    for entry in fs::read_dir(directory)? {
        let path = entry?.path();
        if path.extension().is_none_or(|ext| ext != "mcs") {
            continue;
        }
        let name = path.file_stem().and_then(|s| s.to_str()).unwrap_or_default();
        let coords = name.strip_prefix("r.").and_then(|v| v.split_once('.'))
            .and_then(|(x, z)| Some((x.parse::<i32>().ok()?, z.parse::<i32>().ok()?)))
            .filter(|(x, z)| name == format!("r.{x}.{z}"))
            .ok_or_else(|| invalid("неверное имя региона"))?;
        let rows = region::occupied_slots(&path)?;
        if rows != [0; 32] {
            if regions.len() == MAX_REGIONS {
                return Err(invalid("слишком много регионов в контуре"));
            }
            regions.insert(coords, rows);
        }
    }
    Ok(regions)
}

fn encode(seed: i64, regions: &Regions) -> Vec<u8> {
    let mut sorted: Vec<_> = regions.keys().copied().collect();
    sorted.sort_unstable();
    let mut data = Vec::with_capacity(HEADER + sorted.len() * RECORD + SUM);
    data.extend_from_slice(MAGIC);
    data.extend_from_slice(&seed.to_be_bytes());
    for (x, z) in sorted {
        data.extend_from_slice(&x.to_be_bytes());
        data.extend_from_slice(&z.to_be_bytes());
        for row in regions[&(x, z)] {
            data.extend_from_slice(&row.to_be_bytes());
        }
    }
    data.extend_from_slice(digest::digest(&SHA256, &data).as_ref());
    data
}

fn cache_key(data: &[u8]) -> u64 {
    // Бит 3 отличает карту от чистого мира, биты 4–5 заняты профилем холмов.
    let start = data.len() - SUM;
    (u64::from_be_bytes(data[start..start + 8].try_into().unwrap()) & !63) | 8
}

fn decode(data: &[u8], seed: i64) -> io::Result<Edges> {
    if !(HEADER + RECORD + SUM..=LIMIT).contains(&data.len())
        || !(data.len() - HEADER - SUM).is_multiple_of(RECORD)
        || !data.starts_with(MAGIC) || data[MAGIC.len()..HEADER] != seed.to_be_bytes()
    {
        return Err(invalid("неверный формат или семя мира"));
    }
    let (body, checksum) = data.split_at(data.len() - SUM);
    if digest::digest(&SHA256, body).as_ref() != checksum {
        return Err(invalid("не совпала контрольная сумма"));
    }
    let mut regions = Regions::with_capacity((body.len() - HEADER) / RECORD);
    for record in body[HEADER..].as_chunks::<RECORD>().0 {
        let words = record.as_chunks::<4>().0;
        let coords = (i32::from_be_bytes(words[0]), i32::from_be_bytes(words[1]));
        let rows = std::array::from_fn(|i| u32::from_be_bytes(words[i + 2]));
        if rows == [0; 32] || regions.insert(coords, rows).is_some() {
            return Err(invalid("пустой или повторный регион"));
        }
    }
    Ok(Edges { regions, key: cache_key(data) })
}

pub(super) fn load(storage: &Storage, seed: i64, saved: Option<Ridges>) -> io::Result<Option<Box<Edges>>> {
    if saved == Some(Ridges::Current) {
        return Ok(None);
    }
    let path = storage.data.join(FILE);
    // При сбое после публикации карты и до сохранения level.dat у мира
    // ещё нет метки. Уже опубликованный контур при этом остаётся в силе.
    match region::open_regular(&path) {
        Ok(file) => {
            if file.metadata()?.len() > LIMIT as u64 {
                return Err(invalid("превышен размер файла"));
            }
            let mut data = Vec::new();
            file.take(LIMIT as u64 + 1).read_to_end(&mut data)?;
            return decode(&data, seed).map(|edges| Some(Box::new(edges)));
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound && saved.is_none() => {}
        Err(e) => return Err(io::Error::new(e.kind(), format!("{}: {e}", path.display()))),
    }
    let regions = snapshot(&storage.terrain.join(REGIONS))?;
    if regions.is_empty() {
        return Ok(None);
    }
    let data = encode(seed, &regions);
    write_atomically(&storage.data, FILE, &data)?;
    Ok(Some(Box::new(Edges { regions, key: cache_key(&data) })))
}

impl Edges {
    pub(super) fn cache_key(&self) -> u64 {
        self.key
    }

    /// Положение внутри полосы перехода. До двух узлов сетки оставляем
    /// прежний рельеф. За следующие шесть чанков приходим к новому.
    /// Расстояние считаем до ближайшего квадрата, включая углы и пробелы.
    pub(super) fn progress(&self, x: i32, z: i32) -> f64 {
        const HALO: i32 = 8;
        const WIDTH: i32 = 96;
        const R: i32 = HALO + WIDTH;
        fn gap(at: i32, chunk: i32) -> i32 {
            let d = at - chunk * 16;
            (-d).max(d - 16).max(0)
        }
        let x0 = x.saturating_sub(R).div_euclid(16);
        let x1 = x.saturating_add(R).div_euclid(16);
        let z0 = z.saturating_sub(R).div_euclid(16);
        let z1 = z.saturating_add(R).div_euclid(16);
        let (left, top) = region::region_of(x0, z0);
        let (right, bottom) = region::region_of(x1, z1);
        let mut best = R * R;
        for rz in top..=bottom {
            for rx in left..=right {
                let Some(rows) = self.regions.get(&(rx, rz)) else { continue };
                let base = rx * 32;
                let start = (x0 - base).max(0);
                let end = (x1 - base).min(31);
                let mask = (u32::MAX << start) & (u32::MAX >> (31 - end));
                for cz in z0.max(rz * 32)..=z1.min(rz * 32 + 31) {
                    let mut row = rows[cz.rem_euclid(32) as usize] & mask;
                    let dz = gap(z, cz);
                    while row != 0 {
                        let dx = gap(x, base + row.trailing_zeros() as i32);
                        best = best.min(dx * dx + dz * dz);
                        if best <= HALO * HALO {
                            return 0.0;
                        }
                        row &= row - 1;
                    }
                }
            }
        }
        (f64::from(best).sqrt() - f64::from(HALO)) / f64::from(WIDTH)
    }
}

#[cfg(test)]
pub(super) fn fixture(chunks: &[(i32, i32)]) -> Box<Edges> {
    let mut regions = Regions::new();
    for &(x, z) in chunks {
        let rows = regions.entry(region::region_of(x, z)).or_insert([0; 32]);
        let slot = region::slot_of(x, z);
        rows[slot / 32] |= 1 << (slot % 32);
    }
    Box::new(decode(&encode(13, &regions), 13).unwrap())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn distance_matches_nearest_square_across_negative_region_borders() {
        let chunks = [(-33, -32), (-31, -33), (-3, 5), (0, 0), (31, 31), (32, 29)];
        let edges = fixture(&chunks);
        for &(cx, cz) in &chunks {
            for dx in (-136..=152).step_by(4) {
                for dz in (-136..=152).step_by(4) {
                    let (x, z) = (cx * 16 + dx, cz * 16 + dz);
                    let best = chunks.iter().map(|(i, j)| {
                        let u = ((x - (16 * i + 8)).abs() - 8).max(0);
                        let v = ((z - (16 * j + 8)).abs() - 8).max(0);
                        u * u + v * v
                    }).min().unwrap();
                    let expected = ((f64::from(best).sqrt() - 8.0) / 96.0).clamp(0.0, 1.0);
                    assert_eq!(edges.progress(x, z), expected, "{x} {z}");
                }
            }
        }
        for x in [i32::MIN, i32::MAX] {
            assert_eq!(edges.progress(x, x), 1.0);
        }
    }

    #[test]
    fn border_keeps_holes_and_cache_keys_are_independent_of_order() {
        let chunks = [(-1, -1), (12, -1), (30, -31)];
        let edges = fixture(&chunks);
        assert_eq!(edges.progress(0, -1), 0.0);
        assert_eq!(edges.progress(8, -1), 0.0);
        assert_eq!(edges.progress(56, -1), 0.5);
        assert_eq!(edges.progress(96, -1), (96.0 - 8.0) / 96.0);
        assert_eq!(edges.progress(112, 256), 1.0);
        assert_eq!(edges.cache_key() & 7, 0);
        assert_ne!(edges.cache_key(), 0);
        assert_ne!(edges.cache_key(), fixture(&chunks[..2]).cache_key());
        assert_eq!(edges.cache_key(), fixture(&[chunks[1], chunks[2], chunks[0]]).cache_key());
    }

    #[test]
    fn interrupted_upgrade_keeps_the_first_snapshot_and_rejects_later_damage() {
        let root = std::env::temp_dir().join(format!("mcsa_terrain_edges_{}", std::process::id()));
        fs::create_dir(&root).unwrap();
        let storage = Storage::legacy(&root);
        let dir = root.join(REGIONS);
        fs::create_dir(&dir).unwrap();
        assert!(load(&storage, 13, None).unwrap().is_none());
        region::write(&dir, -33, -1, b"saved").unwrap();
        let first = load(&storage, 13, None).unwrap().unwrap();
        let path = root.join(FILE);
        let mut bytes = fs::read(&path).unwrap();
        assert_eq!(first.progress(-512, -1), 0.0);
        region::write(&dir, -26, -1, b"later").unwrap();
        for marker in [None, Some(Ridges::Blended)] {
            let next = load(&storage, 13, marker).unwrap().unwrap();
            assert_eq!(next.cache_key(), first.cache_key());
            assert_eq!(next.progress(-408, -1), 1.0);
            assert_eq!(fs::read(&path).unwrap(), bytes);
        }
        bytes[HEADER] ^= 1;
        fs::write(&path, &bytes).unwrap();
        assert!(load(&storage, 13, Some(Ridges::Blended)).is_err());
        assert_eq!(fs::read(&path).unwrap(), bytes);
        fs::remove_file(&path).unwrap();
        assert!(load(&storage, 13, Some(Ridges::Blended)).is_err());
        assert!(!path.exists());
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn checked_map_rejects_mismatched_truncated_or_edited_data() {
        let edges = fixture(&[(-3, 1), (71, -9)]);
        let mut bytes = encode(13, &edges.regions);
        assert_eq!(bytes.len(), HEADER + 2 * RECORD + SUM);
        assert!(decode(&bytes, 45).is_err());
        for n in 0..bytes.len() {
            assert!(decode(&bytes[..n], 13).is_err());
        }
        bytes[HEADER + 5] ^= 1;
        assert!(decode(&bytes, 13).is_err());
        assert!(decode(&encode(13, &Regions::new()), 13).is_err());
    }
}
