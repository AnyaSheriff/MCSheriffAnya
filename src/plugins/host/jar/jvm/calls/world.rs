// Мир и сущности в том же порядке полей, что и у Bukkit SDK в adapter.c.
use super::{arg, bad, bit, block, dimension, finite, flag, item, item_fields, location, number};
use crate::plugins::api::{
    PluginCtx,
    mcsa::api::{
        entities::{Host as _, Snapshot, Vector},
        world::{Border, Host as _},
    },
};

fn scalar(a: &[String], i: usize) -> Result<f32, String> {
    let value = finite(a, i)? as f32;
    value.is_finite().then_some(value).ok_or_else(bad)
}

fn velocity(a: &[String], i: usize) -> Result<Vector, String> {
    Ok(Vector { x: finite(a, i)?, y: finite(a, i + 1)?, z: finite(a, i + 2)? })
}

fn snapshot(state: Snapshot) -> [String; 16] {
    let at = state.at;
    [
        state.uuid,
        state.kind,
        (at.dimension as u8).to_string(),
        at.x.to_string(),
        at.y.to_string(),
        at.z.to_string(),
        at.yaw.unwrap_or_default().to_string(),
        at.pitch.unwrap_or_default().to_string(),
        state.width.to_string(),
        state.height.to_string(),
        state.health.to_string(),
        bit(state.living),
        bit(state.hostile),
        bit(state.animal),
        state.shooter,
        bit(state.embedded),
    ]
}

pub(super) fn call(ctx: &mut PluginCtx, op: u16, a: &[String]) -> Result<Vec<String>, String> {
    let text = |i| arg(a, i).map(str::to_owned);
    let optional = |i| arg(a, i).map(|s| (!s.is_empty()).then(|| s.to_owned()));
    let mut out = Vec::new();
    // Проверяем число полей до возможного изменения мира.
    match (op, a.len()) {
        (13, 4) => out.push(ctx.get_block(block(a, 0)?).ok_or("Чанк не загружен")?),
        (14, 5) => ctx.set_block(block(a, 0)?, text(4)?)?,
        (15, 1) => {
            let at = ctx.spawn_location(dimension(a, 0)?);
            out.extend([at.x.to_string(), at.y.to_string(), at.z.to_string()]);
        }
        (16, 1) => out.push(ctx.time(dimension(a, 0)?).to_string()),
        (17, 2) => ctx.set_time(dimension(a, 0)?, number(a, 1)?),
        (18, 1) => out.push(ctx.weather(dimension(a, 0)?)),
        (19, 2) => ctx.set_weather(dimension(a, 0)?, text(1)?, 12_000)?,
        (32, 1) => {
            let border = ctx.get_border(dimension(a, 0)?);
            out.extend([border.size.to_string(), border.center_x.to_string(), border.center_z.to_string()]);
        }
        (33, 4) => {
            let border = Border { size: finite(a, 1)?, center_x: finite(a, 2)?, center_z: finite(a, 3)? };
            ctx.set_border(dimension(a, 0)?, border)?;
        }
        (69, 4) => {
            let state = ctx.block_details(block(a, 0)?)?;
            out.extend([
                state.data,
                state.sky.to_string(),
                state.light.to_string(),
                bit(state.liquid),
                bit(state.passable),
                state.age.to_string(),
                state.max_age.to_string(),
            ]);
        }
        (70, 7) => out.push(bit(ctx.update_block(block(a, 0)?, text(4)?, flag(a, 5)?, flag(a, 6)?)?)),
        (71, 4) => ctx.random_tick(block(a, 0)?)?,
        (72, 3) => out.push(bit(ctx.chunk_loaded(dimension(a, 0)?, number(a, 1)?, number(a, 2)?))),
        (73, 3) => out.push(ctx.highest_block(dimension(a, 0)?, number(a, 1)?, number(a, 2)?)?.to_string()),
        (74, 0) => out.push(ctx.random_tick_speed().to_string()),
        (75, 7) => ctx.play_sound(location(a, 0, false)?, text(4)?, scalar(a, 5)?, scalar(a, 6)?)?,
        (76, 1) => {
            let v = ctx.velocity(text(0)?)?;
            out.extend([v.x.to_string(), v.y.to_string(), v.z.to_string()]);
        }
        (77, 4) => ctx.set_velocity(text(0)?, velocity(a, 1)?)?,
        (78, 1) => ctx.remove(text(0)?)?,
        (79, 8) => out.push(ctx.drop_item(location(a, 0, false)?, item(a, 4)?, flag(a, 7)?)?),
        (80, 1) => out.extend(item_fields(Some(ctx.item_stack(text(0)?)?))),
        (81, 4) => ctx.set_item_stack(text(0)?, item(a, 1)?)?,
        (82, 1) => {
            let at = ctx.item_location(text(0)?)?;
            out.extend([(at.dimension as u8).to_string(), at.x.to_string(), at.y.to_string(), at.z.to_string()]);
        }
        (83, 5) => out.push(bit(ctx.item_teleport(text(0)?, location(a, 1, false)?)?)),
        (84, 1) => out.push(bit(ctx.valid(text(0)?))),
        (86, 9) => ctx.spawn_particle(
            location(a, 0, false)?, text(4)?, number(a, 5)?, finite(a, 6)?, finite(a, 7)?, finite(a, 8)?,
        )?,
        (87, 4) => out.push(bit(ctx.break_naturally(block(a, 0)?)?)),
        (91, 10) => {
            if let Some(hit) = ctx.ray_blocks(
                location(a, 0, false)?,
                finite(a, 4)?,
                finite(a, 5)?,
                finite(a, 6)?,
                finite(a, 7)?,
                number(a, 8)?,
                flag(a, 9)?,
            )? {
                out.extend([
                    hit.x.to_string(),
                    hit.y.to_string(),
                    hit.z.to_string(),
                    hit.block.x.to_string(),
                    hit.block.y.to_string(),
                    hit.block.z.to_string(),
                    hit.face.to_string(),
                ]);
            }
        }
        (92, 1) => out.push(ctx.monster_limit(dimension(a, 0)?).to_string()),
        (93, 2) => ctx.set_monster_limit(dimension(a, 0)?, number(a, 1)?)?,
        (94, 1) => out.extend(snapshot(ctx.describe(text(0)?)?)),
        (95, 1) => {
            let states = ctx.in_world(dimension(a, 0)?)?;
            // В кадре 8192 поля вместе с «ok». Нельзя выдавать игроку неполный список.
            if states.len() > (8192 - 1) / 16 {
                return Err("Список сущностей не помещается в один ответ JVM".into());
            }
            out.extend(states.into_iter().flat_map(snapshot));
        }
        (96, 1) => {
            let effects = ctx.effects(text(0)?)?;
            if effects.len() > (8192 - 1) / 6 {
                return Err("Список эффектов не помещается в один ответ JVM".into());
            }
            for effect in effects {
                out.extend([
                    effect.kind,
                    effect.duration.to_string(),
                    effect.amplifier.to_string(),
                    bit(effect.ambient),
                    bit(effect.particles),
                    bit(effect.icon),
                ]);
            }
        }
        (97, 2) => {
            // Отсутствие экипировки кодируется пустым ответом, в инвентаре лошади — тройкой полей.
            if let Some(stack) = ctx.equipment(text(0)?, number(a, 1)?)? {
                out.extend(item_fields(Some(stack)));
            }
        }
        (98, 2) => ctx.set_health(text(0)?, finite(a, 1)?)?,
        (99, 7) => out.push(bit(ctx.teleport(text(0)?, location(a, 1, true)?)?)),
        (100, 2) => ctx.set_arrow_critical(text(0)?, flag(a, 1)?)?,
        (101, 4) => ctx.set_potion_item(text(0)?, item(a, 1)?)?,
        (102, 5) => out.push(ctx.launch(text(0)?, text(1)?, velocity(a, 2)?)?),
        (103, 3) => match arg(a, 1)? {
            "0" => ctx.set_explosive(text(0)?, Some(scalar(a, 2)?), None)?,
            "1" => ctx.set_explosive(text(0)?, None, Some(flag(a, 2)?))?,
            _ => return Err(bad()),
        },
        (104, 1) => {
            let horse = ctx.horse(text(0)?)?;
            out.extend([bit(horse.tamed), bit(horse.chest)]);
            out.extend(horse.items.into_iter().flat_map(item_fields));
        }
        (105, 5) => {
            let stack = item(a, 2)?;
            ctx.set_horse_item(text(0)?, number(a, 1)?, (stack.count != 0).then_some(stack))?;
        }
        (106, 3) => match arg(a, 1)? {
            "0" => ctx.tame_horse(text(0)?, flag(a, 2)?)?,
            "1" => ctx.set_horse_owner(text(0)?, optional(2)?)?,
            _ => return Err(bad()),
        },
        (107, 7) => out.push(ctx.create_mob(location(a, 0, true)?, text(6)?)?),
        (108, 2) => ctx.finish_mob(text(0)?, flag(a, 1)?)?,
        (110, 3) => ctx.mob_control(text(0)?, number(a, 1)?, number(a, 2)?)?,
        (111, 1) => out.extend(ctx.get_target(text(0)?)?),
        (112, 2) => ctx.set_target(text(0)?, optional(1)?)?,
        (114, 1) => out.extend(ctx.cloud_potion(text(0)?)?),
        (161, 4) => {
            // BlockReads.decode ожидает серии (длина, имя) в порядке обхода куба 8³.
            let mut blocks = ctx.block_cube(block(a, 0)?)?.into_iter().peekable();
            while let Some(name) = blocks.next() {
                let mut count = 1;
                while blocks.next_if_eq(&name).is_some() {
                    count += 1;
                }
                out.extend([count.to_string(), name]);
            }
        }
        _ => return Err(bad()),
    }
    Ok(out)
}
