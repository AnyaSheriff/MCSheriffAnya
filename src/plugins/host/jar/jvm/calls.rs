//! Номера и порядок полей совпадают с собственным Bukkit SDK в adapter.c.
//! Применяем те же проверки, что и при вызове игрового API из WebAssembly.
use std::str::FromStr;

use crate::plugins::api::{
    PluginCtx,
    mcsa::api::{
        https::Host as _, inventory::{self, Host as _}, scheduler::Host as _,
        server::Host as _, types as wit,
    },
};
use mcsa_jar::{Action, Command};

mod presentation;
mod world;

pub(super) fn bit(value: bool) -> String { u8::from(value).to_string() }

fn bad() -> String { "неверные аргументы игрового API JVM".into() }

fn arg(a: &[String], i: usize) -> Result<&str, String> {
    a.get(i).map(String::as_str).ok_or_else(bad)
}

fn number<T: FromStr>(a: &[String], i: usize) -> Result<T, String> {
    arg(a, i)?.parse().map_err(|_| bad())
}

fn finite(a: &[String], i: usize) -> Result<f64, String> {
    let v: f64 = number(a, i)?;
    v.is_finite().then_some(v).ok_or_else(bad)
}

fn flag(a: &[String], i: usize) -> Result<bool, String> {
    match arg(a, i)? {
        "1" | "true" => Ok(true),
        "0" | "false" => Ok(false),
        _ => Err(bad()),
    }
}

fn dimension(a: &[String], i: usize) -> Result<wit::Dimension, String> {
    match arg(a, i)? {
        "0" => Ok(wit::Dimension::Overworld),
        "1" => Ok(wit::Dimension::Nether),
        "2" => Ok(wit::Dimension::End),
        _ => Err(bad()),
    }
}

fn block(a: &[String], i: usize) -> Result<wit::BlockPos, String> {
    Ok(wit::BlockPos {
        dimension: dimension(a, i)?, x: number(a, i + 1)?, y: number(a, i + 2)?, z: number(a, i + 3)?,
    })
}

fn location(a: &[String], i: usize, angles: bool) -> Result<wit::Location, String> {
    let angle = |n| {
        let v = finite(a, n)? as f32;
        v.is_finite().then_some(v).ok_or_else(bad)
    };
    Ok(wit::Location {
        dimension: dimension(a, i)?, x: finite(a, i + 1)?, y: finite(a, i + 2)?, z: finite(a, i + 3)?,
        yaw: angles.then(|| angle(i + 4)).transpose()?,
        pitch: angles.then(|| angle(i + 5)).transpose()?,
    })
}

fn item(a: &[String], i: usize) -> Result<inventory::Item, String> {
    Ok(inventory::Item {
        kind: arg(a, i)?.into(), count: number(a, i + 1)?, metadata: arg(a, i + 2)?.into(),
    })
}

fn item_fields(value: Option<inventory::Item>) -> [String; 3] {
    match value {
        Some(i) => [i.kind, i.count.to_string(), i.metadata],
        None => ["air".into(), "0".into(), String::new()],
    }
}

pub(super) fn player(p: wit::Player) -> [String; 9] {
    [p.uuid, p.name, (p.game_mode as u8).to_string(), (p.dimension as u8).to_string(),
        p.x.to_string(), p.y.to_string(), p.z.to_string(), p.yaw.to_string(), p.pitch.to_string()]
}

fn body(hex: &str) -> Result<Vec<u8>, String> {
    if !hex.len().is_multiple_of(2) || hex.len() > 65536 || !hex.is_ascii() { return Err(bad()); }
    (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(&hex[i..i+2], 16).map_err(|_| bad())).collect()
}

pub(super) struct Calls<'a> {
    pub ctx: &'a mut PluginCtx,
    pub commands: &'a [Command],
    pub actions: &'a mut Vec<Action>,
    pub reply: bool,
}

impl Calls<'_> {
    pub fn call(&mut self, op: u16, a: &[String]) -> Result<Vec<String>, String> {
        if a.iter().any(|s| s.contains('\0')) { return Err(bad()); }
        let ctx = &mut self.ctx;
        let mut out = Vec::new();
        match (op, a) {
            (0, [message]) => self.actions.push(Action::Broadcast(message.clone())),
            (1, []) => {
                let players = ctx.ready_players();
                if players.len() > 8191 / 9 { return Err("слишком много игроков для одного ответа JVM".into()); }
                out.extend(players.into_iter().flat_map(player));
            }
            // Сохраняем порядок ответов. После ошибки или при автодополнении
            // выдача всего обработчика отбрасывается вместе с Output.
            (2, [uuid, text]) => {
                if crate::plugins::api::parse_uuid(uuid).is_none() { return Err(bad()); }
                self.actions.push(Action::Message { uuid: uuid.clone(), text: text.clone() });
                out.push(bit(true));
            }
            // Сам реестр меняет Host, только после успешного onEnable.
            (4, [name, _, _, _]) if self.commands.iter().any(|c| &c.name == name) => (),
            (5, [_, _, _]) => out.push(ctx.run_later(number(a, 0)?, number(a, 2)?).to_string()),
            (6, [_, _, _]) => out.push(ctx.run_repeating(number(a, 0)?, number(a, 1)?, number(a, 2)?).to_string()),
            (7, [_]) => out.push(bit(ctx.cancel(number(a, 0)?))),
            (23, [text]) => self.actions.push(if self.reply { Action::Reply(text.clone()) } else { Action::Log(text.clone()) }),
            (37, [uuid]) => out.extend(ctx.snapshot(uuid.clone())?.into_iter().flat_map(item_fields)),
            (38 | 51, [id, _, _, _, _]) => {
                let stack = item(a, 2)?;
                let stack = (stack.count != 0).then_some(stack);
                let slot = number(a, 1)?;
                if op == 38 { ctx.set(id.clone(), slot, stack)?; }
                else { ctx.chest_set(number(a, 0)?, slot, stack)?; }
            }
            (39, [uuid]) => out.push(ctx.selected(uuid.clone())?.to_string()),
            (40, [method, url, hex]) => out.push(ctx.start(method.clone(), url.clone(), body(hex)?)?.to_string()),
            (41, [_]) => if let Some(reply) = ctx.poll(number(a, 0)?)? {
                out.push(reply.status.to_string());
                out.push(super::hex(&reply.body));
            },
            (50, [_, title]) => out.push(ctx.chest_create(number(a, 0)?, title.clone())?.to_string()),
            (52, [_]) => out.extend(ctx.chest_snapshot(number(a, 0)?)?.into_iter().flat_map(item_fields)),
            (53, [uuid, _]) => ctx.chest_open(uuid.clone(), number(a, 1)?)?,
            (54, [uuid]) => ctx.chest_close(uuid.clone())?,
            (55, [uuid]) => if let Some(id) = ctx.chest_current(uuid.clone()) { out.push(id.to_string()); },
            (56, [_]) => ctx.chest_release(number(a, 0)?)?,
            (57, [uuid]) => if let Some(value) = ctx.cursor(uuid.clone())? { out.extend(item_fields(Some(value))); },
            (60, []) => out.push(ctx.current_tick().to_string()),
            (61, [uuid]) => {
                let view = ctx.open_view(uuid.clone())?;
                out.push(view.kind);
                out.extend(view.items.into_iter().flat_map(item_fields));
            }
            (88, []) => out.push(bit(ctx.is_stopping())),
            (113, [_, _, _, _, _, _]) => {
                let value = ctx.enchant_with_levels(item(a, 0)?, number(a, 3)?, flag(a, 4)?, number(a, 5)?)?;
                out.extend(item_fields(Some(value)));
            }
            (3 | 10..=12 | 20 | 21 | 27..=31 | 42..=45 | 58 | 59 | 62..=68 | 89 | 90 | 115..=118 | 122 | 162..=176, _) =>
                return presentation::call(ctx, op, a),
            (13..=19 | 32 | 33 | 69..=87 | 91..=112 | 114 | 161, _) => return world::call(ctx, op, a),
            _ => return Err(format!("игровой вызов JVM {op} не поддержан или переданы неверные аргументы")),
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_bad_values_before_accessing_the_world() {
        let mut a: Vec<_> = ["0", "1", "2", "3", "0", "0"].into_iter().map(String::from).collect();
        assert_eq!(block(&a, 0).unwrap().z, 3);
        assert!(location(&a, 0, true).is_ok());
        assert!(location(&a[..5], 0, true).is_err());
        for v in ["nan", "inf", "1e90", ""] {
            a[4] = v.into();
            assert!(location(&a, 0, true).is_err());
        }
        a[0] = "-1".into();
        assert!(block(&a, 0).is_err());
        assert!(flag(&a, 2).is_err());
        assert!(number::<u32>(&a, 0).is_err());
        assert_eq!(body("00ff").unwrap(), [0, 255]);
        for bad in ["0", "я", "az"] { assert!(body(bad).is_err()); }
    }
}
