use super::*;
use JavaVersion::{V26_1_2 as OLD, V26_3 as NEW};

fn bytes(hex: &str) -> Vec<u8> { hex.as_bytes().as_chunks::<2>().0.iter().map(|s| u8::from_str_radix(std::str::from_utf8(s).unwrap(),16).unwrap()).collect() }
fn records() -> serde_json::Value { serde_json::from_str(include_str!("../testdata/entity-observations.json")).unwrap() }

fn sync_with_speed(speed:[f64;3])->Vec<u8> {
    let mut body=vec![0x23,7];
    for value in [3.5,0.0,3.5].into_iter().chain(speed) {body.extend(value.to_be_bytes());}
    body.extend(0f32.to_be_bytes());body.extend(0f32.to_be_bytes());body.push(1);body
}

#[test]
fn sync_does_not_duplicate_an_explicit_velocity_but_preserves_a_stop() {
    let mut tracker=Tracker::default();tracker.entities.insert(7,0);
    let mut motion=vec![0x65,7];crate::entity_sync::push_velocity(&mut motion,0.0,-0.078,0.0);
    assert_eq!(tracker.translate_packets(OLD,NEW,&motion,context()).unwrap().len(),1);
    assert_eq!(tracker.translate_packets(OLD,NEW,&sync_with_speed([0.0,-0.078,0.0]),context()).unwrap().len(),1);
    let stop=sync_with_speed([0.0;3]);
    assert_eq!(tracker.translate_packets(OLD,NEW,&stop,context()).unwrap().len(),2);
    assert_eq!(tracker.translate_packets(OLD,NEW,&stop,context()).unwrap().len(),2);
    // Явные повторные толчки сохраняются: подавляется только синтетический motion.
    assert_eq!(tracker.translate_packets(OLD,NEW,&motion,context()).unwrap().len(),1);
    assert_eq!(tracker.translate_packets(OLD,OLD,&stop,context()).unwrap()[0],stop);
}

#[test]
fn destroyed_entity_does_not_leave_a_velocity_for_a_reused_id() {
    let mut tracker=Tracker::default();tracker.entities.insert(7,0);
    let stop=sync_with_speed([0.0;3]);
    assert_eq!(tracker.translate_packets(OLD,NEW,&stop,context()).unwrap().len(),2);
    tracker.translate_packets(OLD,NEW,&[0x65,7,0],context()).unwrap();
    let (id,_)=(0..141).find_map(|id| crate::generated_ids::packet_info(RegistryKind::PlayClientbound,false,id).filter(|(n,_)| *n=="entity_destroy").map(|info|(id,info))).unwrap();
    let mut destroy=Vec::new();uint(&mut destroy,id as u32);destroy.extend([1,7]);
    tracker.translate_packets(OLD,NEW,&destroy,context()).unwrap();
    tracker.entities.insert(7,0);
    assert_eq!(tracker.translate_packets(OLD,NEW,&stop,context()).unwrap().len(),2);
}
fn context() -> wire::Context {
    // Проба согласовала Known Packs официального сервера. Kebab имеет index24
    // в обоих наборах; это разрешение относится только к данной записи.
    wire::Context { metadata_registry_counts: &[("minecraft:painting_variant",51)], ..Default::default() }
}
fn cb(body: &[u8], from: JavaVersion, to: JavaVersion, context: wire::Context) -> Result<Vec<u8>,wire::Error> {
    wire::translate_with_context(State::Play,Direction::Clientbound,from,to,body,context).map(Cow::into_owned)
}
fn normalize_uuid(mut packet: Vec<u8>) -> Vec<u8> {
    let mut input = Cursor::new(&packet); input.uint().unwrap(); input.uint().unwrap();
    let pos = packet.len()-input.remaining(); packet[pos..pos+16].fill(0); packet
}

#[test]
fn removed_bed_updates_are_validated_then_omitted_only_for_777() {
    let mut body=vec![6];body.extend([0;8]);body.extend([25,0]);
    let mut tracker=Tracker::default();
    assert!(tracker.translate_packets(OLD,NEW,&body,context()).unwrap().is_empty());
    assert_eq!(tracker.translate_packets(OLD,OLD,&body,context()).unwrap()[0],body);
    body.pop();
    assert!(tracker.translate_packets(OLD,NEW,&body,context()).is_err());
}

#[test]
fn official_spawns_and_metadata_match_in_both_directions() {
    let data = records();
    assert_eq!(data["old"]["entities"].as_array().unwrap().len(),11);
    assert_eq!(data["new"]["entities"].as_array().unwrap().len(),11);
    for (old,new) in data["old"]["entities"].as_array().unwrap().iter().zip(data["new"]["entities"].as_array().unwrap()) {
        assert_eq!(old["type"],new["type"]);
        for (from,to,source,target) in [(OLD,NEW,old,new),(NEW,OLD,new,old)] {
            let mut tracker = Tracker::default();
            for name in ["spawn_entity","entity_metadata"] {
                let packet = |entry: &serde_json::Value| bytes(entry["packets"].as_array().unwrap().iter().find(|p| p["name"]==name).unwrap()["body"].as_str().unwrap());
                let source = packet(source); let target = packet(target);
                let actual = tracker.translate(from,to,&source,context()).unwrap().into_owned();
                if name == "spawn_entity" { assert_eq!(normalize_uuid(actual),normalize_uuid(target),"{}",old["type"]); }
                else { assert_eq!(actual,target,"{}",old["type"]); }
            }
        }
    }
}

#[test]
fn official_respawns_preserve_previous_mode_and_negative_sea_level() {
    let data = records();
    for (old,new) in data["old"]["respawns"].as_array().unwrap().iter().zip(data["new"]["respawns"].as_array().unwrap()) {
        let old=bytes(old["body"].as_str().unwrap()); let new=bytes(new["body"].as_str().unwrap());
        assert_eq!(cb(&old,OLD,NEW,context()).unwrap(),new);
        assert_eq!(cb(&new,NEW,OLD,context()).unwrap(),old);
        for (from,to,source) in [(OLD,NEW,old),(NEW,OLD,new)] {
            for len in 0..source.len() { assert!(cb(&source[..len],from,to,context()).is_err()); }
            let mut bad=source.clone(); bad.push(0); assert!(cb(&bad,from,to,context()).is_err());
            *bad.last_mut().unwrap()=4; bad.remove(bad.len()-2); assert!(cb(&bad,from,to,context()).is_err());
        }
    }
}

#[test]
fn metadata_requires_spawn_and_failed_packets_do_not_change_tracking() {
    let data=records(); let entity=&data["old"]["entities"][2];
    let spawn=bytes(entity["packets"][0]["body"].as_str().unwrap());
    let meta=bytes(entity["packets"][1]["body"].as_str().unwrap());
    let mut tracker=Tracker::default();
    assert!(matches!(tracker.translate(OLD,NEW,&meta,context()),Err(wire::Error::Entity(Error::UnknownEntity(_)))));
    for len in 0..spawn.len() {
        assert!(tracker.translate(OLD,NEW,&spawn[..len],context()).is_err());
        assert!(tracker.entities.is_empty());
    }
    tracker.translate(OLD,NEW,&spawn,context()).unwrap();
    for len in 0..meta.len() { assert!(tracker.translate(OLD,NEW,&meta[..len],context()).is_err()); }
    assert_eq!(tracker.entities.len(),1);
    assert!(tracker.translate(OLD,NEW,&meta,context()).is_ok());
    let mut removed=Vec::new();
    let (id,_)=(0..141).find_map(|id| crate::generated_ids::packet_info(RegistryKind::PlayClientbound,false,id).filter(|(n,_)| *n=="entity_destroy").map(|info|(id,info))).unwrap();
    uint(&mut removed,id as u32); removed.extend([1,entity["id"].as_u64().unwrap() as u8]);
    let mut invalid=removed.clone(); invalid.push(0);
    assert!(tracker.translate(OLD,NEW,&invalid,context()).is_err()); assert_eq!(tracker.entities.len(),1);
    tracker.translate(OLD,NEW,&removed,context()).unwrap(); assert!(tracker.entities.is_empty());
    assert!(tracker.translate(OLD,NEW,&meta,context()).is_err());
}

#[test]
fn dimension_change_clears_entities_but_same_dimension_respawn_keeps_them() {
    let data=records(); let mut tracker=Tracker::default();
    let login=include_bytes!("../testdata/play-login-26.1.2.bin");
    tracker.translate(OLD,NEW,login,wire::Context {online_mode:Some(false),..context()}).unwrap();
    let entity=&data["old"]["entities"][0]; let spawn=bytes(entity["packets"][0]["body"].as_str().unwrap());
    tracker.translate(OLD,NEW,&spawn,context()).unwrap(); assert_eq!(tracker.entities.len(),2);
    let nether=bytes(data["old"]["respawns"][0]["body"].as_str().unwrap());
    tracker.translate(OLD,NEW,&nether,context()).unwrap(); assert_eq!(tracker.entities.len(),1);
    tracker.translate(OLD,NEW,&spawn,context()).unwrap();
    tracker.translate(OLD,NEW,&nether,context()).unwrap(); assert_eq!(tracker.entities.len(),2);
}

#[test]
fn duplicate_fields_unsupported_serializers_and_new_age_fields_are_not_dropped() {
    let slime=entity_layouts::LAYOUTS.iter().position(|v| v.0=="slime").unwrap() as u32;
    let context=wire::Context {entity_kind:Some(slime),..context()};
    assert_eq!(cb(&[0x63,4,16,1,4,255],OLD,NEW,context).unwrap(),[0x65,4,18,1,4,255]);
    for bad in [vec![0x63,4,16,1,4,16,1,2,255],vec![0x63,4,9,44,255],vec![0x63,4,254,0,0,255]] {
        assert!(cb(&bad,OLD,NEW,context).is_err());
    }
    assert!(matches!(cb(&[0x65,4,16,8,1,255],NEW,OLD,context),Err(wire::Error::Entity(Error::MissingField("baby")))));
    assert!(matches!(cb(&[0x65,4,17,8,0,255],NEW,OLD,context),Err(wire::Error::Entity(Error::MissingField("age_locked")))));
    // Пустой metadata без контекста тоже не означает известную сущность.
    assert_eq!(cb(&[0x63,4,255],OLD,NEW,wire::Context::default()),Err(wire::Error::MissingEntityContext));
}

#[test]
fn dynamic_registry_ids_need_explicit_shared_context() {
    let painting=entity_layouts::LAYOUTS.iter().position(|v| v.0=="painting").unwrap() as u32;
    let body=[0x63,9,9,34,25,255];
    assert!(cb(&body,OLD,NEW,wire::Context {entity_kind:Some(painting),..Default::default()}).is_err());
    assert!(cb(&body,OLD,NEW,wire::Context {entity_kind:Some(painting),..context()}).is_ok());
    for holder in [0,52,127] {
        let mut bad=body;bad[4]=holder;
        assert!(cb(&bad,OLD,NEW,wire::Context {entity_kind:Some(painting),..context()}).is_err());
    }
}

#[test]
fn optional_block_state_uses_zero_for_absence_and_direct_ids_otherwise() {
    let enderman=entity_layouts::LAYOUTS.iter().position(|v| v.0=="enderman").unwrap() as u32;
    let context=wire::Context {entity_kind:Some(enderman),..context()};
    // Перед bamboo_planks777вставлен новый блок: ошибка «+1» здесь видна.
    for (old,new) in [(0,0),(27,28)] {
        assert_eq!(cb(&[0x63,1,16,15,old,255],OLD,NEW,context).unwrap(),[0x65,1,16,15,new,255]);
        assert_eq!(cb(&[0x65,1,16,15,new,255],NEW,OLD,context).unwrap(),[0x63,1,16,15,old,255]);
    }
}

#[test]
fn poplar_boats_spawn_with_wire_kinds_only_with_the_preview_content() {
    let data=records(); let entity=&data["old"]["entities"][2];
    let spawn=bytes(entity["packets"][0]["body"].as_str().unwrap());
    let mut input=Cursor::new(&spawn); input.uint().unwrap(); input.uint().unwrap(); input.take(16).unwrap();
    let at=spawn.len()-input.remaining();
    let old_kind=input.uint().unwrap(); assert!(old_kind<128,"вид занимает один байт");
    let preview=wire::Context { items: items::Context { content: crate::content::ContentCodec::white_slab_preview(), ..Default::default() }, ..context() };
    for (internal,wire_kind) in [(157u8,106u8),(158,107)] {
        let mut patched=spawn[..at].to_vec(); uint(&mut patched,u32::from(internal)); patched.extend_from_slice(&spawn[at+1..]);
        let mut tracker=Tracker::default();
        let out=tracker.translate(OLD,NEW,&patched,preview).unwrap();
        let mut output=Cursor::new(&out); output.uint().unwrap(); output.uint().unwrap(); output.take(16).unwrap();
        assert_eq!(output.uint().unwrap(),u32::from(wire_kind));
        assert_eq!(tracker.entities.len(),1);
        // Без предварительного профиля такого вида нет.
        assert!(Tracker::default().translate(OLD,NEW,&patched,context()).is_err());
    }
}

#[test]
fn sulfur_cube_layout_and_ids_follow_the_observed_777_indices() {
    // Прогон официального 26.3: baby 16, size 18 (= Size + 1), from_bucket 20; внутренние индексы куба равны индексам 777.
    let cube=entity_layouts::LAYOUTS.iter().find(|v| v.0=="sulfur_cube").unwrap();
    assert_eq!(cube.1,cube.2);
    assert_eq!((cube.2[16],cube.2[17],cube.2[18],cube.2[19],cube.2[20]),("baby","age_locked","size","max_fuse","from_bucket"));
    assert_eq!(crate::content::entity_ids_of("sulfur_cube_spawn_egg"),Some((160,133)));
    assert_eq!(crate::content::ContentCodec::white_slab_preview().entity_layout_base(160),Some("sulfur_cube"));
    // Большой куб: здоровье 8,0 и размер 2 - как в записи официального сервера (09 03 41000000 12 01 02).
    let kind=entity_layouts::LAYOUTS.iter().position(|v| v.0=="sulfur_cube").unwrap() as u32;
    let context=wire::Context {entity_kind:Some(kind),..context()};
    let packet=[0x63,2,9,3,0x41,0,0,0,18,1,2,255];
    assert_eq!(cb(&packet,OLD,NEW,context).unwrap()[1..],packet[1..]);
}

#[test]
fn stationary_sync_omits_only_explicitly_redundant_zero_motion() {
    let mut tracker=Tracker::default();
    let known_still=wire::Context {stationary_position_only:true,..context()};
    let zero=sync_with_speed([0.;3]);let moving=sync_with_speed([0.5,0.,0.]);
    assert_eq!(tracker.translate_packets(OLD,NEW,&zero,known_still).unwrap().len(),1);
    assert_eq!(tracker.translate_packets(OLD,NEW,&zero,context()).unwrap().len(),2);
    assert_eq!(tracker.translate_packets(OLD,NEW,&moving,known_still).unwrap().len(),2);
    assert_eq!(tracker.translate_packets(OLD,OLD,&zero,known_still).unwrap()[0].as_ref(),zero);
}

#[test]
fn tnt_minecart_priming_event_maps_both_directions_without_changing_others() {
    let mut tracker=Tracker::default();
    let tnt=entity_layouts::LAYOUTS.iter().position(|row|row.0=="tnt_minecart").unwrap() as u32;
    tracker.entities.insert(7,tnt);
    let mut event=vec![0x22];event.extend(7i32.to_be_bytes());event.push(10);
    let upgraded=tracker.translate(OLD,NEW,&event,context()).unwrap().into_owned();assert_eq!(upgraded.last(),Some(&70));
    assert_eq!(tracker.translate(NEW,OLD,&upgraded,context()).unwrap().as_ref(),event);
    tracker.entities.insert(7,entity_layouts::PLAYER);
    assert_eq!(tracker.translate(OLD,NEW,&event,context()).unwrap().last(),Some(&10));
    tracker.entities.remove(&7);
    assert_eq!(tracker.translate(OLD,NEW,&event,context()).unwrap().last(),Some(&10));
}

fn track_collect_entity_774(tracker: &mut Tracker, entity_id: u8, name: &str) {
    let kind = if name == "sulfur_cube" {
        160 // Внутренний ID каталога Preview26_3.
    } else {
        entity_layouts::LAYOUTS.iter().position(|row| row.0 == name).unwrap() as u32
    };
    let mut spawn = vec![0x01, entity_id];
    spawn.extend([0; 16]); // UUID
    uint(&mut spawn, kind);
    spawn.extend([0; 24]); // Координаты
    spawn.extend([0; 5]); // LP Vec3, три угла, spawn data
    let context = wire::Context {
        items: items::Context {
            content: crate::content::ContentCodec::white_slab_preview(),
            ..Default::default()
        },
        ..Default::default()
    };
    assert!(!tracker.tracks(u32::from(entity_id)));
    crate::client_774::clientbound(tracker, &spawn, context).unwrap();
    assert!(tracker.tracks(u32::from(entity_id)));
}

#[test]
fn collect_774_accepts_projectiles_and_xp_only_for_a_player() {
    let mut tracker = Tracker::default();
    track_collect_entity_774(&mut tracker, 1, "player");
    track_collect_entity_774(&mut tracker, 2, "allay");
    for (entity_id, kind) in [(3, "experience_orb"), (4, "arrow"), (5, "spectral_arrow"), (6, "trident")] {
        track_collect_entity_774(&mut tracker, entity_id, kind);
        let packet = [0x7c, entity_id, 1, 1];
        assert_eq!(
            crate::client_774::clientbound(&mut tracker, &packet, context()).unwrap().as_ref(),
            &[0x7a, entity_id, 1, 1],
        );
        let with_mob = [0x7c, entity_id, 2, 1];
        assert_eq!(
            crate::client_774::clientbound(&mut tracker, &with_mob, context()),
            Err(failure(Error::UnknownEntity(2))),
        );
        let wrong_count = [0x7c, entity_id, 1, 2];
        assert_eq!(
            crate::client_774::clientbound(&mut tracker, &wrong_count, context()),
            Err(wire::Error::Invalid),
        );
    }
}

#[test]
fn collect_774_accepts_item_stacks_for_supported_mobs_and_rejects_bad_references() {
    let mut tracker = Tracker::default();
    track_collect_entity_774(&mut tracker, 1, "item");
    for (entity_id, kind) in [(2, "player"), (3, "allay"), (4, "fox"), (5, "panda"), (6, "piglin"), (7, "sulfur_cube")] {
        track_collect_entity_774(&mut tracker, entity_id, kind);
        let packet = [0x7c, 1, entity_id, 3];
        assert_eq!(
            crate::client_774::clientbound(&mut tracker, &packet, context()).unwrap().as_ref(),
            &[0x7a, 1, entity_id, 3],
        );
    }
    track_collect_entity_774(&mut tracker, 8, "zombie");
    for (item, collector, unknown) in [(9, 2, 9), (8, 2, 8), (1, 8, 8), (1, 9, 9)] {
        let packet = [0x7c, item, collector, 1];
        assert_eq!(
            crate::client_774::clientbound(&mut tracker, &packet, context()),
            Err(failure(Error::UnknownEntity(unknown))),
        );
    }
    for packet in [&[0x7c, 1, 2, 0][..], &[0x7c, 1, 2, 0x80, 1], &[0x7c, 1, 2, 1, 0]] {
        assert_eq!(
            crate::client_774::clientbound(&mut tracker, packet, context()),
            Err(wire::Error::Invalid),
        );
    }
}
