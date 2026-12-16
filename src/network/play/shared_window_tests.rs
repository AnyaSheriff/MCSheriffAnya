use super::*;
use crate::{gameplay_catalog::{Catalog, Profile}, network::packet::read_packet};
use mcsa_protocol::JavaVersion;

const AT: (i32, i32, i32) = (0, 64, 0);
const CATALOG: Catalog = Catalog::new(Profile::Preview26_3);

fn fixture(name: &str) -> (Shared, PlayerState, PlayerState) {
    let mut world = World::in_memory_with_catalog(CATALOG);
    world.set_block(AT.0, AT.1, AT.2, blocks::state_by_name(name).unwrap());
    world.add_viewers(AT.0, AT.1, AT.2, 2);
    let shared = Shared::new(
        world, World::in_memory_with_catalog(CATALOG), Default::default(), Default::default(),
        Default::default(), crate::ops::Ops::open(Path::new("tmp/shared-window-test-ops.json")),
        crate::skins::Settings::default(),
    );
    let player = |id| PlayerState::new_for_catalog(
        [id; 16], format!("SharedWindow{id}"), None, None, 0, 0, (0.5, 64.0, 0.5), CATALOG,
    );
    (shared, player(1), player(2))
}

pub(super) async fn properties(stream: &Outgoing<'_>, offset: usize) -> Vec<(i32, u16, u16)> {
    let mut bytes = &stream.queued()[offset..];
    let mut properties = Vec::new();
    while !bytes.is_empty() {
        let packet = read_packet(&mut bytes).await.unwrap();
        assert_eq!(packet.id, 0x13);
        let mut input = Cursor::new(packet.payload());
        properties.push((input.varint().unwrap(), input.u16().unwrap(), input.u16().unwrap()));
        assert_eq!(input.offset, packet.payload().len());
    }
    properties
}

fn publish(shared: &Shared) {
    shared.world_in(Dimension::Overworld).lock().unwrap().publish_contents(Default::default());
}

#[tokio::test]
async fn crafter_empty_slot_toggle_reaches_both_clients_once() {
    let (shared, mut actor, mut witness) = fixture("crafter");
    shared.world_in(Dimension::Overworld).lock().unwrap().with_container(AT.0, AT.1, AT.2, |crafter| {
        crafter.slots[0] = Some(Stack::new(blocks::item_named("stick").unwrap(), 1));
    }).unwrap();
    let mut actor_stream = Outgoing::capture_774_or_777(JavaVersion::V1_21_11);
    let mut witness_stream = Outgoing::capture_774_or_777(JavaVersion::V26_3);
    witness.window_counter = 1;
    open_window(&mut actor_stream, &shared, &mut actor, AT).await.unwrap();
    open_window(&mut witness_stream, &shared, &mut witness, AT).await.unwrap();
    assert_eq!(actor.window.as_ref().unwrap().props, vec![0; 10]);
    assert_eq!(witness.window.as_ref().unwrap().props, vec![0; 10]);
    let actor_start = actor_stream.queued().len();
    let witness_start = witness_stream.queued().len();
    publish(&shared);
    crafter_slot_state(&shared, &actor, 1, 4, false);
    crafter_slot_state(&shared, &actor, 1, 4, false);
    crafter_slot_state(&shared, &actor, 2, 3, false);
    crafter_slot_state(&shared, &actor, 1, 9, false);
    crafter_slot_state(&shared, &actor, 1, 0, false);
    for _ in 0..2 {
        send_window_changes(&mut actor_stream, &shared, &mut actor).await.unwrap();
        send_window_changes(&mut witness_stream, &shared, &mut witness).await.unwrap();
    }
    assert_eq!(properties(&actor_stream, actor_start).await, [(1, 4, 1)]);
    assert_eq!(properties(&witness_stream, witness_start).await, [(2, 4, 1)]);
}

#[tokio::test]
async fn lectern_pages_are_shared_and_invalid_turns_do_not_publish_changes() {
    let (shared, mut actor, mut witness) = fixture("lectern");
    {
        let mut world = shared.world_in(Dimension::Overworld).lock().unwrap();
        let book = Stack::new(blocks::item_named("writable_book").unwrap(), 1);
        assert_eq!(redstone::lectern::place_book(&mut world, AT, Some(book), 3), Some(true));
    }
    let mut actor_stream = Outgoing::capture_774_or_777(JavaVersion::V26_3);
    let mut witness_stream = Outgoing::capture_774_or_777(JavaVersion::V1_21_11);
    witness.window_counter = 1;
    open_window(&mut actor_stream, &shared, &mut actor, AT).await.unwrap();
    open_window(&mut witness_stream, &shared, &mut witness, AT).await.unwrap();
    assert_eq!(actor.window.as_ref().unwrap().props, [0]);
    assert_eq!(witness.window.as_ref().unwrap().props, [0]);
    let actor_start = actor_stream.queued().len();
    let witness_start = witness_stream.queued().len();
    publish(&shared);
    let mut reaction = Reaction::default();
    lectern_button(&shared, &mut actor, 1, 1, &mut reaction);
    lectern_button(&shared, &mut actor, 2, 2, &mut reaction);
    lectern_button(&shared, &mut actor, 1, 2, &mut reaction);
    assert!(reaction.window_property.is_none());
    for _ in 0..2 {
        send_window_changes(&mut witness_stream, &shared, &mut witness).await.unwrap();
        send_window_changes(&mut actor_stream, &shared, &mut actor).await.unwrap();
    }
    assert_eq!(properties(&actor_stream, actor_start).await, [(1, 0, 1)]);
    assert_eq!(properties(&witness_stream, witness_start).await, [(2, 0, 1)]);
}
