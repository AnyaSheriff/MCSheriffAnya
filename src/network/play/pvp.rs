// Бой игроков: удар по игроку, щит, броня, отдача, износ вещей.
//
// Нападающий (`strike_player`) считает свой удар — урон из атрибутов и
// зачарований, заряд руки, критический удар, рывок — и кладёт `PlayerStrike`
// в журнал мира. Жертва (`take_strike`) в свой черёд читает журнал и
// считает то, что видно только ей: щит, броню и зачарования защиты, износ,
// отдачу, смерть. Звуки и частицы удара ставит тоже жертва — от них зависит,
// прошёл ли удар (внутри неуязвимости он «пустой»), — и ставит в порядке
// оригинала.
//
// Что не сверено с оригиналом, помечено «[проверить]».

use super::*;

use crate::combat::{self, PlayerStrike};
use crate::survival::Source;
use crate::world::World;

pub(super) fn broadcast_swing_after_attack(catalog: crate::gameplay_catalog::Catalog, last_attack: u64, now: u64) -> bool {
    catalog.profile() != crate::gameplay_catalog::Profile::Preview26_3 || last_attack != now
}

/// Досягаемость удара по существу (атрибут `entity_interaction_range`) и запас
/// сервера: оригинал принимает удар, если ящик цели ближе 3 + 3 блоков от глаз
/// (чёрный ящик, itemaudit-reach-scan2: удар с зазором 5,95 прошёл, с 6,1 — нет;
/// itemaudit-reach-scan: сверху с 4,2 прошёл).
const REACH_SLACK: f64 = 3.0;

/// Ближайшее расстояние от точки до ящика игрока (0,6 × 1,8; присев — 1,5).
fn distance_to_box(from: (f64, f64, f64), feet: (f64, f64, f64), sneaking: bool) -> f64 {
    let height = if sneaking { 1.5 } else { 1.8 };
    let gap = |value: f64, low: f64, high: f64| (low - value).max(value - high).max(0.0);

    let dx = gap(from.0, feet.0 - 0.3, feet.0 + 0.3);
    let dy = gap(from.1, feet.1, feet.1 + height);
    let dz = gap(from.2, feet.2 - 0.3, feet.2 + 0.3);

    (dx * dx + dy * dy + dz * dz).sqrt()
}

/// Может ли игрок в этом состоянии бить с критом (вики, Critical hit): падает,
/// не на земле, не бежит, не в воде.
pub(super) fn may_crit(player: &PlayerState) -> bool {
    // Слепота мешает крит-удару (чёрный ящик, itemaudit-blindness-crit); «Медленное
    // падение» — нет: булава под ним бьёт критом 6·1,5 (чёрный ящик,
    // itemaudit-slow-falling-mace). Левитация [проверить]. Копья и всадники не критуют;
    // лестницы/люки пока [проверить].
    !player.abilities.flying && player.vit.fall > 0.0 && !player.on_ground && !player.vit.sprinting && !player.net.in_water
        && player.ride.vehicle.is_none()
        && ![crate::survival::EffectKind::Blindness, crate::survival::EffectKind::Levitation].into_iter().any(|kind| player.vit.has_effect(kind))
        && !player.inventory.held().and_then(|stack| combat::item_name(stack.item)).is_some_and(|name| name.ends_with("_spear"))
}

pub(super) fn may_smash(player: &PlayerState, mace: bool) -> bool {
    combat::smash_ready(mace, player.vit.fall as f32, player.on_ground)
        && !player.abilities.flying && !player.glide.active && !player.vit.has_effect(crate::survival::EffectKind::SlowFalling)
}

/// Wiki, Thorns: срабатывает и от стрел/трезубца и ударов моба.
/// Обычный PvP melee уже предсказывает шипы в strike_player; здесь только
/// прочие принятые попадания. [проверить] Порядок отражения в сетевом такте.
pub(super) fn retaliate(shared: &Shared, player: &mut PlayerState, source: Source, attacker: i32) {
    if attacker == 0 || attacker == player.entity_id
        || !(source.is_projectile() || matches!(source, Source::MobAttack | Source::MobAttackNoAggro)) { return; }
    let target_player = shared.players.lock().expect("игроки").by_entity(attacker).map(|(member,_)| member);
    for slot in [player.inventory.selected_slot(), inventory::OFFHAND, 5, 6, 7, 8] {
        let Some(stack) = player.inventory.slot(slot) else { continue; };
        let level = stack.extras().level("thorns");
        if level <= 0 || vitals::world_random(shared,player.dimension) >= 0.15 * level as f32 { continue; }
        let damage = combat::thorns_damage(level,vitals::world_random(shared,player.dimension));
        let from = (player.x,player.y,player.z);
        if let Some(member) = target_player.as_ref().filter(|m| m.dimension == player.dimension) {
            let mut world = shared.world_in(player.dimension).lock().expect("мир");
            // Звуки шипов у ударившего (чёрный ящик, tails-unbreaking: выстрел из
            // арбалета в игрока в шипах — «player.hurt» всем, кроме него, и
            // «thorns.hit» у стрелка).
            let at = (member.position.x, member.position.y, member.position.z);
            world.note_sound_player_except(at, "minecraft:entity.player.hurt", 1.0, 1.0, attacker);
            world.note_sound_player_at(at, "minecraft:enchant.thorns.hit", 1.0, 1.0);
            world.note_player_strike(PlayerStrike { kinetic: None, projectile: None,
                victim:attacker,attacker:player.entity_id,attacker_uuid:player.uuid,attacker_name:player.name.clone(),
                from,yaw:player.yaw,damage,source:Source::Thorns,extra_knockback:0.0,weapon:None,
                disables_shield_ticks:0,breach_scale:1.0,fire_ticks:0,ignores_shield:false,thorns_slots:Vec::new(), armor_wear_plan: None,effects:Vec::new(),
            });
        } else {
            let mut items=shared.items_in(player.dimension).lock().expect("мобы");
            if let Some(mob)=items.mobs_mut().iter_mut().find(|m|m.entity_id==attacker) {
                let delta=(mob.x-player.x,mob.z-player.z);let length=delta.0.hypot(delta.1).max(1.0e-9);
                let looting = player.inventory.held().map_or(0, |held| held.extras().level("looting"));
                mob.hurt_credited(damage,Source::Thorns,Some(crate::mob::Push {dir:(delta.0/length,delta.1/length),strength:0.4,cause:player.entity_id}),player.uuid,looting);
            }
        }
        wear_slot(shared,player,slot,stack,2,combat::ARMOR_SLOTS.iter().any(|(armor,_)|*armor==slot));
    }
}


#[cfg(test)]
mod itemaudit_tests {
    use super::*;

    #[test]
    fn real_swing_after_same_tick_attack_reaches_observers_once() {
        use crate::gameplay_catalog::{Catalog,Profile};
        for profile in [Profile::Java26_1_2, Profile::Preview26_3] {
            let catalog = Catalog::new(profile);
            let shared = Shared::new(World::in_memory_with_catalog(catalog), World::in_memory_with_catalog(catalog),
                Default::default(), Default::default(), Default::default(),
                crate::ops::Ops::open(Path::new("tmp/combat-swing-ops.json")), crate::skins::Settings::default());
            let mut player = PlayerState::new_for_catalog([19;16], "Swing".into(), None, None, 0, 19, (0.5,64.0,0.5), catalog);
            shared.players.lock().unwrap().join(player.member(), player.entity_id).unwrap();
            let mut body = encode_varint(SWING_ARM);
            body.push(0);
            let mut packet = PacketInfo { id: SWING_ARM, length: body.len() as i32, body, teleport: None, punch: false, foreign_inventory: false, legacy_inventory: None };
            shared.ticks.send_replace(40);
            player.last_attack = 40;
            handle_client_packet(&packet, &mut player, &shared);
            assert_eq!(shared.players.lock().unwrap().members()[0].swings, u32::from(profile == Profile::Java26_1_2));
            // Пустой Punch777 обязан пережить перевод в тот же внутренний ID.
            packet.punch = true;
            // pvp-armor777: по одному Animate0 после ударов0 и14.
            for (tick, expected) in [(40,1), (40,1), (43,1), (54,2)] {
                shared.ticks.send_replace(tick);
                player.last_attack = tick;
                handle_client_packet(&packet, &mut player, &shared);
                assert_eq!(shared.players.lock().unwrap().members()[0].swings, expected);
            }
        }
    }

    #[test]
    fn effects_mounts_and_spears_prevent_critical_hits() {
        let mut player = PlayerState::new([19; 16], "ItemAudit".to_string(), None, None, 0x7F, 19, (0.0, 64.0, 0.0));
        player.on_ground = false;
        player.vit.fall = 2.0;
        assert!(may_crit(&player));
        for kind in [crate::survival::EffectKind::Blindness, crate::survival::EffectKind::Levitation] {
            player.vit.give_effect(kind, 0, 100);
            assert!(!may_crit(&player), "{kind:?}");
            player.vit.effects.clear();
        }
        // Медленное падение крит не отменяет (чёрный ящик, itemaudit-slow-falling-mace).
        player.vit.give_effect(crate::survival::EffectKind::SlowFalling, 0, 100);
        assert!(may_crit(&player));
        player.vit.effects.clear();
        player.ride.vehicle = Some(23);
        assert!(!may_crit(&player));
        player.ride.vehicle = None;
        player.inventory.set(inventory::FIRST_HOTBAR, Some(Stack::new(blocks::item_named("iron_spear").unwrap(), 1)));
        assert!(!may_crit(&player));
    }

    #[test]
    fn slow_falling_and_elytra_prevent_mace_smash() {
        let mut player = PlayerState::new([20; 16], "ItemAudit".to_string(), None, None, 0x7F, 20, (0.0, 64.0, 0.0));
        player.on_ground = false;
        player.vit.fall = 4.0;
        assert!(may_smash(&player, true));
        player.vit.give_effect(crate::survival::EffectKind::SlowFalling, 0, 100);
        assert!(!may_smash(&player, true));
        player.vit.effects.clear();
        player.glide.active = true;
        assert!(!may_smash(&player, true));
    }
}

/// Удар игрока по игроку `target`. Возвращает, был ли такой игрок в
/// досягаемости (тогда удар отдан жертве и рука разряжена).
pub(super) fn strike_player(shared: &Shared, player: &mut PlayerState, target: i32, now: u64) -> bool {
    let found = shared.players.lock().expect("список игроков захвачен другим потоком").by_entity(target);
    let Some((victim, gear)) = found else {
        return false;
    };

    if victim.uuid == player.uuid || victim.dimension != player.dimension {
        return false;
    }

    // Свои по команде с выключенным дружеским огнём не ранят друг друга
    // (вики, Scoreboard: friendlyFire). Удар засчитывается как сделанный —
    // замах тратится [проверить: звук и отдача у оригинала].
    if !shared.scoreboard.lock().expect("табло захвачено другим потоком").may_hurt(&player.name, &victim.name) {
        player.last_attack = now;
        return true;
    }

    let eye = (player.x, player.y + if player.sneaking { 1.27 } else { 1.62 }, player.z);
    let range = if player.game_mode == GAME_MODE_CREATIVE { 5.0 } else { player.attrs.value(crate::attributes::ENTITY_INTERACTION_RANGE) };
    let feet = (victim.position.x, victim.position.y, victim.position.z);

    if distance_to_box(eye, feet, victim.sneaking) > range + REACH_SLACK {
        log_debug!("PvP: {} не дотянулся до {}: глаза {:.2} {:.2} {:.2}, ноги цели {:.2} {:.2} {:.2}", player.name, victim.name, eye.0, eye.1, eye.2, feet.0, feet.1, feet.2);

        return false;
    }

    vitals::update_equipment(player, now);

    let since = u32::try_from(now.saturating_sub(player.last_attack)).unwrap_or(u32::MAX);
    let held = player.inventory.held();
    let data = held.map(|stack| stack.extras()).unwrap_or_default();
    let charge = combat::charge(since, player.attrs.value(crate::attributes::ATTACK_SPEED));
    let enchant = combat::enchant_bonus(&data, false, false);
    // Сокрушающий удар булавы (вики, Mace): в пролёте от 1,5 блока прибавка
    // за каждый блок падения идёт в основу (и под крит), вид урона —
    // mace_smash, пролёт гасится (чёрный ящик, pvp-mace).
    let mace = held.and_then(|stack| combat::item_name(stack.item)) == Some("mace");
    let smash = may_smash(player, mace);
    let breach = if mace { combat::breach_scale(data.level("breach")) } else { 1.0 };
    let bonus = if smash { combat::smash_bonus(player.vit.fall as f32, data.level("density")) } else { 0.0 };
    let strike = combat::strike(player.attrs.value(crate::attributes::ATTACK_DAMAGE), bonus, enchant, charge, may_crit(player));
    let source = if smash { Source::MaceSmash } else { Source::PlayerAttack };
    let sprint_hit = player.vit.sprinting && strike.full;
    let extra = combat::extra_knockback(player.attrs.value(crate::attributes::ATTACK_KNOCKBACK), &data, sprint_hit);
    let sweep = super::sweep::eligible(player, strike.full, strike.crit, now);
    let info = held.and_then(|stack| combat::info(stack.item));
    let disables = info.map_or(0.0, |info| info.disable_blocking_seconds);

    player.last_attack = now;

    // Исход удара — по тому, что жертва опубликовала (броня, щит,
    // неуязвимость): от него зависят звуки и частицы, которые ставит нападающий
    // сразу за ударом, в том же такте (чёрный ящик, pvp-fist).
    let outcome = combat::outcome_breached(&gear.view, strike.damage, source, now, (victim.position.x, victim.position.z, victim.position.yaw), (player.x, player.z), breach);
    let lands = matches!(outcome, combat::Outcome::Taken(_));

    if lands {
        if let Some(stack) = held { player.progress.used_weapon(stack.item); }
        if smash && strike.damage >= 100.0 { player.progress.trigger("adventure/overoverkill"); }
        player.vit.add_exhaustion(0.1);
    }

    // pvp-mace-landing-motion: прощается уже пройденный путь, а дальнейший
    // считается заново (после смаша с высот 6/7 урон 1/2). Вики, Mace:
    // «nullifying any fall damage»; отдельная защита Wind Burst сохранена.
    let smash_fall = player.vit.fall as f32;

    if smash && lands {
        player.vit.fall = 0.0;
        player.vit.smash_landing = true;
        player.vit.smash_forgives = data.level("wind_burst") > 0;
        player.vit.wind_lift = player.vit.smash_forgives;
        player.net.velocity = Some((0.0, 0.01, 0.0));
    }

    if sprint_hit && lands {
        player.vit.sprinting = false;
    }

    let fire = data.level("fire_aspect");

    // Шипы жертвы (вики, Thorns): каждая деталь с «шипами» с шансом 15 % за
    // уровень ранит ударившего; урон приходит ему в этом же такте, со звуками
    // у него (чёрный ящик, pvp-thorns).
    let armor_wear_plan = (lands && !crate::plugins::active())
        .then(|| plan_thorns_armor_wear(shared.catalog().profile(), &gear, strike.damage, source,
            || vitals::world_random(shared, player.dimension))).flatten();
    let thorns_slots = if lands {
        let view = match &armor_wear_plan {
            Some(plan) => thorns_after_planned_wear(&gear, plan),
            None => thorns_after_armor_wear(shared.catalog().profile(), &gear, strike.damage, source),
        };
        thorns_hits(shared, player, &view, (victim.position.x, victim.position.y, victim.position.z), target)
            .into_iter().filter_map(|slot| thorns_snapshot(&gear, slot)).collect()
    } else { Vec::new() };

    // Рывок: звук отдачи звучит до удара и сверх обычного (чёрный ящик,
    // pvp-sprint-knockback).
    if sprint_hit {
        shared.world_in(player.dimension).lock().expect("мир захвачен другим потоком").note_player_sound((player.x, player.y, player.z), "minecraft:entity.player.attack.knockback");
    }

    shared.world_in(player.dimension).lock().expect("мир захвачен другим потоком").note_player_strike(PlayerStrike { kinetic: None, projectile: None,
        victim: target,
        attacker: player.entity_id,
        attacker_uuid: player.uuid,
        attacker_name: player.name.clone(),
        from: (player.x, player.y, player.z),
        yaw: player.yaw,
        damage: strike.damage,
        source,
        extra_knockback: extra,
        weapon: held,
        disables_shield_ticks: (disables * 20.0) as u32,
        breach_scale: breach,
        fire_ticks: fire * 80,
        thorns_slots,
        armor_wear_plan,
        effects: Vec::new(),
        ignores_shield: false,
    });

    // Звуки и частицы удара — в порядке оригинала: ушиб жертвы, звук удара,
    // критическая анимация, взмах, частицы урона (чёрный ящик, pvp-fist).
    {
        let mut world = shared.world_in(player.dimension).lock().expect("мир захвачен другим потоком");
        let from = (player.x, player.y, player.z);
        let at = (victim.position.x, victim.position.y, victim.position.z);

        match outcome {
            combat::Outcome::Missed => world.note_player_sound(from, "minecraft:entity.player.attack.nodamage"),
            // Щит держит: звук щита (сломан топором — сперва звук поломки),
            // и нападающему — пустой удар (чёрный ящик, pvp-shield).
            combat::Outcome::Blocked => {
                let pitch = 0.8 + world.random_unit() * 0.4;

                if disables > 0.0 {
                    world.note_sound_player_at(at, "minecraft:item.shield.break", 0.8, pitch);
                }

                world.note_sound_player_at(at, "minecraft:item.shield.block", 1.0, pitch);
                world.note_player_sound(from, "minecraft:entity.player.attack.nodamage");
            }
            _ => {
                if let combat::Outcome::Taken(_) = outcome {
                    world.note_sound_player_except(at, "minecraft:entity.player.hurt", 1.0, 1.0, target);
                }

                let sound = if sweep {
                    "minecraft:entity.player.attack.sweep"
                } else if strike.crit {
                    "minecraft:entity.player.attack.crit"
                } else if strike.full {
                    "minecraft:entity.player.attack.strong"
                } else {
                    "minecraft:entity.player.attack.weak"
                };

                world.note_player_sound(from, sound);

                if sweep {
                    let main = MainTarget { entity_id: target, feet: at, size: (0.6, if victim.sneaking { 1.5 } else { 1.8 }) };
                    let damage = sweep_damage(player.attrs.value(crate::attributes::ATTACK_DAMAGE), &data);

                    sweep_players(shared, &mut world, player, &main, damage, now);
                    sweep_mobs(&mut shared.items_in(player.dimension).lock().expect("предметы захвачены другим потоком"), player, &main, damage);
                    shared.items_in(player.dimension).lock().expect("предметы захвачены другим потоком").flush_mob_events(&mut || shared.next_entity_id(), &mut crate::mob::Rng::new(u64::from(shared.next_entity_id() as u32)));

                    let rad = f64::from(player.yaw).to_radians();

                    world.note_particle(
                        crate::mob::Particle::SweepAttack.id(),
                        None,
                        (from.0 - rad.sin(), from.1 + 0.9, from.2 + rad.cos()),
                        ((-rad.sin()) as f32, 0.0, rad.cos() as f32),
                        0.0,
                        0,
                    );
                }

                if strike.crit {
                    world.note_animation(target, 4);
                }

                // Сокрушающий удар: звук у нападающего и частицы из блока под
                // жертвой (событие мира 2013) — после крит-анимации, до частиц
                // урона (чёрный ящик, pvp-mace).
                if smash {
                    world.note_sound_player_at(from, combat::smash_sound(smash_fall, victim.position.on_ground), 1.0, 1.0);

                    if victim.position.on_ground {
                        world.note_level_event(at.0.floor() as i32, at.1.floor() as i32 - 1, at.2.floor() as i32, 2013, combat::SMASH_PARTICLES);
                    }

                    // В записях pvp-mace-wind-burst 26.3 оба игрока получают
                    // центр порыва точно у ног нападающего в момент удара.
                    // Координаты звука округлены, высоту берём из позиции игрока.
                    let wind = data.level("wind_burst");

                    if wind > 0 && lands {
                        let mut targets = crate::tick::blast_targets(shared, player.dimension);
                        if let Some(me) = targets.iter_mut().find(|p| p.entity_id == player.entity_id) {
                            (me.x, me.y, me.z) = (player.x, player.y, player.z);
                            me.flying_creative = player.game_mode == 1 && player.abilities.flying;
                        }
                        let mut items = shared.items_in(player.dimension).lock().expect("предметы захвачены другим потоком");

                        crate::tnt::wind_burst(&mut world, &mut items, &targets, from, crate::tnt::wind_burst_knockback(wind), player.entity_id);
                    }
                }

                if extra_enchant_hit(&data) {
                    world.note_animation(target, 5);
                }

                // Частиц урона — половина снятого, но не больше, чем было
                // здоровья (чёрный ящик, pvp-mace-heavy: 32,5 урона по 20
                // здоровья — 10 частиц).
                if let combat::Outcome::Taken(taken) = outcome {
                    let count = (taken.min(gear.health) * 0.5) as i32;

                    if count > 0 {
                        world.note_particle(crate::mob::Particle::DamageIndicator.id(), None, (at.0, at.1 + 0.9, at.2), (0.1, 0.0, 0.1), 0.2, count);
                    }
                }
            }
        }
    }

    // Износ оружия за удар: `weapon.item_damage_per_attack` (меч 1, орудия
    // 2); у вещей без такого довеска удар их не изнашивает.
    if lands
        && let Some(stack) = held
        && let Some(info) = info
        && info.max_damage > 0
        && info.damage_per_attack > 0
        && player.game_mode != GAME_MODE_CREATIVE
    {
        wear_held(shared, player, stack, info.damage_per_attack, false);
    }

    true
}

/// Снимает прочность с предмета в руке (`armor` — броня, другой шанс
/// зачарования «прочность»); сломанный исчезает со звуком.
pub(super) fn wear_held(shared: &Shared, player: &mut PlayerState, stack: Stack, amount: i32, armor: bool) {
    let slot = player.inventory.selected_slot();

    wear_slot(shared, player, slot, stack, amount, armor);
}

/// То же для предмета в любом слоте.
pub(super) fn wear_slot(shared: &Shared, player: &mut PlayerState, slot: i32, stack: Stack, amount: i32, armor: bool) {
    let dimension = player.dimension;
    let mut roll = || vitals::world_random(shared, dimension);
    let worn = combat::wear(&stack, amount, armor, &mut roll);

    if worn > 0 {
        replace_worn(shared, player, slot, stack, worn);
    }
}

/// Добавляет износ вещи в слоте; сломавшаяся пропадает.
pub(super) fn replace_worn(shared: &Shared, player: &mut PlayerState, slot: i32, stack: Stack, worn: i32) {
    let _ = replace_worn_except(shared, player, slot, stack, worn, None);
}

fn replace_worn_except(shared: &Shared, player: &mut PlayerState, slot: i32, stack: Stack, worn: i32, except: Option<i32>) -> Option<u8> {
    let mut broken = None;
    match combat::add_damage(stack, worn) {
        Some(next) => {
            player.inventory.set(slot, Some(next));
        }
        None => {
            player.progress.broken(stack.item);
            player.inventory.set(slot, None);
            let status = match slot { 5..=8 => (49 + slot - 5) as u8, inventory::OFFHAND => 48, _ => 47 };
            broken = Some(status);
            shared
                .world_in(player.dimension)
                .lock()
                .expect("мир захвачен другим потоком")
                // Вики, Entity statuses: 47 — main hand, 48 — offhand,
                // 49..52 — голова, грудь, ноги, ступни. [проверить] Порядок.
                .note_equipment_break_except(player.entity_id, status, except);
        }
    }

    player.net.slot_changed(slot);
    broken
}

/// Жертва получает удар из журнала мира: щит, броня, зачарования, износ,
/// урон, отдача, звуки. Ничего не делает, если удар не ей.
pub(super) async fn take_strike(stream: &mut Outgoing<'_>, shared: &Shared, player: &mut PlayerState, strike: &PlayerStrike) -> io::Result<()> {
    if strike.victim != player.entity_id {
        return Ok(());
    }

    let mortal = player.game_mode == GAME_MODE_SURVIVAL || player.game_mode == GAME_MODE_ADVENTURE;
    let damage = strike.damage;
    let now = *shared.ticks.borrow();

    // Щит (вики, Shield): поднятый дольше 5 тактов держит удар из передней
    // полусферы — урона нет, щит изнашивается, а топор отключает его.
    if mortal
        && combat::shield_blocks(strike.source)
        && !strike.ignores_shield
        && !player.vit.dead
        && damage > 0.0
        && let Some(hand) = vitals::shield_up(player, now)
        && combat::shield_covers(player.yaw, (player.x, player.z), (strike.from.0, strike.from.2))
    {
        return block_with_shield(stream, shared, player, strike, hand, now).await;
    }

    // Копьё может толкнуть без урона: скорость цели сняла относительный
    // порог урона, а собственная скорость нападающего ещё достаточна.
    if let Some(kinetic) = strike.kinetic && damage <= 0.0 {
        if kinetic.knockback {
            vitals::knock_back(player, crate::mob::look_direction(strike.yaw), crate::mob::BASE_KNOCKBACK,
                player.attrs.value(crate::attributes::KNOCKBACK_RESISTANCE));
        }
        if kinetic.dismount { super::vehicle::dismount(shared, player); }
        return Ok(());
    }

    let killer = vitals::Killer { name: &strike.attacker_name, uuid: strike.attacker_uuid, weapon: strike.weapon };
    let at = (player.x, player.y, player.z);
    let from = strike.from;
    // Анимация ушиба: откуда пришёл удар относительно взгляда жертвы.
    let direction = (from.2 - at.2).atan2(from.0 - at.0);
    // Fresh Java777 defense42190823756: rear=-89.999992, front=90.000008.
    // Float-коэффициент перевода в градусы внутри double сохраняет оба
    // снятых f32. Signed remainder не теряет младшие биты через +180.
    let yaw = if strike.source == Source::PlayerAttack {
        let relative = direction * f64::from(180.0_f32 / std::f32::consts::PI) - f64::from(player.yaw);
        let mut angle = relative % 360.0;
        if angle >= 180.0 { angle -= 360.0; }
        if angle < -180.0 { angle += 360.0; }
        angle as f32
    } else { (direction.to_degrees() as f32 - player.yaw).rem_euclid(360.0) };
    // Официальный777 pvp-bow: sourceCause — стрелок, sourceDirect — стрела.
    // Прежний основной сохраняет свой wire-result; кредит убийства не меняется.
    let direct = if shared.catalog().profile() == crate::gameplay_catalog::Profile::Preview26_3 {
        strike.projectile.unwrap_or(strike.attacker)
    } else { strike.attacker };
    // Opaque777 armor-break42226930283: damage239 ломается ДО защиты
    // того же удара, HP20→13, а не13,7. Real-arrow777 подтверждает тот же порядок
    // для стрел: сломанный damage527/ProjectileProtectionIV даёт HP20→15.
    let early_armor_wear = shared.catalog().profile() == crate::gameplay_catalog::Profile::Preview26_3
        && matches!(strike.source, Source::PlayerAttack | Source::Arrow);
    let result = if mortal {
        vitals::hit_by_breached_with_armor_plan(stream, shared, player, damage, strike.source, direct, strike.attacker, Some(killer), Some(yaw), strike.breach_scale,
            early_armor_wear.then_some(strike.damage), strike.armor_wear_plan.as_ref()).await?
    } else {
        None
    };

    let at = (player.x, player.y, player.z);
    let from = strike.from;

    match result {
        None => {}
        Some(_) => {
            for effect in &strike.effects {
                vitals::give_effect(stream, player, *effect).await?;
            }

            {
                let mut items = shared.items_in(player.dimension).lock().expect("предметы захвачены другим потоком");
                crate::mob::wildlife::defend(items.mobs_mut(), player.entity_id, crate::mob::tame::Target::Player(strike.attacker), false);
            }

            // Износ надетой брони: каждой детали 1 за каждые 4 единицы урона.
            if !early_armor_wear && !combat::bypasses_armor(strike.source) {
                wear_armor(shared, player, strike.damage);
            }
            // Износ стрелы считается до защиты, но сетевое обновление целой
            // детали остаётся вместе с отложенными Metadata/скоростью.
            if strike.source.is_projectile() && shared.catalog().profile() == crate::gameplay_catalog::Profile::Preview26_3 {
                for (slot, _) in combat::ARMOR_SLOTS {
                    if player.net.slots_dirty.contains(&slot) {
                        player.net.slots_dirty.retain(|dirty| *dirty != slot);
                        player.net.slot_changed_later(slot);
                    }
                }
            }

            // Шипы (вики, Thorns): сработавшие детали теряют по 2 прочности;
            // сам урон ударившему он выдаёт себе в такт удара (`strike_player`).
            wear_thorns(shared, player, &strike.thorns_slots);

            // Отдача: обычная 0,4 от нападающего, сверх неё — по взгляду.
            let away = (at.0 - from.0, at.2 - from.2);
            let length = away.0.hypot(away.1);
            let dir = if length > 1.0e-6 { (away.0 / length, away.1 / length) } else { crate::mob::look_direction(strike.yaw) };
            let resistance = player.attrs.value(crate::attributes::KNOCKBACK_RESISTANCE);

            if strike.kinetic.is_none_or(|hit| hit.knockback) {
                vitals::knock_back(player, dir, crate::mob::BASE_KNOCKBACK, resistance);
            }
            if strike.kinetic.is_some_and(|hit| hit.dismount) { super::vehicle::dismount(shared, player); }

            if strike.extra_knockback > 0.0 {
                let look = crate::mob::look_direction(strike.yaw);

                if strike.source == Source::Arrow {
                    // «Отбрасывание» лука не гасит скорость, а прибавляет:
                    // 0,6 на уровень вдоль полёта и 0,1 вверх (чёрный ящик,
                    // pvp-bow-punch: (0,874; 0,373) при отбрасывании II).
                    let push = combat::punch_impulse(strike.extra_knockback, look, resistance);
                    if let Some(velocity) = player.net.velocity.as_mut() {
                        *velocity = (velocity.0 + push.0, velocity.1 + push.1, velocity.2 + push.2);
                    }
                } else {
                    vitals::knock_back(player, look, f64::from(strike.extra_knockback) * 0.5, resistance);
                }
            }

            if strike.fire_ticks > 0&&vitals::allow_ignite(shared,player,strike.attacker,strike.fire_ticks) {
                vitals::ignite(player, strike.fire_ticks);
            }

            if let Some(velocity) = player.net.velocity.take() {
                // Взрыв ракеты — так же, как стрела (чёрный ящик, firework-crossbow:
                // скорость (−0,012; 0,275; 0,218) на такт позже, отдача от ракеты).
                if strike.source.is_projectile() || strike.source == Source::Fireworks {
                    // Стрела: скорость и свойства идут на такт позже, а скорость
                    // — уже после шага трения и тяжести (чёрный ящик, pvp-bow:
                    // 0,218 = 0,4·0,546; 0,275 = (0,361 − 0,08)·0,98); в теле
                    // застревает стрела.
                    let friction = if player.on_ground { 0.546 } else { 0.91 };

                    player.net.delayed_velocity = Some((now + 1, (velocity.0 * friction, (velocity.1 - 0.08) * 0.98, velocity.2 * friction)));
                    // Native777 bow: приземление не посылает неизменённый блок
                    // опоры. Неверное движение исправляет обычный terrain guard.
                    if shared.catalog().profile() == crate::gameplay_catalog::Profile::Preview26_3 && strike.source!=Source::Arrow {
                        player.net.check_support = Some(now);
                    }
                    player.net.meta_hold = now + 1;
                    // Пробивающая стрела и трезубец в теле не застревают
                    // (чёрный ящик, crossbow-piercing: Metadata без 12=1).
                    player.net.arrows += i32::from(strike.source == Source::Arrow && !strike.ignores_shield);
                } else {
                    // Скорость уходит сразу, одним пакетом на обе отдачи (чёрный ящик,
                    // pvp-fist: сразу за Hurt Animation).
                    send_velocity(stream, player.entity_id, velocity).await?;
                }
            }
        }
    }

    Ok(())
}

/// Изнашивает надетую броню от удара силы `damage`.
pub(super) fn wear_armor(shared: &Shared, player: &mut PlayerState, damage: f32) {
    let _ = wear_armor_except(shared, player, damage, None, None);
}

/// Бросок «Прочности» уже мог определить, сработают ли «Шипы» до передачи удара.
pub(super) fn wear_strike_armor(shared: &Shared, player: &mut PlayerState, strike: &PlayerStrike) {
    let _ = wear_armor_except(shared, player, strike.damage, None, strike.armor_wear_plan.as_ref());
}

fn wear_armor_except(shared: &Shared, player: &mut PlayerState, damage: f32, except: Option<i32>, plan: Option<&combat::ArmorWearPlan>) -> Vec<u8> {
    let wear = combat::armor_wear(damage);
    let mut broken = Vec::new();

    for (slot, _) in combat::ARMOR_SLOTS {
        let Some(stack) = player.inventory.slot(slot) else { continue };
        if shared.catalog().profile() == crate::gameplay_catalog::Profile::Preview26_3 && !receives_armor_damage(stack) { continue; }
        let dimension = player.dimension;
        let mut roll = || vitals::world_random(shared, dimension);
        let worn = planned_armor_wear(plan, slot, stack).unwrap_or_else(|| combat::wear(&stack, wear, true, &mut roll));

        if worn > 0 && let Some(status) = replace_worn_except(shared, player, slot, stack, worn, except) { broken.push(status); }
    }
    broken
}

pub(super) async fn wear_armor_before_strike_with_plan(stream: &mut Outgoing<'_>, shared: &Shared, player: &mut PlayerState, damage: f32, plan: Option<&combat::ArmorWearPlan>) -> io::Result<()> {
    // Себе — до DamageEvent; общий журнал не должен прислать дубликат.
    let broken = wear_armor_except(shared, player, damage, Some(player.entity_id), plan);
    vitals::update_equipment(player, *shared.ticks.borrow());
    for status in broken { vitals::send_entity_event(stream, player.entity_id, status as i8).await?; }
    Ok(())
}

/// Щит принял удар: событие «щит принял» всем, износ щита, отключение
/// топором; нападающий слышит обычный звук удара. Урона жертве нет.
async fn block_with_shield(stream: &mut Outgoing<'_>, shared: &Shared, player: &mut PlayerState, strike: &PlayerStrike, hand: i32, now: u64) -> io::Result<()> {
    player.progress.custom("damage_blocked_by_shield", (strike.damage * 10.0).round() as i32);
    if strike.source.is_projectile() { player.progress.trigger("story/deflect_arrow"); }
    let slot = if hand == 1 { inventory::OFFHAND } else { player.inventory.selected_slot() };
    if let Some(shield) = player.inventory.slot(slot) {
        let wear = combat::shield_wear(strike.damage);

        if wear > 0 {
            let dimension = player.dimension;
            let mut roll = || vitals::world_random(shared, dimension);
            let worn = combat::wear(&shield, wear, false, &mut roll);

            if worn > 0 {
                replace_worn(shared, player, slot, shield, worn);
            }
        }
    }

    // Топор: щит отключён на 100 тактов, поднятая рука опущена.
    if strike.disables_shield_ticks > 0 {
        player.net.shield_disabled_until = now + u64::from(strike.disables_shield_ticks);
        player.net.using = None;
        vitals::send_cooldown(stream, "minecraft:shield", strike.disables_shield_ticks as i32).await?;
    }

    Ok(())
}

/// Зачарованное оружие даёт частицы «зачарованный удар» (анимация 5): у нас
/// пока острота, небесная кара и бич членистоногих (вики, Sharpness).
fn extra_enchant_hit(data: &crate::stackdata::Data) -> bool {
    data.level("sharpness") > 0 || data.level("smite") > 0 || data.level("bane_of_arthropods") > 0
}

/// Куда попал основной удар: место ног цели и размер её ящика.
#[derive(Clone, Copy)]
pub(super) struct MainTarget {
    pub entity_id: i32,
    pub feet: (f64, f64, f64),
    pub size: (f64, f64),
}

/// Урон взмаха меча по остальным (вики, Sweep attack): `1 + доля · урон`,
/// где доля у «разящего клинка» `L/(L+1)`; задеваются существа в ящике
/// цели, расширенном на (1; 0,25; 1), не дальше 3 блоков от нападающего.
pub(super) fn sweep_damage(attack_damage: f64, data: &crate::stackdata::Data) -> f32 {
    let level = data.level("sweeping_edge") as f32;
    let ratio = level / (level + 1.0);

    1.0 + ratio * attack_damage as f32
}

pub(super) fn in_sweep_box(main: &MainTarget, feet: (f64, f64, f64), size: (f64, f64), attacker: (f64, f64, f64)) -> bool {
    let reach_squared = (feet.0 - attacker.0).powi(2) + (feet.1 - attacker.1).powi(2) + (feet.2 - attacker.2).powi(2);

    reach_squared < 9.0
        && (feet.0 - main.feet.0).abs() < (size.0 + main.size.0) / 2.0 + 1.0
        && (feet.2 - main.feet.2).abs() < (size.0 + main.size.0) / 2.0 + 1.0
        && feet.1 < main.feet.1 + main.size.1 + 0.25
        && feet.1 + size.1 > main.feet.1 - 0.25
}

/// Игрок рядом со взмахом: номер, место, приседает ли, режим, бой.
type Bystander = (i32, (f64, f64, f64), bool, i32, crate::players::CombatView);

/// Взмах по другим игрокам: удар с уроном взмаха и отдачей вдоль взгляда.
pub(super) fn sweep_players(shared: &Shared, world: &mut World, player: &PlayerState, main: &MainTarget, damage: f32, now: u64) {
    let victims: Vec<Bystander> = {
        let players = shared.players.lock().expect("список игроков захвачен другим потоком");

        players
            .members()
            .iter()
            .filter(|member| member.uuid != player.uuid && member.entity_id != main.entity_id && member.dimension == player.dimension)
            .map(|member| (member.entity_id, (member.position.x, member.position.y, member.position.z), member.sneaking, member.game_mode, players.gear(&member.uuid).view))
            .collect()
    };

    for (entity_id, feet, sneaking, mode, view) in victims {
        let size = (0.6, if sneaking { 1.5 } else { 1.8 });

        if mode == GAME_MODE_SPECTATOR || !in_sweep_box(main, feet, size, (player.x, player.y, player.z)) {
            continue;
        }

        if combat::outcome(&view, damage, Source::PlayerAttack, now, (feet.0, feet.2, 0.0), (player.x, player.z)) == combat::Outcome::Missed {
            continue;
        }

        world.note_sound_player_except(feet, "minecraft:entity.player.hurt", 1.0, 1.0, entity_id);
        world.note_player_strike(PlayerStrike { kinetic: None, projectile: None,
            victim: entity_id,
            attacker: player.entity_id,
            attacker_uuid: player.uuid,
            attacker_name: player.name.clone(),
            from: (player.x, player.y, player.z),
            yaw: player.yaw,
            damage,
            source: Source::PlayerAttack,
            // Вики, Sweep attack: толчок 0,4; обычный удар уже даёт его.
            extra_knockback: 0.0,
            weapon: player.inventory.held(),
            disables_shield_ticks: 0,
            breach_scale: 1.0,
            fire_ticks: 0,
            thorns_slots: Vec::new(), armor_wear_plan: None,
            effects: Vec::new(),
            ignores_shield: false,
        });
    }
}

/// Взмах по мобам: обычная отдача от урона, затем толчок вдоль взгляда.
pub(super) fn sweep_mobs(items: &mut crate::items::Items, player: &mut PlayerState, main: &MainTarget, damage: f32) {
    let attacker = (player.x, player.y, player.z);
    let look = crate::mob::look_direction(player.yaw);
    let looting = player.inventory.held().map_or(0, |held| held.extras().level("looting"));

    for mob in items.mobs_mut() {
        if mob.entity_id == main.entity_id || mob.is_dead() || mob.kind.object() || !in_sweep_box(main, (mob.x, mob.y, mob.z), mob.size(), attacker) {
            continue;
        }

        // Вики, Sword: «Sweep attack». pvp-sweep: (0,089; 0; 0,579) —
        // радиальный толчок 0,4, затем половина этой скорости + 0,4 по взгляду.
        let away = (mob.x - player.x, mob.z - player.z);
        let length = away.0.hypot(away.1);
        let dir = if length > 1.0e-6 { (away.0 / length, away.1 / length) } else { look };
        let push = crate::mob::Push { dir, strength: crate::mob::BASE_KNOCKBACK, cause: player.entity_id };

        if let Some(hit) = mob.hurt_credited(damage, Source::PlayerAttack, Some(push), player.uuid, looting) {
            mob.knockback(look.0, look.1, crate::mob::BASE_KNOCKBACK);
            player.progress.damage_dealt(hit);
        }
    }
}

/// Шипы стража (вики, Guardian, «Spikes defense»: 2 урона ударившему в
/// ближнем бою): как шипы брони — урон вида thorns в очередь ударов и толчок
/// прочь от стража (чёрный ящик,
/// guardian-spikes: (0; 0,361; −0,4)).
pub(super) fn guardian_spikes(shared: &Shared, player: &mut PlayerState, guardian_at: (f64, f64, f64), guardian: i32) {
    let at = (player.x, player.y, player.z);
    let toward = (guardian_at.2 - player.z).atan2(guardian_at.0 - player.x).to_degrees() as f32;
    let amount = crate::mob::guardian::SPIKES;
    let mut world = shared.world_in(player.dimension).lock().expect("мир захвачен другим потоком");
    let mut probe = player.vit.clone();
    let immune = player.game_mode == GAME_MODE_CREATIVE || player.game_mode == GAME_MODE_SPECTATOR;
    let points: i32 = combat::ARMOR_SLOTS.iter().filter_map(|(slot, _)| player.inventory.slot(*slot)).map(|stack| combat::protection_points(&stack.extras(), Source::Thorns)).sum();
    let (armor, toughness) = (player.attrs.value(crate::attributes::ARMOR) as f32, player.attrs.value(crate::attributes::ARMOR_TOUGHNESS) as f32);
    let announced = probe.hurt(combat::mitigated_damage(amount, armor, toughness, points, Source::Thorns, 1.0), Source::Thorns, immune).is_some();

    if announced {
        let (type_id, culprit, direct) = vitals::damage_fields(Source::Thorns, guardian, 0);

        world.note_player_damaged(player.entity_id, type_id, culprit, direct);
        player.net.announced_health = Some(probe.health);
        shared.players.lock().expect("список игроков захвачен другим потоком").set_health(&player.uuid, probe.health);
        world.note_sound_player_except(at, "minecraft:entity.player.hurt", 1.0, 1.0, player.entity_id);
    }

    // Звук шипов ушёл раньше — событием стража (play.rs, strike_mob).
    drop(world);

    let away = (player.x - guardian_at.0, player.z - guardian_at.2);
    let length = away.0.hypot(away.1);

    player.net.hits.push(vitals::Pending {
        amount,
        source: Source::Thorns,
        direct: guardian,
        cause: 0,
        hurt_yaw: Some((toward - player.yaw).rem_euclid(360.0)),
        push: Some(if length > 1.0e-6 { (away.0 / length, away.1 / length) } else { crate::mob::look_direction(player.yaw) }),
        announced, quiet_thorns: false,
        killer: None,
    });
}

// Opaque777 melee/arrow/blast: элитры не получают износ брони, включая damage431.
// Износ от полёта считается отдельно в glide, через wear_slot.
fn receives_armor_damage(stack: Stack) -> bool {
    combat::item_name(stack.item) != Some("elytra")
}

fn thorns_snapshot(gear: &crate::players::Gear, slot: i32) -> Option<(i32, Stack)> {
    let index = combat::ARMOR_SLOTS.iter().position(|&(number, _)| number == slot)?;
    gear.worn[index + 1].map(|stack| (slot, stack))
}

// Входящий удар и предыдущие удары в очереди могли увеличить износ.
// У стопок нет уникального номера: одинаковые по свойствам вещи неразличимы.
pub(super) fn same_thorns_piece(original: Stack, current: Stack) -> bool {
    if original == current { return true; }
    if (Stack { data: current.data, ..original }) != current { return false; }
    let mut before = original.extras();
    let after = current.extras();
    if after.damage < before.damage { return false; }
    before.damage = after.damage;
    before == after
}

pub(super) fn wear_thorns(shared: &Shared, player: &mut PlayerState, pieces: &[(i32, Stack)]) {
    for &(slot, original) in pieces {
        if let Some(current) = player.inventory.slot(slot).filter(|s| same_thorns_piece(original, *s)) {
            wear_slot(shared, player, slot, current, 2, true);
        }
    }
}

fn planned_armor_wear(plan: Option<&combat::ArmorWearPlan>, slot: i32, stack: Stack) -> Option<i32> {
    plan?.slots.iter().find(|(number, original, _)| *number == slot && *original == stack).map(|(_, _, wear)| *wear)
}

fn plan_thorns_armor_wear(profile: crate::gameplay_catalog::Profile, gear: &crate::players::Gear, damage: f32, source: Source, mut roll: impl FnMut() -> f32) -> Option<combat::ArmorWearPlan> {
    if profile != crate::gameplay_catalog::Profile::Preview26_3 || source != Source::PlayerAttack { return None; }
    let wear = combat::armor_wear(damage);
    let uncertain = gear.worn.iter().skip(1).flatten().any(|stack| {
        let data = stack.extras();
        receives_armor_damage(*stack) && data.level("thorns") > 0 && data.level("unbreaking") > 0 && !data.unbreakable
            && combat::add_damage(*stack, wear).is_none()
    });
    if !uncertain { return None; }
    // Opaque777 near-break/UnbreakingIII: броня, сломанная входящим ударом,
    // не отражает его. Бросок износа общий для предсказания и жертвы.
    let slots = combat::ARMOR_SLOTS.iter().zip(gear.worn.iter().skip(1))
        .filter_map(|((slot, _), stack)| stack.filter(|stack| receives_armor_damage(*stack)).map(|stack| (*slot, stack, combat::wear(&stack, wear, true, &mut roll))))
        .collect();
    Some(combat::ArmorWearPlan { slots })
}

fn thorns_after_planned_wear(gear: &crate::players::Gear, plan: &combat::ArmorWearPlan) -> crate::players::CombatView {
    let mut view = gear.view;
    for (((slot, _), stack), level) in combat::ARMOR_SLOTS.iter().zip(gear.worn.iter().skip(1)).zip(view.thorns.iter_mut()) {
        if let Some(stack) = stack && planned_armor_wear(Some(plan), *slot, *stack)
            .is_some_and(|wear| combat::add_damage(*stack, wear).is_none()) { *level = 0; }
    }
    view
}

#[cfg(test)]
mod thorns_wear_plan_tests {
    use super::*;
    use crate::gameplay_catalog::Profile;

    fn gear(damage: i32, unbreaking: i32) -> crate::players::Gear {
        let mut data = crate::stackdata::Data { damage, ..Default::default() };
        data.set_enchant(crate::stackdata::enchantment_number("thorns").unwrap(), 7);
        if unbreaking > 0 { data.set_enchant(crate::stackdata::enchantment_number("unbreaking").unwrap(), unbreaking); }
        let stack = Stack::new(crate::blocks::item_named("diamond_chestplate").unwrap(), 1).with_extras(data);
        let mut gear = crate::players::Gear::default();gear.worn[2] = Some(stack);gear.view.thorns[1] = 7;gear
    }

    #[test]
    fn thorns_snapshot_follows_the_triggering_slot() {
        let armor = gear(12, 3);
        assert_eq!(thorns_snapshot(&armor, 6), Some((6, armor.worn[2].unwrap())));
        for slot in [4, 5, 7, 8, 9] { assert_eq!(thorns_snapshot(&armor, slot), None); }
    }

    #[test]
    fn queued_thorns_accepts_wear_but_not_replacement() {
        let original = gear(12, 3).worn[2].unwrap();
        for loss in [0, 1, 4] {
            assert!(same_thorns_piece(original, gear(12 + loss, 3).worn[2].unwrap()));
        }
        assert!(!same_thorns_piece(original, gear(1, 3).worn[2].unwrap()));
        assert!(!same_thorns_piece(original, gear(13, 0).worn[2].unwrap()));
        assert!(!same_thorns_piece(original, Stack::new(original.item, 1)));
        assert!(!same_thorns_piece(original, Stack { item: crate::blocks::item_named("iron_chestplate").unwrap(), ..original }));
    }

    #[test]
    fn queued_thorns_charges_twice_then_spares_the_new_chestplate() {
        let shared = Shared::new(World::in_memory(), World::in_memory(), Default::default(), Default::default(), Default::default(),
            crate::ops::Ops::open(std::path::Path::new("tmp/queued-thorns/ops.json")), crate::skins::Settings::default());
        let mut player = PlayerState::new([8; 16], "ThornsSwap".into(), None, None, 0x7f, 8, (0.0, 64.0, 0.0));
        let snapshot = [thorns_snapshot(&gear(12, 0), 6).unwrap()];
        player.inventory.set(6, gear(13, 0).worn[2]);
        for expected in [15, 17] {
            wear_thorns(&shared, &mut player, &snapshot);
            assert_eq!(player.inventory.slot(6).unwrap().extras().damage, expected);
        }
        for replacement in [None, Some(Stack::new(snapshot[0].1.item, 1)), gear(14, 3).worn[2]] {
            player.inventory.set(6, replacement);
            wear_thorns(&shared, &mut player, &snapshot);
            assert_eq!(player.inventory.slot(6), replacement);
        }
    }

    #[test]
    fn same_armor_roll_controls_break_and_reflection() {
        let gear = gear(527, 3);
        for (roll, loss, level) in [(0., 1, 0), (0.99, 0, 7)] {
            let mut calls = 0;
            let plan = plan_thorns_armor_wear(Profile::Preview26_3, &gear, 1., Source::PlayerAttack, || { calls += 1;roll }).unwrap();
            assert_eq!(calls, 1);
            assert_eq!(thorns_after_planned_wear(&gear, &plan).thorns[1], level);
            assert_eq!(planned_armor_wear(Some(&plan), 6, gear.worn[2].unwrap()), Some(loss));
            assert_eq!(calls, 1);
        }
    }

    #[test]
    fn ordinary_and_unbreakable_armor_do_not_consume_new_rolls() {
        for mut gear in [gear(0, 3), gear(527, 0), gear(527, 3)] {
            if gear.worn[2].unwrap().extras().level("unbreaking") > 0 && gear.worn[2].unwrap().extras().damage == 527 {
                let stack = gear.worn[2].unwrap();let mut data = stack.extras();data.unbreakable = true;gear.worn[2] = Some(stack.with_extras(data));
            }
            assert!(plan_thorns_armor_wear(Profile::Preview26_3, &gear, 1., Source::PlayerAttack, || panic!("unexpected new RNG")).is_none());
        }
        assert!(plan_thorns_armor_wear(Profile::Preview26_3, &gear(527, 3), 1., Source::Arrow, || panic!("unrelated source RNG")).is_none());
    }

    #[test]
    fn nearly_broken_elytra_are_not_predicted_as_destroyed_by_melee() {
        for unbreaking in [0, 3] {
            let mut data = crate::stackdata::Data { damage: 431, ..Default::default() };
            data.set_enchant(crate::stackdata::enchantment_number("thorns").unwrap(), 7);
            if unbreaking > 0 { data.set_enchant(crate::stackdata::enchantment_number("unbreaking").unwrap(), unbreaking); }
            let stack = Stack::new(crate::blocks::item_named("elytra").unwrap(), 1).with_extras(data);
            let mut gear = crate::players::Gear::default();gear.worn[2] = Some(stack);gear.view.thorns[1] = 7;
            assert!(!receives_armor_damage(stack));
            assert!(plan_thorns_armor_wear(Profile::Preview26_3, &gear, 1., Source::PlayerAttack, || panic!("elytra must not consume armor RNG")).is_none());
            assert_eq!(thorns_after_armor_wear(Profile::Preview26_3, &gear, 1., Source::PlayerAttack).thorns[1], 7);
        }
    }

    #[test]
    fn changed_stack_or_slot_cannot_reuse_another_armor_roll() {
        let gear = gear(527, 3);let stack = gear.worn[2].unwrap();
        let plan = plan_thorns_armor_wear(Profile::Preview26_3, &gear, 1., Source::PlayerAttack, || 0.99).unwrap();
        let mut data = stack.extras();data.damage = 526;
        assert_eq!(planned_armor_wear(Some(&plan), 6, stack.with_extras(data)), None);
        assert_eq!(planned_armor_wear(Some(&plan), 5, stack), None);
        assert_eq!(planned_armor_wear(None, 6, stack), None);
    }
}

pub(super) fn thorns_after_armor_wear(profile: crate::gameplay_catalog::Profile, gear: &crate::players::Gear, damage: f32, source: Source) -> crate::players::CombatView {
    let mut view = gear.view;
    if profile != crate::gameplay_catalog::Profile::Preview26_3 || source != Source::PlayerAttack { return view; }
    // Opaque777 CI42352080533: сломавшийся от самого удара нагрудник
    // больше не отражает. Без Unbreaking исход известен без броска RNG.
    // Вероятностную судьбу с Unbreaking здесь не предсказываем [проверить].
    let wear = combat::armor_wear(damage);
    for (level, stack) in view.thorns.iter_mut().zip(gear.worn.iter().skip(1)) {
        if *level > 0 && let Some(stack) = stack
            && receives_armor_damage(*stack)
            && stack.extras().level("unbreaking") <= 0
            && combat::add_damage(*stack, wear).is_none()
        {
            *level = 0;
        }
    }
    view
}

pub(super) fn quiet_thorns_feedback_allowed(shared: &Shared, player: &PlayerState) -> bool {
    shared.catalog().profile()==crate::gameplay_catalog::Profile::Preview26_3
        && !crate::plugins::active()
        && player.attrs.value(crate::attributes::ARMOR)==0.0
        && player.attrs.value(crate::attributes::ARMOR_TOUGHNESS)==0.0
        && combat::ARMOR_SLOTS.iter().all(|(slot,_)|player.inventory.slot(*slot).is_none())
}

fn thorns_hits(shared: &Shared, player: &mut PlayerState, view: &crate::players::CombatView, victim_at: (f64, f64, f64), victim: i32) -> Vec<i32> {
    let mut slots = Vec::new();
    let dimension = player.dimension;
    // Opaque777 multiarmor: усиление того же отражения меняет HP, но не повторяет
    // DamageEvent/анимацию. Пока только голый атакующий с HP>5, без прежней очереди.
    let sequential = player.vit.health>5.0 && player.vit.invulnerable<=10 && player.net.hits.is_empty()
        && quiet_thorns_feedback_allowed(shared,player);
    let mut predicted = None;

    for ((slot, _), level) in combat::ARMOR_SLOTS.iter().zip(view.thorns) {
        if level <= 0 || vitals::world_random(shared, dimension) >= 0.15 * level as f32 {
            continue;
        }

        let amount = combat::thorns_damage(level, vitals::world_random(shared, dimension));
        let toward = (victim_at.2 - player.z).atan2(victim_at.0 - player.x).to_degrees() as f32;
        let at = (player.x, player.y, player.z);
        let mut world = shared.world_in(dimension).lock().expect("мир захвачен другим потоком");

        // Остальные игроки видят урон ударившего в такт удара, а не на такт
        // позже, когда он применится у него самого (чёрный ящик, pvp-thorns:
        // «other damage_event» и здоровье в одном сбросе с остальным): урон
        // заранее прикидывается на копии состояния.
        let mut probe = predicted.take().unwrap_or_else(||player.vit.clone());
        let quiet_thorns = sequential && probe.invulnerable>10;
        let immune = player.game_mode == GAME_MODE_CREATIVE || player.game_mode == GAME_MODE_SPECTATOR;
        let points: i32 = combat::ARMOR_SLOTS.iter().filter_map(|(slot, _)| player.inventory.slot(*slot)).map(|stack| combat::protection_points(&stack.extras(), Source::Thorns)).sum();
        // Тот же расчёт, что у настоящего удара (hit_by_breached): броня и чары.
        let (armor, toughness) = (player.attrs.value(crate::attributes::ARMOR) as f32, player.attrs.value(crate::attributes::ARMOR_TOUGHNESS) as f32);
        let accepted = probe.hurt(combat::mitigated_damage(amount, armor, toughness, points, Source::Thorns, 1.0), Source::Thorns, immune).is_some();

        let announced = accepted && !quiet_thorns;
        if announced {
            let (type_id, culprit, direct) = vitals::damage_fields(Source::Thorns, victim, 0);

            world.note_player_damaged(player.entity_id, type_id, culprit, direct);
        }
        if accepted {
            player.net.announced_health = Some(probe.health);
            shared.players.lock().expect("список игроков захвачен другим потоком").set_health(&player.uuid, probe.health);
        }

        // Звуки идут в журнал сразу: клиенты получат их в этом же такте.
        if !quiet_thorns { world.note_sound_player_except(at, "minecraft:entity.player.hurt", 1.0, 1.0, player.entity_id); }
        if sequential { predicted=Some(probe); }
        world.note_sound_player_at(at, "minecraft:enchant.thorns.hit", 1.0, 1.0);
        drop(world);

        player.net.hits.push(vitals::Pending {
            amount,
            source: Source::Thorns,
            direct: victim,
            cause: 0,
            hurt_yaw: Some((toward - player.yaw).rem_euclid(360.0)),
            push: {
                let away = (player.x - victim_at.0, player.z - victim_at.2);
                let length = away.0.hypot(away.1);

                Some(if length > 1.0e-6 { (away.0 / length, away.1 / length) } else { crate::mob::look_direction(player.yaw) })
            },
            announced, quiet_thorns,
            killer: shared.players.lock().expect("список игроков захвачен другим потоком").by_entity(victim).map(|(member, _)| (member.name.clone(), member.uuid)),
        });
        slots.push(*slot);
    }

    slots
}

#[cfg(test)]
mod multi_thorns_feedback_tests {
    use super::*;
    use crate::gameplay_catalog::{Catalog, Profile};

    #[tokio::test]
    async fn several_thorns_pieces_publish_actual_health_and_one_damage_animation() {
        // Opaque777 multiarmor: 1/2/4 детали, один DamageEvent у обоих наблюдателей.
        for count in [1, 2, 4] {
            let catalog=Catalog::new(Profile::Preview26_3);
            let shared=Shared::new(World::in_memory_with_catalog(catalog),World::in_memory_with_catalog(catalog),
                Default::default(),Default::default(),Default::default(),
                crate::ops::Ops::open(std::path::Path::new("tmp/multi-thorns/ops.json")),crate::skins::Settings::default());
            let mut p=PlayerState::new_for_catalog([83;16],"BareAttacker".into(),None,None,0x7f,83,(0.5,64.,1.5),catalog);
            p.entity_id=83;p.game_mode=GAME_MODE_SURVIVAL;p.on_ground=true;p.awaiting_teleport=false;
            shared.players.lock().unwrap().join(p.member(),p.entity_id).unwrap();
            let mut view=crate::players::CombatView::default();view.thorns[..count].fill(7);
            assert_eq!(thorns_hits(&shared,&mut p,&view,(0.5,64.,3.5),84).len(),count);
            assert_eq!(p.net.hits.len(),count);assert_eq!(p.vit.health,20.);
            let published=p.net.announced_health.unwrap();let mut out=Outgoing::capture();
            vitals::tick(&mut out,&shared,&mut p).await.unwrap();
            assert_eq!(published,p.vit.health,"published reflection health for {count} pieces");
            let mut bytes=out.queued();let mut damage=0;let mut animation=0;
            while !bytes.is_empty() {
                let packet=read_packet(&mut bytes).await.unwrap();
                if packet.id==0x19 {damage+=1;}
                if packet.id==0x2a {animation+=1;}
            }
            assert_eq!(damage,1,"real self damage packets for {count} pieces");
            assert_eq!(animation,1,"real self hurt animation for {count} pieces");
        }
    }
}

#[cfg(test)]
mod itemaudit4_thorns_tests {
    use super::*;
    #[test]
    fn lethal_thorns_credits_player_and_looting_before_drops() {
        let shared = Shared::new(World::in_memory(), World::in_memory(), Default::default(), Default::default(), Default::default(),
            crate::ops::Ops::open(std::path::Path::new("tmp/enchant-thorns-credit/ops.json")), crate::skins::Settings::default());
        let mut player = PlayerState::new([8; 16], "ThornsAudit".into(), None, None, 0x7f, 8, (0.0, 64.0, 0.0));
        let mut thorns = crate::stackdata::Data::default();
        thorns.set_enchant(crate::stackdata::enchantment_number("thorns").unwrap(), 11);
        player.inventory.set(6, Some(Stack::new(blocks::item_named("diamond_chestplate").unwrap(), 1).with_extras(thorns)));
        let mut looting = crate::stackdata::Data::default();
        looting.set_enchant(crate::stackdata::enchantment_number("looting").unwrap(), 3);
        player.inventory.set(inventory::FIRST_HOTBAR, Some(Stack::new(blocks::item_named("diamond_sword").unwrap(), 1).with_extras(looting)));
        let mut mob = crate::mob::Mob::new(99, crate::mob::Kind::Breeze, (0.0, 64.0, 2.0));
        mob.vitals.health = 1.0;
        shared.items_in(player.dimension).lock().unwrap().add_mob(mob);
        retaliate(&shared, &mut player, Source::MobAttack, 99);
        let items = shared.items_in(player.dimension).lock().unwrap();
        let dead = &items.mobs()[0];
        assert!(dead.is_dead());
        assert_eq!(dead.kill_credit, Some(player.uuid));
        assert!(dead.pending_xp > 0);
        assert!(dead.events.iter().any(|event| matches!(event, crate::mob::Event::Loot(stacks)
            if stacks.iter().any(|stack| blocks::item_name(stack.item) == Some("breeze_rod") && stack.count >= 4))));
    }

    #[test]
    fn sweeping_kills_use_main_hand_looting_for_every_neighbour() {
        for level in [0, 3] {
            let mut player = PlayerState::new([8; 16], "SweepAudit".into(), None, None, 0x7f, 8, (0.0, 64.0, 0.0));
            let mut data = crate::stackdata::Data::default();
            data.set_enchant(crate::stackdata::enchantment_number("looting").unwrap(), level);
            player.inventory.set(inventory::FIRST_HOTBAR, Some(Stack::new(blocks::item_named("diamond_sword").unwrap(), 1).with_extras(data)));
            let main = MainTarget { entity_id: 100, feet: (0.0, 64.0, 2.0), size: (0.6, 1.8) };
            let mut items = crate::items::Items::new();
            for id in 10..74 {
                let mut cow = crate::mob::Mob::new(id, crate::mob::Kind::Cow, (0.5, 64.0, 2.0));
                cow.vitals.health = 1.0;
                items.add_mob(cow);
            }
            sweep_mobs(&mut items, &mut player, &main, 2.0);
            let mut increased = false;
            for dead in items.mobs() {
                assert!(dead.is_dead());
                assert_eq!(dead.kill_credit, Some(player.uuid));
                assert_eq!(dead.looting, level);
                assert!(dead.pending_xp > 0);
                for event in &dead.events {
                    if let crate::mob::Event::Loot(stacks) = event {
                        for stack in stacks.iter().filter(|stack| blocks::item_name(stack.item) == Some("beef")) {
                            assert!((1..=3 + level).contains(&stack.count));
                            increased |= stack.count > 3;
                        }
                    }
                }
            }
            assert_eq!(increased, level > 0);
        }
    }

    #[test]
    fn thorns_retaliates_to_ranged_and_mob_attacks_without_recursion() {
        for source in [Source::Arrow,Source::Trident,Source::MobAttack] {
            let shared=Shared::new(World::in_memory(),World::in_memory(),Default::default(),Default::default(),Default::default(),crate::ops::Ops::open(std::path::Path::new("tmp/itemaudit4/no-ops-thorns.json")),crate::skins::Settings::default());
            let mut p=PlayerState::new([8;16],"ThornsAudit".into(),None,None,0x7f,8,(0.0,64.0,0.0));p.game_mode=GAME_MODE_SURVIVAL;
            let mut data=crate::stackdata::Data::default();data.set_enchant(crate::stackdata::enchantment_number("thorns").unwrap(),11);
            p.inventory.set(6,Some(Stack::new(blocks::item_named("diamond_chestplate").unwrap(),1).with_extras(data)));
            shared.items_in(p.dimension).lock().unwrap().add_mob(crate::mob::Mob::new(99,crate::mob::Kind::Skeleton,(0.0,64.0,2.0)));
            retaliate(&shared,&mut p,source,99);
            let health=shared.items_in(p.dimension).lock().unwrap().mobs()[0].vitals.health;
            assert!((15.0..=19.0).contains(&health));assert_eq!(p.inventory.slot(6).unwrap().extras().damage,2);
            retaliate(&shared,&mut p,Source::Thorns,99);assert_eq!(p.inventory.slot(6).unwrap().extras().damage,2);
        }
        assert!(combat::shield_blocks(Source::Thorns));
    }
}

#[cfg(test)]
mod combat_777_projectile_tests {
    use super::*;
    use crate::gameplay_catalog::{Catalog, Profile};

    #[tokio::test]
    async fn projectile_damage_keeps_shooter_credit_and_uses_observed_direct_entity_in_263() {
        for profile in [Profile::Java26_1_2, Profile::Preview26_3] {
            let catalog=Catalog::new(profile);
            let shared=Shared::new(World::in_memory_with_catalog(catalog),World::in_memory_with_catalog(catalog),
                Default::default(),Default::default(),Default::default(),
                crate::ops::Ops::open(Path::new("tmp/combat777-projectile/ops.json")),crate::skins::Settings::default());
            shared.difficulty.store(2,std::sync::atomic::Ordering::Relaxed);
            let mut player=PlayerState::new_for_catalog([71;16],"Victim".into(),None,None,0,71,(0.5,64.0,0.5),catalog);
            player.entity_id=71;
            player.game_mode=GAME_MODE_SURVIVAL;
            player.on_ground=true;
            let strike=PlayerStrike { kinetic: None,
                victim:71,attacker:2,projectile:Some(42),attacker_uuid:[2;16],attacker_name:"Archer".into(),
                from:(0.5,65.0,-1.5),yaw:0.0,damage:5.0,source:Source::Arrow,extra_knockback:0.0,
                weapon:None,disables_shield_ticks:0,breach_scale:1.0,fire_ticks:0,ignores_shield:false,
                thorns_slots:Vec::new(), armor_wear_plan: None,effects:Vec::new(),
            };
            let mut out=Outgoing::capture();
            take_strike(&mut out,&shared,&mut player,&strike).await.unwrap();
            assert_eq!(player.vit.health,15.0);
            let direct=if profile==Profile::Preview26_3 {42}else{2};
            let expected=vitals::damage_packet(71,Source::Arrow,direct,2,None);
            let mut queued=out.queued();
            let mut actual=Vec::new();
            while !queued.is_empty() {
                let packet=read_packet(&mut queued).await.unwrap();
                if packet.id==0x19 {actual.push(packet.body);}
            }
            assert_eq!(actual,vec![expected]);
            player.vit.invulnerable=0;
            shared.ticks.send_replace(20);
            player.inventory.set(6,Some(Stack::new(blocks::item_named("diamond_chestplate").unwrap(),1)));
            take_strike(&mut Outgoing::capture(),&shared,&mut player,&strike).await.unwrap();
            assert_eq!(player.inventory.slot(6).unwrap().extras().damage,1);
            let mut slot_ticks=Vec::new();
            for now in 20..=21 {
                shared.ticks.send_replace(now);
                let mut out=Outgoing::capture();
                vitals::tick(&mut out,&shared,&mut player).await.unwrap();
                let mut bytes=out.queued();
                while !bytes.is_empty() {
                    let packet=read_packet(&mut bytes).await.unwrap();
                    if packet.id==SET_CONTAINER_SLOT {
                        let mut cursor=Cursor::new(packet.payload());cursor.varint();cursor.varint();
                        if cursor.u16()==Some(6) {slot_ticks.push(now);}
                    }
                }
            }
            assert_eq!(slot_ticks,vec![if profile==Profile::Preview26_3 {21}else{20}]);
        }
    }
}

#[cfg(test)]
mod real_damage_armor_tests {
    use super::*;

    fn scene(item: &str, damage: i32, enchant: Option<&str>) -> (Shared, PlayerState) {
        let catalog = crate::gameplay_catalog::Catalog::new(crate::gameplay_catalog::Profile::Preview26_3);
        let shared = Shared::new(World::in_memory_with_catalog(catalog), World::in_memory_with_catalog(catalog),
            Default::default(), Default::default(), Default::default(),
            crate::ops::Ops::open(Path::new("tmp/real-armor/ops.json")), crate::skins::Settings::default());
        shared.difficulty.store(2,std::sync::atomic::Ordering::Relaxed);
        let mut player = PlayerState::new_for_catalog([71;16], "Armor".into(), None, None, 0, 71, (0.5,64.0,0.5), catalog);
        player.entity_id = 71;
        player.game_mode = GAME_MODE_SURVIVAL;player.on_ground = true;
        let mut data = crate::stackdata::Data {damage, ..Default::default()};
        if let Some(enchant) = enchant { data.set_enchant(crate::stackdata::enchantment_number(enchant).unwrap(), 4); }
        player.inventory.set(6, Some(Stack::new(blocks::item_named(item).unwrap(),1).with_extras(data)));
        shared.players.lock().unwrap().join(player.member(),player.entity_id).unwrap();
        vitals::update_equipment(&mut player,0);
        (shared,player)
    }

    #[tokio::test]
    async fn broken_projectile_protection_cannot_mitigate_the_same_arrow() {
        for enchant in [None,Some("projectile_protection")] {
            let (shared,mut player) = scene("diamond_chestplate",527,enchant);
            let strike = PlayerStrike {kinetic:None,projectile:Some(77),victim:71,attacker:72,attacker_uuid:[72;16],
                attacker_name:"Archer".into(),from:(0.5,64.0,-3.5),yaw:0.,damage:5.,source:Source::Arrow,
                extra_knockback:0.,weapon:None,disables_shield_ticks:0,breach_scale:1.,fire_ticks:0,
                ignores_shield:false,thorns_slots:Vec::new(),armor_wear_plan:None,effects:Vec::new()};
            take_strike(&mut Outgoing::capture(),&shared,&mut player,&strike).await.unwrap();
            assert!(player.inventory.slot(6).is_none());assert_eq!(player.vit.health,15.);
            assert!(player.net.check_support.is_none());
        }
    }

    #[tokio::test]
    async fn explosion_wears_armor_before_mitigation_and_preserves_elytra() {
        for (item,initial,enchant) in [("diamond_chestplate",0,None),("diamond_chestplate",527,None),
            ("diamond_chestplate",527,Some("blast_protection")),("elytra",431,None)] {
            let (shared,mut player) = scene(item,initial,enchant);
            vitals::hit(&mut Outgoing::capture(),&shared,&mut player,9.748291,Source::Explosion,77).await.unwrap();
            if item=="elytra" {assert_eq!(player.inventory.slot(6).unwrap().extras().damage,431);}
            else if initial==527 {assert!(player.inventory.slot(6).is_none());}
            else {assert_eq!(player.inventory.slot(6).unwrap().extras().damage,2);}
            if initial>0 {assert_eq!(player.vit.health,20.-9.748291);}
        }
    }

    #[tokio::test]
    async fn real_explosion_armor_wear_and_hp_follow_all_four_difficulties() {
        // Ожидаемые f32 HP взяты из настоящих TNTcart записей обоих клиентов.
        for (difficulty,wear,hp) in [(0,0,0x41a00000u32),(1,1,0x41774180u32),(2,2,0x413d9c73u32),(3,3,0x40d45798u32)] {
            let (shared,mut player)=scene("diamond_chestplate",0,None);
            shared.difficulty.store(difficulty,std::sync::atomic::Ordering::Relaxed);
            let done=vitals::hit(&mut Outgoing::capture(),&shared,&mut player,9.748291,Source::Explosion,77).await.unwrap();
            assert_eq!(done.is_some(),difficulty!=0);
            assert_eq!(player.inventory.slot(6).unwrap().extras().damage,wear);
            assert_eq!(player.vit.health.to_bits(),hp);
        }
    }

    #[tokio::test]
    async fn immune_and_rejected_repeat_explosion_do_not_wear_armor() {
        let (shared,mut player) = scene("diamond_chestplate",0,None);
        player.game_mode=GAME_MODE_CREATIVE;
        assert!(vitals::hit(&mut Outgoing::capture(),&shared,&mut player,10.,Source::Explosion,77).await.unwrap().is_none());
        assert_eq!(player.inventory.slot(6).unwrap().extras().damage,0);
        player.game_mode=GAME_MODE_SURVIVAL;
        assert!(vitals::hit(&mut Outgoing::capture(),&shared,&mut player,10.,Source::Explosion,77).await.unwrap().is_some());
        let health=player.vit.health;let wear=player.inventory.slot(6).unwrap().extras().damage;
        assert!(vitals::hit(&mut Outgoing::capture(),&shared,&mut player,10.,Source::Explosion,77).await.unwrap().is_none());
        assert_eq!(player.vit.health,health);assert_eq!(player.inventory.slot(6).unwrap().extras().damage,wear);
    }
}
