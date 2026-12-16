//! Каналы AppleSkin для клиента 1.21.11. Ведём подписку только на время
//! подключения. Наблюдения клиент/сервер с AppleSkin 3.0.8 в изолированной сети.

use super::{Outgoing, client_mods::send};
use crate::survival::Vitals;
use std::io;

const SATURATION: &str = "appleskin:saturation";
const EXHAUSTION: &str = "appleskin:exhaustion";
const REGENERATION: &str = "appleskin:natural_regeneration";

#[derive(Default)]
struct Gauge {
    enabled: bool,
    previous: Option<f32>,
}

impl Gauge {
    fn enable(&mut self, enabled: bool) {
        self.enabled = enabled;
        if !enabled {
            self.previous = None;
        }
    }

    async fn sync(&mut self, out: &mut Outgoing<'_>, channel: &str, value: f32, threshold: f32) -> io::Result<()> {
        if !self.enabled || !value.is_finite() || value < 0.0 {
            return Ok(());
        }
        if self.previous.is_some_and(|last| last == value || (last - value).abs() < threshold) {
            return Ok(());
        }
        send(out, channel, &value.to_be_bytes()).await?;
        self.previous = Some(value);
        Ok(())
    }
}

#[derive(Default)]
pub(super) struct Subscription {
    saturation: Gauge,
    exhaustion: Gauge,
    regeneration: bool,
    last_regeneration: Option<bool>,
}

impl Subscription {
    /// Значения самих показателей всегда берём с сервера.
    pub(super) fn channel(&mut self, channel: &str, enabled: bool) {
        match channel {
            SATURATION => self.saturation.enable(enabled),
            EXHAUSTION => self.exhaustion.enable(enabled),
            REGENERATION => self.regeneration = enabled,
            _ => {}
        }
    }

    pub(super) fn subscribed(&self) -> bool {
        self.saturation.enabled || self.exhaustion.enabled || self.regeneration
    }

    pub(super) async fn sync(&mut self, out: &mut Outgoing<'_>, vit: &Vitals, regen: bool) -> io::Result<()> {
        // Начальное значение на клиенте — true. При выключенной регенерации
        // оригинал присылает флаг перед первыми значениями еды.
        if self.regeneration && self.last_regeneration.unwrap_or(true) != regen {
            send(out, REGENERATION, &[u8::from(regen)]).await?;
            self.last_regeneration = Some(regen);
        }
        self.saturation.sync(out, SATURATION, vit.saturation, 0.0).await?;
        // Голод I прибавляет 0,005 за такт. В парной пробе передача идёт
        // с накопленной разницы 0,01 от последнего отправленного значения.
        self.exhaustion.sync(out, EXHAUSTION, vit.exhaustion, 0.01).await?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::{Cursor, client_mods::Subscriptions, encode_string};
    use crate::network::packet::read_packet;
    use mcsa_protocol::JavaVersion;

    fn announce(register: bool, names: &[&str]) -> Vec<u8> {
        let mut bytes = encode_string(if register { "minecraft:register" } else { "minecraft:unregister" });
        bytes.extend_from_slice(names.join("\0").as_bytes());
        bytes
    }

    async fn decoded(out: &Outgoing<'_>) -> Vec<(String, Vec<u8>)> {
        let mut bytes = out.queued();
        let mut received = vec![];
        while !bytes.is_empty() {
            let packet = read_packet(&mut bytes).await.unwrap();
            assert_eq!(packet.id, 0x18);
            let mut input = Cursor::new(packet.payload());
            received.push((input.string().unwrap(), packet.payload()[input.offset..].to_vec()));
        }
        received
    }

    #[tokio::test]
    async fn apple_hud_uses_actual_774_wire_and_deltas_since_last_send() {
        let mut out = Outgoing::capture_774_or_777(JavaVersion::V1_21_11);
        let mut state = Subscriptions::default();
        let mut vit = Vitals::new();
        let registration = announce(true, &["fabric:recipe_sync", SATURATION, EXHAUSTION, REGENERATION]);
        state.observe(&registration);
        state.apple.sync(&mut out, &vit, true).await.unwrap();
        state.observe(&registration);
        vit.exhaustion = 0.005;
        state.apple.sync(&mut out, &vit, true).await.unwrap();
        vit.exhaustion = 0.010;
        state.apple.sync(&mut out, &vit, true).await.unwrap();
        state.apple.sync(&mut out, &vit, false).await.unwrap();
        vit.saturation = 4.0;
        vit.exhaustion = 0.0;
        state.apple.sync(&mut out, &vit, false).await.unwrap();
        state.apple.sync(&mut out, &vit, true).await.unwrap();
        assert_eq!(decoded(&out).await, [
            (SATURATION.into(), vec![0x40, 0xa0, 0, 0]),
            (EXHAUSTION.into(), vec![0; 4]),
            (EXHAUSTION.into(), 0.01f32.to_be_bytes().to_vec()),
            (REGENERATION.into(), vec![0]),
            (SATURATION.into(), vec![0x40, 0x80, 0, 0]),
            (EXHAUSTION.into(), vec![0; 4]),
            (REGENERATION.into(), vec![1]),
        ]);
    }

    #[tokio::test]
    async fn only_subscribed_fields_are_sent_and_unregistration_is_per_connection() {
        let mut out = Outgoing::capture_774_or_777(JavaVersion::V1_21_11);
        let mut state = Subscriptions::default();
        let vit = Vitals::new();
        for fake in [vec![], vec![0xff; 5], encode_string(SATURATION),
                     announce(true, &["else:saturation", "appleskin:exhaustion_x"]),
                     [announce(true, &[SATURATION]), vec![0, 0xff]].concat(),
                     [announce(true, &[SATURATION]), vec![0; 32768]].concat()] {
            state.observe(&fake);
            assert!(!state.apple.subscribed());
        }
        state.apple.sync(&mut out, &vit, false).await.unwrap();
        assert!(out.queued().is_empty());
        state.observe(&announce(true, &[REGENERATION, SATURATION]));
        state.apple.sync(&mut out, &vit, false).await.unwrap();
        state.observe(&announce(false, &[REGENERATION]));
        state.apple.sync(&mut out, &vit, true).await.unwrap();
        state.observe(&announce(false, &[SATURATION]));
        assert!(!state.apple.subscribed());
        state.observe(&announce(true, &[SATURATION]));
        state.apple.sync(&mut out, &vit, true).await.unwrap();
        assert_eq!(decoded(&out).await, [
            (REGENERATION.into(), vec![0]),
            (SATURATION.into(), vec![0x40, 0xa0, 0, 0]),
            (SATURATION.into(), vec![0x40, 0xa0, 0, 0]),
        ]);
        assert!(!Subscription::default().subscribed());
    }
}
