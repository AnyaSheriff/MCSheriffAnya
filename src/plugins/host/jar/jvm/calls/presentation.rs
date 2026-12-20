// Операции SDK игрока и оформления. Срез в каждой ветви проверяет число
// аргументов до вызова ядра, включая пустой запрос числа мест на сервере.
use super::{bad, bit, block, finite, flag, location, number};
use crate::plugins::api::{
    PluginCtx,
    mcsa::api::{
        attributes::{Host as _, Modifier},
        player::{Host as _, PotionEffect, State},
        presentation::{BossBar, Host as _, Objective, Score, TabComponent, Team},
        types as wit,
        world::{Host as _, ParticleSpread},
    },
};

fn finite32(a: &[String], i: usize) -> Result<f32, String> {
    let value = finite(a, i)? as f32;
    value.is_finite().then_some(value).ok_or_else(bad)
}

fn player_state(state: State) -> Vec<String> {
    // RemotePlayer читает десять полей состояния, затем по шесть полей эффекта.
    let mut fields = vec![
        state.fire_ticks.to_string(), bit(state.dead), bit(state.sneaking), bit(state.on_ground),
        bit(state.in_water), bit(state.in_lava), bit(state.in_rain), state.eye_height.to_string(),
        bit(state.using_item), bit(state.off_hand),
    ];
    for effect in state.effects {
        fields.extend([
            effect.kind, effect.duration.to_string(), effect.amplifier.to_string(),
            bit(effect.ambient), bit(effect.particles), bit(effect.icon),
        ]);
    }
    fields
}

pub(super) fn call(ctx: &mut PluginCtx, op: u16, a: &[String]) -> Result<Vec<String>, String> {
    let mut out = Vec::new();
    match (op, a) {
        (3, [uuid, _, _, _, _, _, _]) => out.push(bit(ctx.teleport(uuid.clone(), location(a, 1, true)?))),
        (10, [uuid]) => out.push(ctx.operator_level(uuid.clone()).unwrap_or_default().to_string()),
        (11, [uuid, _]) => {
            let mode = match number::<u8>(a, 1)? {
                0 => wit::GameMode::Survival,
                1 => wit::GameMode::Creative,
                2 => wit::GameMode::Adventure,
                3 => wit::GameMode::Spectator,
                _ => return Err(bad()),
            };
            out.push(bit(ctx.set_game_mode(uuid.clone(), mode)));
        }
        (12, [uuid]) => {
            let info = ctx.get_player_info(uuid.clone()).ok_or("Игрок отсутствует")?;
            // В SDK getHealth возвращает double, хотя ядро хранит здоровье в f32.
            out.push(f64::from(info.health).to_string());
        }
        (20, [uuid, reason]) => out.push(bit(ctx.kick(uuid.clone(), reason.clone()))),
        (21, [uuid, _, item, _]) => {
            let count = number(a, 3)?;
            let stack = (count != 0).then(|| wit::ItemStack { item: item.clone(), count });
            ctx.set_inventory_slot(uuid.clone(), number(a, 1)?, stack)?;
        }
        (27, [uuid, text]) => out.push(bit(ctx.send_component(uuid.clone(), text.clone()))),
        (28, [uuid, text]) => out.push(bit(ctx.set_action_bar(uuid.clone(), text.clone()))),
        (29, [uuid, _]) => ctx.set_health(uuid.clone(), finite(a, 1)?)?,
        (30, [uuid, kind, _, _, _, _, _]) => {
            ctx.add_potion_effect(uuid.clone(), PotionEffect {
                kind: kind.clone(), duration: number(a, 2)?, amplifier: number(a, 3)?,
                ambient: flag(a, 4)?, particles: flag(a, 5)?, icon: flag(a, 6)?,
            })?;
            out.push(bit(true));
        }
        (31, [uuid, kind]) => ctx.remove_potion_effect(uuid.clone(), kind.clone())?,
        (42 | 122, [uuid, name]) => {
            let snapshot = ctx.get(uuid.clone(), name.clone())?;
            if op == 42 {
                out.extend([snapshot.base.to_string(), snapshot.value.to_string()]);
            }
            for modifier in snapshot.modifiers {
                out.extend([modifier.id, modifier.amount.to_string(), modifier.operation.to_string()]);
            }
        }
        (43, [uuid, name, _]) => ctx.set_base(uuid.clone(), name.clone(), finite(a, 2)?)?,
        (44, [uuid, name, id, _, _]) => {
            ctx.add(uuid.clone(), name.clone(), Modifier {
                id: id.clone(), amount: finite(a, 3)?, operation: number(a, 4)?,
            })?;
        }
        (45, [uuid, name, id]) => ctx.remove(uuid.clone(), name.clone(), id.clone())?,
        (58, [uuid, id, prefix, suffix, color, visibility, members @ ..]) if members.len() <= 1024 => {
            out.push(bit(ctx.set_team(uuid.clone(), Team {
                id: id.clone(), prefix: prefix.clone(), suffix: suffix.clone(),
                color: color.clone(), visibility: visibility.clone(), members: members.to_vec(),
            })));
        }
        (59, [uuid, id]) => out.push(bit(ctx.remove_team(uuid.clone(), id.clone()))),
        (62, [uuid]) => {
            if let Some(info) = ctx.get_player_info(uuid.clone()) {
                out.extend([info.food.to_string(), info.level.to_string(), info.exp.to_string()]);
            }
        }
        (63, [uuid, _, _, _, _]) => {
            if let Some(action) = ctx.get_bed_action(uuid.clone(), block(a, 1)?) {
                let bed = action.bed;
                out.extend([
                    (bed.dimension as u8).to_string(), bed.x.to_string(), bed.y.to_string(), bed.z.to_string(),
                    action.problem.to_string(), bit(action.can_spawn), bit(action.can_sleep),
                ]);
            }
        }
        (64, [uuid, _, _, _, _, _, _]) => {
            // Последнее поле отличает установку точки от сброса. Наклон SDK не передаёт.
            let mut to = location(a, 1, false)?;
            to.yaw = Some(finite32(a, 5)?);
            to.pitch = Some(0.0);
            ctx.set_respawn(uuid.clone(), flag(a, 6)?.then_some(to))?;
        }
        (65, [uuid]) => out = player_state(ctx.get_state(uuid.clone())?),
        (66, [uuid, _]) => ctx.set_fire_ticks(uuid.clone(), number(a, 1)?)?,
        (67, [uuid, _]) => ctx.damage(uuid.clone(), finite(a, 1)?)?,
        (68, [uuid, _]) => ctx.give_experience(uuid.clone(), number(a, 1)?)?,
        (89, [uuid]) => {
            let flight = ctx.get_flight(uuid.clone())?;
            out.extend([bit(flight.allowed), bit(flight.flying), flight.fall_damage.to_string()]);
        }
        (90, [uuid, _, _]) => ctx.set_flight(uuid.clone(), number(a, 1)?, number(a, 2)?)?,
        (115, [uuid]) => out.push(bit(ctx.inside_vehicle(uuid.clone())?)),
        (116, [uuid]) => out.extend(ctx.vehicle(uuid.clone())?),
        (117, [uuid, _]) => ctx.set_silent(uuid.clone(), flag(a, 1)?)?,
        (118, [uuid]) => out.push(bit(ctx.get_silent(uuid.clone())?)),
        (162, [uuid, id, title, _, color, style]) => {
            out.push(bit(ctx.set_boss_bar(uuid.clone(), BossBar {
                id: id.clone(), title: title.clone(), progress: finite32(a, 3)?,
                color: color.clone(), style: style.clone(),
            })));
        }
        (163, [uuid, id]) => out.push(bit(ctx.remove_boss_bar(uuid.clone(), id.clone()))),
        (164, [uuid]) => {
            let ping = ctx.get_player_info(uuid.clone()).map_or(0, |info| info.ping);
            out.push(ping.min(i32::MAX as u32).to_string());
        }
        (165, []) => out.push(ctx.get_server_info().max_players.to_string()),
        (166, [uuid]) => out.push(ctx.get_player_info(uuid.clone()).map(|info| info.display_name).unwrap_or_default()),
        (167, [uuid, text]) => out.push(bit(ctx.set_display_name(uuid.clone(), text.clone()))),
        (168, [uuid, text]) => out.push(bit(ctx.set_player_list_name(uuid.clone(), text.clone()))),
        (169, [uuid, header, footer]) => {
            out.push(bit(ctx.set_tab_header_footer(uuid.clone(), header.clone(), footer.clone())));
        }
        (170, [uuid, id, title]) => {
            let objective = Objective { id: id.clone(), title: title.clone(), hearts: false };
            out.push(bit(ctx.set_objective(uuid.clone(), objective)));
        }
        (171, [uuid, id]) => out.push(bit(ctx.remove_objective(uuid.clone(), id.clone()))),
        (172, [uuid, slot, id]) => {
            let objective = (!id.is_empty()).then(|| id.clone());
            out.push(bit(ctx.set_display_slot(uuid.clone(), slot.clone(), objective)));
        }
        (173, [uuid, objective, holder, _, format]) => {
            out.push(bit(ctx.set_score(uuid.clone(), Score {
                objective: objective.clone(), holder: holder.clone(), value: number(a, 3)?,
                display: None, number: (!format.is_empty()).then(|| format.clone()),
            })));
        }
        (174, [uuid, objective, holder]) => {
            out.push(bit(ctx.remove_score(uuid.clone(), objective.clone(), holder.clone())));
        }
        (176, [uuid, part]) => {
            let part = match part.as_str() {
                "name" => TabComponent::ListName,
                "header" => TabComponent::Header,
                "footer" => TabComponent::Footer,
                _ => return Err(bad()),
            };
            out.push(ctx.get_tab_component(uuid.clone(), part).unwrap_or_default());
        }
        (175, [_, _, _, _, name, _, _, _, _, _]) => {
            let spread = ParticleSpread {
                dx: finite(a, 6)?, dy: finite(a, 7)?, dz: finite(a, 8)?, speed: finite32(a, 9)?,
            };
            ctx.spawn_particle_with_speed(location(a, 0, false)?, name.clone(), number(a, 5)?, spread)?;
        }
        _ => return Err(bad()),
    }
    Ok(out)
}
