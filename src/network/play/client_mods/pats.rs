//! PatPat 1.3.1, Java 1.21.11. Наблюдения на паре и тройке клиентов с
//! номерами сущностей по обе стороны 127. Поддерживаем только жест v2.
use super::{Outgoing, PlayerState, Shared, encode_varint, send};
use super::super::{CHUNK_SIZE, GAME_MODE_SPECTATOR, block_of, decode_varint};
use std::io;
use std::time::{Duration, Instant};

pub(super) const HELLO: &str = "patpat:hello_patpat_player_s2c_packet";
pub(super) const EVENT: &str = "patpat:pat_entity_s2c_packet_v2";
pub(super) const ACK: &[u8] = b"patpat:hello_patpat_server_c2s_packet";
pub(super) const REQUEST: &[u8] = b"patpat:pat_entity_c2s_packet_v2";
const VERSION: &[u8] = &[1, 3, 1];

#[derive(Default, Eq, PartialEq)]
enum Phase {
    #[default]
    Disabled,
    AwaitingAck,
    Ready,
    Withdraw,
}

#[derive(Default)]
pub(super) struct Session {
    hello: bool,
    events: bool,
    phase: Phase,
    pending: Option<i32>,
    next: Option<Instant>,
}

impl Session {
    pub(super) fn ready(&self) -> bool { self.phase == Phase::Ready }

    pub(super) fn channel(&mut self, channel: &str, enabled: bool) {
        match channel {
            HELLO => self.hello = enabled,
            EVENT => self.events = enabled,
            _ => return,
        }
        if !enabled && self.phase != Phase::Disabled {
            self.phase = Phase::Withdraw;
            self.pending = None;
        }
    }

    pub(super) fn receive(&mut self, channel: &[u8], data: &[u8]) {
        if channel == ACK && self.phase == Phase::AwaitingAck && data == VERSION {
            self.phase = Phase::Ready;
        } else if channel == REQUEST && self.ready() && self.pending.is_none()
            && self.next.is_none_or(|next| Instant::now() >= next)
            && let Ok((id, len)) = decode_varint(data)
            && id > 0 && len == data.len() && encode_varint(id) == data
        {
            // Локальный предел нагрузки. Клиент не может выбрать автора,
            // список получателей или передать произвольное тело сообщения.
            self.next = Some(Instant::now() + Duration::from_millis(200));
            self.pending = Some(id);
        }
    }

    pub(super) async fn sync(&mut self, out: &mut Outgoing<'_>) -> io::Result<Option<i32>> {
        let enable = self.hello && self.events;
        if self.phase == Phase::Withdraw || (enable && self.phase == Phase::Disabled) {
            let channel = if enable { "minecraft:register" } else { "minecraft:unregister" };
            send(out, channel, &[ACK, REQUEST].join(&0)).await?;
            if enable {
                send(out, HELLO, VERSION).await?;
                self.phase = Phase::AwaitingAck;
            } else {
                self.phase = Phase::Disabled;
            }
        }
        Ok(self.pending.take())
    }
}

pub(super) fn publish(shared: &Shared, player: &PlayerState, target: i32) {
    if player.vit.dead || player.game_mode == GAME_MODE_SPECTATOR || player.inventory.held().is_some()
        || target == player.entity_id
    {
        return;
    }
    // Такой же предел дальности, как у обычного щелчка по животному.
    // У наблюдателей с дальностью 3 границы прошли через x = -48 и 64
    // для цели в чанке (0, 0), даже если автор стоял в соседнем чанке.
    let near = |x: f64, y: f64, z: f64| {
        let distance = (x - player.x).powi(2) + (y - player.y).powi(2) + (z - player.z).powi(2);
        (distance <= 6.0 * 6.0).then(|| {
            let (x, _, z) = block_of(x, y, z);
            (x.div_euclid(CHUNK_SIZE), z.div_euclid(CHUNK_SIZE))
        })
    };
    let mob = if player.seen_mobs.contains_key(&target) {
        let items = shared.items_in(player.dimension).lock().expect("предметы");
        items.mobs().iter().find(|m| m.entity_id == target && !m.is_dead())
            .and_then(|m| near(m.x, m.y, m.z))
    } else {
        None
    };
    let mut players = shared.players.lock().expect("список игроков");
    let chunk = mob.or_else(|| {
        players.members().iter().find(|m| m.entity_id == target && m.dimension == player.dimension
            && m.game_mode != GAME_MODE_SPECTATOR)
            .and_then(|m| near(m.position.x, m.position.y, m.position.z))
    });
    if let Some(chunk) = chunk {
        players.pat(player.entity_id, target, player.dimension, chunk);
    }
}

pub(super) async fn show(out: &mut Outgoing<'_>, viewer: i32, target: i32) -> io::Result<()> {
    // У трёх клиентов на один и тот же жест по корове 136 два ответа:
    // (136, 135) и (136, 137). Автор 134 собственного пакета не получает.
    let mut data = encode_varint(target);
    data.extend(encode_varint(viewer));
    send(out, EVENT, &data).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::network::packet::read_packet;
    use crate::network::varint::encode_string;
    use mcsa_protocol::JavaVersion;

    async fn assert_frames(out: &Outgoing<'_>, expected: &[(&str, &[u8])]) {
        let mut bytes = out.queued();
        for &(name, data) in expected {
            let frame = read_packet(&mut bytes).await.unwrap();
            assert_eq!(frame.id, 0x18);
            assert_eq!(frame.payload(), [encode_string(name).as_slice(), data].concat());
        }
        assert!(bytes.is_empty());
    }

    #[tokio::test]
    async fn pat_handshake_requires_both_channels_and_exact_ack() {
        let capture = || Outgoing::capture_774_or_777(JavaVersion::V1_21_11);
        let mut out = capture();
        let mut session = Session::default();
        session.channel(EVENT, true);
        session.receive(ACK, VERSION);
        assert_eq!(session.sync(&mut out).await.unwrap(), None);
        assert!(out.queued().is_empty());
        session.channel(HELLO, true);
        session.sync(&mut out).await.unwrap();
        session.channel(EVENT, true);
        session.sync(&mut out).await.unwrap();
        let channels = [ACK, REQUEST].join(&0);
        assert_frames(&out, &[("minecraft:register", &channels), (HELLO, VERSION)]).await;
        session.receive(ACK, &[1, 3, 0]);
        session.receive(ACK, &[1, 3, 1, 0]);
        session.receive(REQUEST, &[2]);
        assert!(!session.ready());
        assert!(session.pending.is_none());
        session.receive(ACK, VERSION);
        assert!(session.ready());
        session.receive(REQUEST, &[2]);
        session.channel(EVENT, false);
        assert!(!session.ready());
        let mut out = capture();
        assert_eq!(session.sync(&mut out).await.unwrap(), None);
        session.sync(&mut out).await.unwrap();
        assert_frames(&out, &[("minecraft:unregister", &channels)]).await;
        session.channel(EVENT, true);
        session.sync(&mut capture()).await.unwrap();
        assert!(!session.ready());
        session.receive(ACK, VERSION);
        assert!(session.ready());
        session.channel(HELLO, false);
        session.channel(HELLO, true);
        let mut out = capture();
        session.sync(&mut out).await.unwrap();
        assert_frames(&out, &[("minecraft:register", &channels), (HELLO, VERSION)]).await;
        assert!(!session.ready());
    }

    #[tokio::test]
    async fn pat_v2_uses_one_canonical_target_and_a_per_receiver_reply() {
        let mut session = Session { phase: Phase::Ready, events: true, hello: true, ..Session::default() };
        for data in [b"".as_slice(), &[0], &[0x80], &[0x82, 0], &[3, 2],
                     &[0xff, 0xff, 0xff, 0xff, 0x0f], &[0x80, 0x80, 0x80, 0x80, 0x11]] {
            session.receive(REQUEST, data);
            assert!(session.pending.is_none());
        }
        session.receive(REQUEST, &[0x88, 1]);
        session.receive(REQUEST, &[4]);
        let mut out = Outgoing::capture_774_or_777(JavaVersion::V1_21_11);
        assert_eq!(session.sync(&mut out).await.unwrap(), Some(136));
        session.receive(REQUEST, &[5]);
        assert_eq!(session.sync(&mut out).await.unwrap(), None);
        show(&mut out, 135, 136).await.unwrap();
        show(&mut out, 137, 136).await.unwrap();
        assert_frames(&out, &[(EVENT, &[0x88, 1, 0x87, 1]), (EVENT, &[0x88, 1, 0x89, 1])]).await;
    }
}
