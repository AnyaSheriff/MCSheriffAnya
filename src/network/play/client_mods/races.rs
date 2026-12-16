//! Один открытый список на соединение. Произвольные сообщения модам
//! не пересылаются. Нет активного доверенного владельца — нет и меню.
use super::{Outgoing, encode_string, send};
use crate::plugins::{client_races, race_menu::{Choice, Reply, Request, valid_id}};
use std::io;
use std::time::{Duration, Instant};

pub(super) const STATE: &str = "fourlegacy:state_v1";
pub(super) const SELECT: &[u8] = b"fourlegacy:select_v1";

#[derive(Default)]
pub(super) struct Session {
    subscribed: bool,
    advertised: bool,
    pending: Option<Request>,
    offer: Option<Reply>,
    next_call: Option<Instant>,
    generation: usize,
    windows: u64,
}

fn selection(data: &[u8]) -> Option<Choice> {
    fn field(data: &[u8]) -> Option<(&str, &[u8])> {
        let (&len @ 1..=48, data) = data.split_first()? else { return None };
        let (part, rest) = data.split_at_checked(len as usize)?;
        let value = std::str::from_utf8(part).ok()?;
        valid_id(value).then_some((value, rest))
    }

    let (clan, data) = field(data)?;
    let (race, tail) = field(data)?;
    tail.is_empty().then(|| (clan.to_owned(), race.to_owned()))
}

impl Session {
    pub(super) fn subscribe(&mut self, enabled: bool) {
        if self.subscribed != enabled {
            self.subscribed = enabled;
            self.offer = None;
            self.pending = enabled.then_some(Request::Open);
        }
    }

    pub(super) fn choose(&mut self, data: &[u8]) {
        let Some(offer) = &self.offer else { return };
        if !self.subscribed || !self.advertised || offer.owner.strong_count() == 0 { return; }
        let Some(choice) = selection(data) else { return };
        let Some(id) = offer.offered.get(&choice) else { return };
        self.pending = Some(Request::Select(offer.owner.clone(), (choice.0, id.clone())));
        self.offer = None;
    }

    async fn advertise(&mut self, out: &mut Outgoing<'_>, enabled: bool) -> io::Result<()> {
        if enabled != self.advertised {
            let channel = if enabled { "minecraft:register" } else { "minecraft:unregister" };
            send(out, channel, SELECT).await?;
            self.advertised = enabled;
        }
        Ok(())
    }

    pub(super) async fn sync(&mut self, out: &mut Outgoing<'_>, uuid: &[u8; 16], name: &str) -> io::Result<()> {
        let current = crate::plugins::race_generation();
        if self.subscribed && self.generation != current {
            // Игрок мог войти раньше загрузки модуля. При замене владельца
            // старый выбор не должен попасть новому даже при тех же ID.
            self.generation = current;
            self.pending = Some(Request::Open);
            self.offer = None;
            self.advertise(out, false).await?;
        }
        if self.offer.as_ref().is_some_and(|offer| offer.owner.strong_count() == 0) {
            self.offer = None;
        }
        if self.pending.is_some() && self.next_call.is_none_or(|next| Instant::now() >= next) {
            // Повторные запросы объединяются до входа в поток модулей.
            let request = self.pending.take().expect("ожидается запрос");
            let choosing = matches!(request, Request::Select(..));
            self.next_call = Some(Instant::now() + Duration::from_millis(500));
            let id = crate::network::login::format_uuid(uuid);
            let result = client_races(id, name.to_owned(), request)
                .and_then(|reply| reply.for_window(self.windows));
            if let Some(mut reply) = result.filter(|reply| reply.owner.strong_count() > 0) {
                if !reply.offered.is_empty() { self.advertise(out, true).await?; }
                send(out, STATE, &encode_string(&reply.json)).await?;
                if !reply.offered.is_empty() {
                    // Счётчик живёт до конца соединения, включая отписки и замену модуля.
                    self.windows = self.windows.checked_add(1)
                        .ok_or_else(|| io::Error::other("Исчерпаны номера окон выбора расы"))?;
                    reply.json = String::new();
                    self.offer = Some(reply);
                }
            } else if choosing {
                // Запись могла успеть завершиться. Повторно запрашиваем
                // только текущее состояние, сам выбор не воспроизводим.
                self.advertise(out, false).await?;
                super::super::send_system_chat(out, "Не удалось подтвердить выбор расы. Проверяем профиль.").await?;
                self.pending = Some(Request::Open);
            }
        }
        if !self.subscribed || (self.offer.is_none() && self.pending.is_none()) {
            self.advertise(out, false).await?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use mcsa_protocol::JavaVersion;

    fn offer(module: &Arc<()>) -> Session {
        Session {
            subscribed: true, advertised: true,
            offer: Some(Reply {
                owner: Arc::downgrade(module), json: String::new(),
                offered: [(("coast".into(), "pilot".into()), "pilot".into())].into_iter().collect(),
            }),
            ..Default::default()
        }
    }

    #[test]
    fn race_selection_must_match_one_live_offer_without_trailing_fields() {
        let module = Arc::new(());
        let mut session = offer(&module);
        let valid = b"\x05coast\x05pilot";
        for invalid in [b"".as_slice(), b"\x05coast\x05pilo", b"\x05coast\x05pilot\0",
                        b"\x05other\x05pilot", b"\x05coast\x05admin", b"\x85\x00coast\x05pilot",
                        b"\x05coast\x05\xffilot", b"\x00\x01x", b"\x05coast\x05../ab"] {
            session.choose(invalid);
            assert!(session.pending.is_none());
        }
        session.choose(valid);
        assert!(matches!(session.pending.take(), Some(Request::Select(_, _))));
        session.choose(valid);
        assert!(session.pending.is_none());
        let mut stale = offer(&module);
        drop(module);
        stale.choose(valid);
        assert!(stale.pending.is_none());
    }

    #[tokio::test]
    async fn race_unsubscribe_discards_pending_selection_and_withdraws_channel_once() {
        let module = Arc::new(());
        let mut session = offer(&module);
        session.choose(b"\x05coast\x05pilot");
        session.subscribe(false);
        assert!(session.pending.is_none() && session.offer.is_none());
        let mut out = Outgoing::capture_774_or_777(JavaVersion::V1_21_11);
        for _ in 0..2 {
            session.sync(&mut out, &[1;16], "Alice").await.unwrap();
        }
        let mut bytes = out.queued();
        let packet = crate::network::packet::read_packet(&mut bytes).await.unwrap();
        assert_eq!(packet.id, 0x18);
        assert_eq!(packet.payload(), [encode_string("minecraft:unregister").as_slice(), SELECT].concat());
        assert!(bytes.is_empty());
    }
}
