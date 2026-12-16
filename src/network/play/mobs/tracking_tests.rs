//! Первые атрибуты, изменения эффектов и последние пакеты при исчезновении моба.
use super::*;
use crate::{gameplay_catalog::{Catalog, Profile}, mob::{DEATH_TICKS, Rng, View}};
use mcsa_protocol::JavaVersion;

struct Air(Catalog);

impl View for Air {
    fn catalog(&self) -> Catalog { self.0 }
    fn loaded(&self, _x: i32, _z: i32) -> bool { true }
    fn block(&self, _x: i32, _y: i32, _z: i32) -> i32 { 0 }
}

fn wire(version: JavaVersion, id: i32) -> i32 {
    // Play Clientbound из закреплённых protocol.json, независимо от переводчика.
    let (old, new) = match id {
        ENTITY_EVENT => (0x22, 0x22),
        ENTITY_POSITION => (0x33, 0x36),
        ENTITY_POSITION_AND_ROTATION => (0x34, 0x37),
        TELEPORT_ENTITY => (0x23, 0x23),
        REMOVE_ENTITIES => (0x4b, 0x4e),
        SET_ENTITY_DATA => (0x61, 0x65),
        0x65 => (0x63, 0x67),
        UPDATE_ATTRIBUTES => (0x81, 0x86),
        _ => panic!("пакет {id:#x}"),
    };
    match version {
        JavaVersion::V1_21_11 => old,
        JavaVersion::V26_3 => new,
        _ => unreachable!(),
    }
}

fn setup(version: JavaVersion) -> (Shared, PlayerState, Outgoing<'static>) {
    let catalog = Catalog::new(Profile::Preview26_3);
    let shared = Shared::new(World::in_memory_with_catalog(catalog), World::in_memory_with_catalog(catalog),
        Default::default(), Default::default(), Default::default(),
        crate::ops::Ops::open(Path::new("tmp/mob-final-ops.json")), crate::skins::Settings::default());
    let player = PlayerState::new([93; 16], "LastMove".into(), None, None, 0x7f, 93, (0.5, 64.0, 0.5));
    let out = Outgoing::capture_774_or_777(version);
    (shared, player, out)
}

async fn packets(mut bytes: &[u8]) -> Vec<(i32, Vec<u8>)> {
    let mut result = Vec::new();
    while !bytes.is_empty() {
        let p = read_packet(&mut bytes).await.unwrap();
        result.push((p.id, p.payload().to_vec()));
    }
    result
}

async fn last_packets(version: JavaVersion, kind: Kind, tick: u64, falling: bool) -> Vec<(i32, Vec<u8>)> {
    let (shared, mut player, mut out) = setup(version);
    let catalog = shared.catalog();
    let items = shared.items_in(player.dimension);
    let mut cursor = {
        let mut items = items.lock().unwrap();
        let cursor = items.watch_changes(93);
        let mut mob = Mob::new(42, kind, (0.5, 78.0, 2.5));
        mob.ticks = (tick - 1) / EVERY * EVERY;
        mob.no_ai = !falling;
        mob.on_ground = false;
        mob.dead_for = DEATH_TICKS;
        mob.vitals.dead = true;
        mob.vitals.health = 0.0;
        items.add_mob(mob);
        items.snapshot_mobs();
        cursor
    };
    send_mob_ticks(&mut out, &shared, &mut player).await.unwrap();
    let prefix = out.queued().len();
    {
        let mut items = items.lock().unwrap();
        let mob = &mut items.mobs_mut()[0];
        mob.ticks = tick;
        if falling {
            mob.y -= 1.0;
            mob.vy = -0.5;
        }
        items.snapshot_mobs();
        crate::mob::step_all(&mut items, &Air(catalog), &[],
            crate::mob::Env { difficulty: 2, sky: 15, sun_up: false, clock: 0, tick: tick as i64 },
            &mut Rng::new(7), &mut || panic!("при исчезновении нет добычи"));
        assert!(items.mobs().is_empty() && items.mob_view().is_empty());
    }
    for _ in 0..2 {
        let known = Known { carts: &mut player.seen_carts, frames: &mut player.seen_frames,
            mobs: &mut player.seen_mobs, listener: (player.x, player.y, player.z) };
        send_pending_item_changes(&mut out, &shared, player.dimension, &mut cursor, &mut SeenItems::new(), known, 93).await.unwrap();
        send_mob_ticks(&mut out, &shared, &mut player).await.unwrap();
    }
    assert!(player.seen_mobs.is_empty());
    packets(&out.queued()[prefix..]).await
}

fn removal(version: JavaVersion) -> [(i32, Vec<u8>); 2] {
    [(wire(version, ENTITY_EVENT), vec![0, 0, 0, 42, 60]), (wire(version, REMOVE_ENTITIES), vec![1, 42])]
}

#[tokio::test]
async fn periodic_update_precedes_the_death_cloud_exactly_once() {
    for version in [JavaVersion::V26_3, JavaVersion::V1_21_11] {
        for (kind, tick) in [(Kind::Cow, 59), (Kind::Cow, 60), (Kind::Cow, 61), (Kind::Pig, 120)] {
            let packets = last_packets(version, kind, tick, false).await;
            let mut expected = Vec::new();
            if matches!(tick, 60 | 120) {
                let movement = if version == JavaVersion::V26_3 {
                    vec![42, 2, 3, 0, 0, 0, 0, 0, 0]
                } else {
                    vec![42, 0, 0, 0, 0, 0, 0, 0]
                };
                expected.push((wire(version, ENTITY_POSITION), movement));
            }
            expected.extend(removal(version));
            assert_eq!(packets, expected, "{version:?} {tick}");
        }
    }
}

#[tokio::test]
async fn falling_body_uses_the_pre_physics_snapshot_only_on_a_tracking_tick() {
    for version in [JavaVersion::V26_3, JavaVersion::V1_21_11] {
        for tick in [20, 21, 22] {
            let packets = last_packets(version, Kind::Cow, tick, true).await;
            let mut expected = Vec::new();
            if tick == 21 {
                let mut velocity = vec![42];
                types::push_velocity(&mut velocity, 0.0, -0.5, 0.0);
                expected.push((wire(version, 0x65), velocity));
                // В 26.3 флаги и интервал стоят до координат, в 1.21.11 земля после них.
                let movement = match version {
                    JavaVersion::V26_3 => vec![42, 2, 3, 0, 0, 0xf0, 0, 0, 0],
                    JavaVersion::V1_21_11 => vec![42, 0, 0, 0xf0, 0, 0, 0, 0],
                    _ => unreachable!(),
                };
                expected.push((wire(version, ENTITY_POSITION), movement));
            }
            expected.extend(removal(version));
            assert_eq!(packets, expected, "{version:?} {tick}");
        }
    }
}

#[tokio::test]
async fn motion_time_counts_tracking_ticks_even_without_a_packet_and_keeps_angles() {
    for version in [JavaVersion::V26_3, JavaVersion::V1_21_11] {
        let (shared, mut player, mut out) = setup(version);
        for tick in 0..=9 {
            {
                let mut items = shared.items_in(player.dimension).lock().unwrap();
                if tick == 0 { items.add_mob(Mob::new(42, Kind::Cow, (0.5, 64.0, 2.5))); }
                let mob = &mut items.mobs_mut()[0];
                mob.ticks = tick;
                mob.on_ground = true;
                if matches!(tick, 1 | 4) { mob.vitals.health -= 1.0; }
                if matches!(tick, 3 | 4 | 6 | 9) { mob.y -= 0.25; }
                if tick == 4 { mob.yaw = 90.0; mob.pitch = -45.0; }
                items.snapshot_mobs();
            }
            let prefix = out.queued().len();
            send_mob_ticks(&mut out, &shared, &mut player).await.unwrap();
            let rows = packets(&out.queued()[prefix..]).await;
            let moves: Vec<_> = rows.into_iter().filter(|(id, _)| {
                *id == wire(version, ENTITY_POSITION) || *id == wire(version, ENTITY_POSITION_AND_ROTATION)
            }).collect();
            if !matches!(tick, 0 | 3 | 4 | 6 | 9) {
                assert!(moves.is_empty(), "{version:?} {tick}");
                continue;
            }
            let mut expected = vec![42];
            if version == JavaVersion::V26_3 {
                match tick {
                    0 => expected.push(1),
                    3 | 6 => expected.extend([3, 2]),
                    4 => expected.extend([3, 1]),
                    9 => expected.extend([3, 3]),
                    _ => unreachable!(),
                }
            }
            expected.extend([0, 0, if tick == 0 { 0 } else { 0xfc }, 0, 0, 0]);
            if tick == 4 { expected.extend([64, 224]); }
            if version == JavaVersion::V1_21_11 { expected.push(1); }
            let kind = if tick == 4 { ENTITY_POSITION_AND_ROTATION } else { ENTITY_POSITION };
            assert_eq!(moves, [(wire(version, kind), expected)], "{version:?} {tick}");
        }
    }
}

#[tokio::test]
async fn landing_is_timed_once_but_an_explicit_teleport_is_linear() {
    let vertical = -crate::mob::GRAVITY * crate::mob::VERTICAL_DRAG;
    assert_eq!(vertical, -0.0784000015258789);
    for version in [JavaVersion::V26_3, JavaVersion::V1_21_11] {
        for (elapsed, teleport) in [(1u8, false), (2, false), (3, false), (2, true)] {
            let (shared, mut player, mut out) = setup(version);
            let mut cow = Mob::new(42, Kind::Cow, (1.5, 65.0, 2.5));
            cow.on_ground = false;
            {
                let mut items = shared.items_in(player.dimension).lock().unwrap();
                items.add_mob(cow);
                items.snapshot_mobs();
            }
            send_mob_ticks(&mut out, &shared, &mut player).await.unwrap();
            let prefix = out.queued().len();
            {
                let mut items = shared.items_in(player.dimension).lock().unwrap();
                let mob = &mut items.mobs_mut()[0];
                mob.ticks = u64::from(elapsed);
                if elapsed < 3 { mob.vitals.health -= 1.0; }
                mob.y = 64.0;
                mob.vy = vertical;
                mob.on_ground = true;
                mob.yaw = 45.0;
                mob.pitch = -15.0;
                mob.teleports += u32::from(teleport);
                items.snapshot_mobs();
            }
            send_mob_ticks(&mut out, &shared, &mut player).await.unwrap();
            let rows = packets(&out.queued()[prefix..]).await;
            let positions: Vec<_> = rows.iter().filter(|(id, _)| *id == wire(version, TELEPORT_ENTITY)).collect();
            let speeds: Vec<_> = rows.iter().filter(|(id, _)| *id == wire(version, 0x65)).collect();
            assert_eq!(speeds.len(), 1);
            assert_eq!(positions.len(), 1);
            let mut expected = vec![42];
            if version == JavaVersion::V26_3 {
                if teleport { expected.push(0); } else { expected.extend([1, 1]); }
            }
            for value in [1.5_f64, 64.0, 2.5] { expected.extend(value.to_be_bytes()); }
            if version == JavaVersion::V1_21_11 {
                for value in [0.0, vertical, 0.0] { expected.extend(value.to_be_bytes()); }
            } else if !teleport {
                expected.push(elapsed);
            }
            expected.extend(45f32.to_be_bytes());
            expected.extend((-15f32).to_be_bytes());
            expected.push(1);
            assert_eq!(positions[0].1, expected, "{version:?} {elapsed} {teleport}");
        }
    }
}

#[tokio::test]
async fn final_motion_never_introduces_an_unknown_mob() {
    let catalog = Catalog::new(Profile::Preview26_3);
    let mut out = Outgoing::capture_content(JavaVersion::V26_3, catalog.content_codec());
    let mut mob = Mob::new(42, Kind::Cow, (0.0, 64.0, 0.0));
    mob.ticks = 60;
    let mut shown = HashMap::new();
    send_final_motion(&mut out, &items::MobMotion::from(&mob), &mut shown).await.unwrap();
    assert!(out.queued().is_empty() && shown.is_empty());
}

#[tokio::test]
async fn early_health_change_advances_the_first_attributes_only_once() {
    for version in [JavaVersion::V26_3, JavaVersion::V1_21_11] {
        for changed in [1, 2, 3, 4] {
            let (shared, mut player, mut out) = setup(version);
            let mut attributes = Vec::new();
            for tick in 0..=4 {
                {
                    let mut items = shared.items_in(player.dimension).lock().unwrap();
                    if tick == 0 { items.add_mob(Mob::new(42, Kind::Cow, (0.5, 64.0, 2.5))); }
                    let mob = &mut items.mobs_mut()[0];
                    mob.ticks = tick;
                    if tick == changed { mob.vitals.health -= 1.0; }
                    items.snapshot_mobs();
                }
                let prefix = out.queued().len();
                send_mob_ticks(&mut out, &shared, &mut player).await.unwrap();
                for (id, _) in packets(&out.queued()[prefix..]).await {
                    if id == wire(version, UPDATE_ATTRIBUTES) { attributes.push(tick); }
                }
            }
            assert_eq!(attributes, [changed.min(3)], "{version:?} {changed}");
        }
    }
}

#[tokio::test]
async fn hidden_effects_preserve_the_ambient_bit_until_a_visible_effect() {
    use crate::survival::{Effect, EffectKind::{Glowing, NightVision}};
    for version in [JavaVersion::V26_3, JavaVersion::V1_21_11] {
        let (shared, mut player, mut out) = setup(version);
        for tick in 0..=7 {
            {
                let mut items = shared.items_in(player.dimension).lock().unwrap();
                if tick == 0 { items.add_mob(Mob::new(42, Kind::Pig, (0.5, 64.0, 2.5))); }
                let mob = &mut items.mobs_mut()[0];
                mob.ticks = tick;
                let hidden = |kind| Effect { kind, amplifier: 0, ticks_left: 400, ambient: false, visible: false, show_icon: false };
                match tick {
                    1 | 4 => mob.vitals.give_effect_shown(hidden(Glowing)),
                    2 => mob.vitals.give_effect_shown(hidden(NightVision)),
                    3 | 7 => { mob.vitals.remove_effects(None); }
                    5 => mob.vitals.give_effect(NightVision, 0, 400),
                    6 => { mob.vitals.remove_effects(Some(NightVision)); }
                    _ => {}
                }
                items.snapshot_mobs();
            }
            let prefix = out.queued().len();
            send_mob_ticks(&mut out, &shared, &mut player).await.unwrap();
            if tick == 0 { continue; }
            let rows = packets(&out.queued()[prefix..]).await;
            let data: Vec<_> = rows.iter().filter(|(id, _)| *id == wire(version, SET_ENTITY_DATA))
                .map(|(_, p)| p.as_slice()).collect();
            match tick {
                1 => {
                    assert_eq!(data, [&[42, 0, 0, 64, 11, 8, 1, 255][..]]);
                    assert_eq!(rows.last().unwrap().0, wire(version, UPDATE_ATTRIBUTES));
                }
                2 => assert!(data.is_empty()),
                3 | 7 => assert_eq!(data, [&[42, 0, 0, 0, 255][..]]),
                4 => assert_eq!(data, [&[42, 0, 0, 64, 255][..]]),
                5 => {
                    assert_eq!(data.len(), 1);
                    assert!(data[0].starts_with(&[42, 10, 17, 1]) && data[0].ends_with(&[11, 8, 0, 255]));
                }
                6 => assert_eq!(data, [&[42, 10, 17, 0, 11, 8, 1, 255][..]]),
                _ => unreachable!(),
            }
        }
    }
}
