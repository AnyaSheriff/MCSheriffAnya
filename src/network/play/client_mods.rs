//! Каналы подключённых клиентов 1.21.11. Состояние живёт до конца соединения.
//! Во время входа запоминаем регистрацию, а отвечаем уже в игровом цикле.
use super::{Outgoing, PlayerState, Shared, appleskin, encode_string, encode_varint};
use std::io;

mod pats;
#[cfg(feature = "plugins")]
mod races;

const CUSTOM_PAYLOAD: i32 = 0x18;

#[derive(Default)]
pub(super) struct Subscriptions {
    pub(super) apple: appleskin::Subscription,
    pats: Option<Box<pats::Session>>,
    #[cfg(feature = "plugins")]
    races: Option<Box<races::Session>>,
}

impl Subscriptions {
    pub(super) fn observe(&mut self, payload: &[u8]) {
        // У всех принимаемых здесь имён канала длина — один байт VarInt.
        let Some((&len @ 1..=127, rest)) = payload.split_first() else { return };
        let Some((id, data)) = rest.split_at_checked(len as usize) else { return };
        let enabled = match id {
            b"minecraft:register" => true,
            b"minecraft:unregister" => false,
            pats::ACK | pats::REQUEST => {
                if let Some(session) = self.pats.as_mut() { session.receive(id, data); }
                return;
            }
            #[cfg(feature = "plugins")]
            races::SELECT => {
                if let Some(session) = self.races.as_mut() { session.choose(data); }
                return;
            }
            _ => return,
        };
        if data.len() > 32_767 { return; }
        let Ok(names) = std::str::from_utf8(data) else { return };
        for channel in names.split('\0') {
            self.apple.channel(channel, enabled);
            if matches!(channel, pats::HELLO | pats::EVENT) && (enabled || self.pats.is_some()) {
                self.pats.get_or_insert_with(Default::default).channel(channel, enabled);
            }
            #[cfg(feature = "plugins")]
            if channel == races::STATE && (enabled || self.races.is_some()) {
                self.races.get_or_insert_with(Default::default).subscribe(enabled);
            }
        }
    }

    pub(super) async fn show_pat(
        &self, out: &mut Outgoing<'_>, viewer: i32, actor: i32, target: i32,
    ) -> io::Result<()> {
        if self.pats.as_ref().is_some_and(|session| session.ready())
            && actor != viewer && out.can_reference_entity(actor)
            && (target == viewer || out.can_reference_entity(target))
        {
            pats::show(out, viewer, target).await?;
        }
        Ok(())
    }
}

pub(super) async fn tick(out: &mut Outgoing<'_>, shared: &Shared, player: &mut PlayerState) -> io::Result<()> {
    let mods = &mut player.client_mods;
    if mods.apple.subscribed() {
        let regen = shared.natural_regeneration.load(std::sync::atomic::Ordering::Relaxed);
        mods.apple.sync(out, &player.vit, regen).await?;
    }
    #[cfg(feature = "plugins")]
    if let Some(session) = mods.races.as_mut() {
        session.sync(out, &player.uuid, &player.name).await?;
    }
    if let Some(session) = mods.pats.as_mut()
        && let Some(target) = session.sync(out).await?
        && out.can_reference_entity(target)
    {
        pats::publish(shared, player, target);
    }
    Ok(())
}

pub(super) async fn send(out: &mut Outgoing<'_>, channel: &str, bytes: &[u8]) -> io::Result<()> {
    let mut body = encode_varint(CUSTOM_PAYLOAD);
    body.extend(encode_string(channel));
    body.extend_from_slice(bytes);
    out.send(&body).await
}
