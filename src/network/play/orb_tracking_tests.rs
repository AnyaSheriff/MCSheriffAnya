use super::*;
use mcsa_protocol::JavaVersion;

const ORB_ID: i32 = 42;
const COLLECTOR_ID: i32 = 77;
const FEET: (f64, f64, f64) = (0.5, 64.0, 0.5);

fn shared() -> Shared {
    let catalog = crate::gameplay_catalog::Catalog::new(crate::gameplay_catalog::Profile::Preview26_3);
    Shared::new(
        World::in_memory_with_catalog(catalog),
        World::in_memory_with_catalog(catalog),
        Default::default(),
        Default::default(),
        Default::default(),
        crate::ops::Ops::open(std::path::Path::new("tmp/orb-tracking-ops.json")),
        crate::skins::Settings::default(),
    )
}

fn player(id: u8, at: (f64, f64, f64)) -> PlayerState {
    PlayerState::new([id; 16], format!("OrbWatcher{id}"), None, None, 0x7f, u64::from(id), at)
}

fn journal_with_pickup(shared: &Shared) -> usize {
    let items = shared.items_in(Dimension::Overworld);
    let mut items = items.lock().unwrap();
    let from = items.watch_changes(1);
    items.add_orb(ORB_ID, 5, FEET, (0.0, 0.0, 0.0));
    items.snapshot_mobs();
    assert_eq!(items.step_orbs(&[(COLLECTOR_ID, FEET)], &|_, _, _| false), [(COLLECTOR_ID, 5)]);
    assert!(items.orbs().is_empty());
    assert_eq!(items.orb_view()[0].entity_id, ORB_ID);
    from
}

async fn send_journal(out: &mut Outgoing<'_>, shared: &Shared, viewer: &mut PlayerState, from: &mut usize) {
    send_pending_item_changes(
        out, shared, viewer.dimension, from, &mut SeenItems::new(),
        Known {
            carts: &mut HashMap::new(),
            frames: &mut HashMap::new(),
            mobs: &mut viewer.seen_mobs,
            listener: (viewer.x, viewer.y, viewer.z),
        },
        1,
    ).await.unwrap();
}

async fn packets(mut bytes: &[u8]) -> Vec<(i32, Vec<u8>)> {
    let mut packets = Vec::new();
    while !bytes.is_empty() {
        let packet = read_packet(&mut bytes).await.unwrap();
        packets.push((packet.id, packet.payload().to_vec()));
    }
    packets
}

#[tokio::test]
async fn distant_observer_skips_spawn_and_pickup_of_unseen_orb() {
    for version in [JavaVersion::V1_21_11, JavaVersion::V26_3] {
        let shared = shared();
        let mut from = journal_with_pickup(&shared);
        let mut viewer = player(1, (1000.5, 64.0, 1000.5));
        let mut out = Outgoing::capture_774_or_777(version);
        send_journal(&mut out, &shared, &mut viewer, &mut from).await;
        assert!(out.queued().is_empty(), "{version:?}");
        assert!(!out.can_reference_entity(ORB_ID));
        assert!(viewer.seen_mobs.is_empty());
    }
}

#[tokio::test]
async fn nearby_observer_receives_pickup_only_with_known_collector_and_never_resurrects_orb() {
    for (version, movement, metadata, collect, destroy) in [
        (JavaVersion::V1_21_11, 0x33, 0x61, 0x7a, 0x4b),
        (JavaVersion::V26_3, 0x36, 0x65, 0x7f, 0x4e),
    ] {
        for visible_collector in [false, true] {
            let shared = shared();
            let mut from = journal_with_pickup(&shared);
            let mut viewer = player(1, FEET);
            let mut out = Outgoing::capture_774_or_777(version);
            if visible_collector {
                let mut collector = player(COLLECTOR_ID as u8, FEET).member();
                // В живом входе номер назначается при регистрации в списке игроков.
                collector.entity_id = COLLECTOR_ID;
                send_add_entity(&mut out, &collector).await.unwrap();
            }
            assert_eq!(out.can_reference_entity(COLLECTOR_ID), visible_collector);
            let start = out.queued().len();
            send_journal(&mut out, &shared, &mut viewer, &mut from).await;
            let actual = packets(&out.queued()[start..]).await;
            assert_eq!(actual[0].0, 0x01);
            assert_eq!(actual[0].1[0], ORB_ID as u8);
            let value = vec![ORB_ID as u8, ORB_VALUE_KEY, TYPE_INT as u8, 5, 255];
            let mut expected = vec![
                (metadata, value.clone()),
                (movement, vec![ORB_ID as u8, 0, 0, 0, 0, 0, 0, 0]),
                (metadata, value),
            ];
            if visible_collector {
                expected.push((collect, vec![ORB_ID as u8, COLLECTOR_ID as u8, 1]));
            }
            expected.push((destroy, vec![1, ORB_ID as u8]));
            assert_eq!(&actual[1..], expected.as_slice(), "{version:?}, collector={visible_collector}");
            assert!(!out.can_reference_entity(ORB_ID));

            let after_pickup = out.queued().len();
            assert!(viewer.seen_mobs.contains_key(&ORB_ID));
            send_mob_ticks(&mut out, &shared, &mut viewer).await.unwrap();
            assert_eq!(out.queued().len(), after_pickup, "устаревший снимок {version:?}");
            assert!(viewer.seen_mobs.contains_key(&ORB_ID));

            shared.items_in(viewer.dimension).lock().unwrap().snapshot_mobs();
            send_mob_ticks(&mut out, &shared, &mut viewer).await.unwrap();
            assert_eq!(out.queued().len(), after_pickup, "повторное удаление {version:?}");
            assert!(!viewer.seen_mobs.contains_key(&ORB_ID));
        }
    }
}
