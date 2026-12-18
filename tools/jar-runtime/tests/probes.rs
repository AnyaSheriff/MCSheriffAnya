//! Внешние пробы из собственных исходников Gradle. Для обычных тестов
//! библиотеки JDK и файлы JAR не нужны.
use mcsa_jar::{Action, Actor, ActorKind, Block, BukkitEvent, Dispatch, FabricPhase, FabricStartup,
    Kind, Plugin, Priority, check, inspect};

fn jar(name: &str) -> Vec<u8> {
    let dir = std::env::var_os("MCSA_PROBE_JARS").expect("задайте MCSA_PROBE_JARS");
    std::fs::read(std::path::PathBuf::from(dir).join(format!("{name}.jar"))).unwrap()
}

fn player() -> Actor {
    Actor { name: "Player1".into(), kind: ActorKind::Player("example".into()), level: 0 }
}

fn console() -> Actor {
    Actor { name: "Console".into(), kind: ActorKind::Console, level: 4 }
}

fn log(s: &str) -> Action { Action::Log(s.into()) }
fn reply(s: &str) -> Action { Action::Reply(s.into()) }
fn message(s: &str) -> Action { Action::Message { uuid: "example".into(), text: s.into() } }

#[test]
#[ignore = "Gradle probes"]
fn translated_values_match_the_same_class_on_java() {
    let dir = std::env::var_os("MCSA_PROBE_JARS").expect("задайте MCSA_PROBE_JARS");
    let expected = std::fs::read_to_string(std::path::PathBuf::from(dir).join("values.tsv")).unwrap();
    assert_eq!(expected.lines().count(), 256);
    let (mut plugin, _) = Plugin::load(Kind::Bukkit, &jar("values"), 0, 0).unwrap();
    for (i, row) in expected.lines().enumerate() {
        let (index, text) = row.split_once('\t').unwrap();
        assert_eq!(index, i.to_string());
        let result = plugin.command(console(), "valprobe", &[index.to_owned()])
            .unwrap_or_else(|e| panic!("проба {index}: {e}"));
        assert!(result.success, "проба {i}");
        assert_eq!(result.actions, [reply(text)], "проба {i}");
    }
}

#[test]
#[ignore = "Gradle probes"]
fn bukkit_priority_order_and_cancellation_cross_plugin_boundaries() {
    for order in [["order-a", "order-b"], ["order-b", "order-a"]] {
        let mut plugins = order.map(|name| Plugin::load(Kind::Bukkit, &jar(name), 0, 0).unwrap().0);
        let mut deliver = |event: &mut BukkitEvent| {
            let mut actions = Vec::new();
            let mut dispatches = [Dispatch::default(), Dispatch::default()];
            for priority in Priority::ALL {
                for (p, state) in plugins.iter_mut().zip(&mut dispatches) {
                    if event.observes(p, priority) {
                        actions.extend(event.dispatch(p, priority, state).unwrap().actions);
                        assert!(state.take_completed_actions().is_empty(), "повтор действий после успеха");
                    }
                }
            }
            actions
        };
        assert_eq!(deliver(&mut BukkitEvent::connection(player(), true)), [
            log("order join B low Player1"), log("order join A normal Player1"), log("order join B monitor Player1"),
        ]);
        let ties = order.map(|name| if name == "order-a" { log("order tie A") } else { log("order tie B") });
        assert_eq!(deliver(&mut BukkitEvent::chat(player(), "order-tie".into())), ties);
        for (text, x, denied) in [("pass", 1, false), ("stop", -1, true)] {
            let mut chat = BukkitEvent::chat(player(), format!("order-{text}"));
            let mut block = BukkitEvent::block_break(player(), Block {
                pos: [x, 100, 2], material: "STONE".to_owned(), has_entity: false,
            });
            for (event, name) in [(&mut chat, "chat"), (&mut block, "block")] {
                let mut expected = vec![
                    log(&format!("order {name} A lowest true")), log(&format!("order {name} B high true")),
                ];
                if !denied { expected.push(log(&format!("order {name} A highest false"))); }
                expected.push(log(&format!("order {name} A monitor {denied}")));
                assert_eq!(deliver(event), expected, "{order:?} {name} {text}");
                assert_eq!(event.cancelled(), denied);
            }
            assert_eq!(chat.message(), format!("marked-{text}"));
        }
        assert_eq!(deliver(&mut BukkitEvent::connection(player(), false)), [
            log("order quit A lowest Player1"), log("order quit B high Player1"), log("order quit A monitor Player1"),
        ]);
    }
}

#[test]
#[ignore = "Gradle probes"]
fn bukkit_failed_listener_preserves_completed_listeners_at_the_same_priority() {
    let chat = BukkitEvent::chat(player(), "order-fault".into());
    let mine = BukkitEvent::block_break(player(), Block {
        pos: [3, 100, 2], material: "STONE".into(), has_entity: false,
    });
    for (kind, mut event) in [("chat", chat), ("block", mine)] {
        let mut a = Plugin::load(Kind::Bukkit, &jar("order-a"), 0, 0).unwrap().0;
        let mut b = Plugin::load(Kind::Bukkit, &jar("order-b"), 0, 0).unwrap().0;
        let mut state = Dispatch::default();
        let error = event.dispatch(&mut a, Priority::Lowest, &mut state).unwrap_err();
        assert!(error.contains("деление на нуль"), "{error}");
        assert!(event.cancelled(), "{kind}");
        if kind == "chat" { assert_eq!(event.message(), "committed-fault"); }
        assert_eq!(state.take_completed_actions(), [
            log(&format!("order fault {kind} A committed")),
            message(&format!("order fault {kind} saved")),
        ]);
        assert!(state.take_completed_actions().is_empty());

        // Ведущий уже исключил A. Наблюдатель B видит результат первого
        // слушателя и ни одного изменения из аварийного вызова.
        let mut observer = Dispatch::default();
        let low = event.dispatch(&mut b, Priority::Low, &mut observer).unwrap();
        assert!(low.cancelled && low.actions.is_empty());
        let later = event.dispatch(&mut b, Priority::High, &mut observer).unwrap();
        assert_eq!(later.actions, [log(&format!("order fault {kind} B observed true"))]);
        assert!(later.cancelled && event.cancelled());
        assert!(observer.take_completed_actions().is_empty());
    }
}

#[test]
#[ignore = "Gradle probes"]
fn bukkit_same_priority_listeners_share_a_message_limit_before_commit() {
    let mut plugin = Plugin::load(Kind::Bukkit, &jar("order-a"), 0, 0).unwrap().0;
    let mut event = BukkitEvent::chat(player(), "order-budget".into());
    let mut state = Dispatch::default();
    let error = event.dispatch(&mut plugin, Priority::Lowest, &mut state).unwrap_err();
    assert!(error.contains("слишком много сообщений"), "{error}");
    assert!(event.cancelled());
    assert_eq!(event.message(), "committed-budget");
    assert_eq!(state.take_completed_actions(), [log("order budget saved")]);
    assert!(state.take_completed_actions().is_empty());
}

#[test]
#[ignore = "Gradle probes"]
fn bukkit_tasks_distinguish_queued_running_cancelled_and_finished() {
    let bytes = jar("scheduled");
    for late in [0, 1000] {
        let (mut p, out) = Plugin::load(Kind::Bukkit, &bytes, 10, 0).unwrap();
        assert_eq!(out.actions, [log("sched ready true/false/false true/false/false false/false/true")]);
        assert!(!p.wants_tick(10));
        assert!(p.wants_tick(11));
        let first = 11 + late;
        assert_eq!(p.tick(first).unwrap().actions, [
            log("sched once false/true/false"),
            log("sched repeat 1 false/true/false"),
        ]);
        assert!(!p.wants_tick(first + 1));
        assert!(p.tick(first + 1).unwrap().actions.is_empty());
        assert!(p.wants_tick(first + 2));
        assert_eq!(p.tick(first + 2).unwrap().actions, [
            log("sched repeat 2 false/true/false"),
            log("sched self false/true/true"),
        ]);
        assert!(p.wants_tick(first + 3));
        assert_eq!(p.tick(first + 3).unwrap().actions, [
            log("sched done false/false/false false/false/true false/false/true false/true/true"),
        ]);
        assert!(!p.wants_tick(u64::MAX));
        assert!(p.tick(first + 100).unwrap().actions.is_empty());
    }
}

#[test]
#[ignore = "Gradle probes"]
fn fabric_bootstrap_shares_metadata_and_separates_entrypoints_from_world_events() {
    use FabricPhase::*;
    for order in [["modinfo", "fabric", "named"], ["named", "fabric", "modinfo"]] {
        let mut mods = order.map(|name| FabricStartup::translate(&jar(name)).unwrap());
        let peers: std::sync::Arc<[_]> = mods.iter().map(|m| m.container().clone()).collect();
        assert!(mods[0].advance(Server, peers.clone()).is_err());
        assert!(mods[0].advance(Main, std::sync::Arc::from([])).is_err());
        let duplicate = [peers[0].clone(), peers[0].clone()];
        assert!(mods[0].advance(Main, duplicate.into()).is_err());
        for phase in FabricPhase::BEFORE_WORLD {
            let mut messages = Vec::new();
            for m in &mut mods { messages.extend(m.advance(phase, peers.clone()).unwrap()); }
            messages.sort();
            match phase {
                Main => assert_eq!(messages, ["fabric main", "mods iter/3/1/1/6", "mods peer/tunnels/1.0",
                        "mods query/3/true/true/true/false/false", "mods self/modinfo/Mod Info/2.3.4-test/Пример мода", "named main"]),
                Server => assert_eq!(messages, ["fabric server", "named server"]),
                Commands => assert_eq!(messages, ["named commands"]),
                Starting => assert_eq!(messages, ["named starting"]),
            }
        }
        assert!(mods[0].advance(Starting, peers.clone()).is_err());
        let mut actions = Vec::new();
        for m in mods {
            let (plugin, out) = m.finish(peers.clone()).unwrap();
            assert!(peers.contains(&plugin.fabric_mod().unwrap()));
            actions.extend(out.actions);
        }
        let mut expected = [log("fabric started"), log("named started")];
        if order[0] == "named" { expected.reverse(); }
        assert_eq!(actions, expected);
    }
    let m = FabricStartup::translate(&jar("named")).unwrap();
    let container = m.container().clone();
    assert!(m.finish(std::sync::Arc::from([container])).is_err());
    let mut m = FabricStartup::translate(&jar("named")).unwrap();
    let own = m.container().clone();
    for phase in FabricPhase::BEFORE_WORLD {
        m.advance(phase, std::sync::Arc::from([own.clone()])).unwrap();
    }
    assert!(m.finish(std::sync::Arc::from([own.clone(), own])).is_err());
}

#[test]
#[ignore = "Gradle probes"]
fn fabric_visible_metadata_tracks_load_and_unload_and_retains_identity() {
    let bytes = jar("modinfo");
    let (mut p, init) = Plugin::load(Kind::Fabric, &bytes, 0, 0).unwrap();
    let description = "mods self/modinfo/Mod Info/2.3.4-test/Пример мода";
    let solo = "mods query/1/true/true/false/false/false";
    let both = "mods query/2/true/true/true/false/false";
    let peer = "mods peer/tunnels/1.0";
    let iter1 = "mods iter/1/1/0/6";
    let iter2 = "mods iter/2/1/1/6";
    assert_eq!(init.actions, [log(description), log(solo), log(iter1)]);
    let own = p.fabric_mod().unwrap();
    let duplicate = [own.clone(), own.clone()];
    let (mut bukkit, _) = Plugin::load_with_mods(Kind::Bukkit, &jar("bukkit"), 0, 0, &duplicate).unwrap();
    bukkit.update_mods(duplicate.clone().into()).unwrap();
    assert!(bukkit.fabric_mod().is_none());
    assert!(Plugin::load_with_mods(Kind::Fabric, &bytes, 0, 0, &duplicate).is_err());
    let (tunnels, _) = Plugin::load_with_mods(Kind::Fabric, &jar("fabric"), 0, 0, std::slice::from_ref(&own)).unwrap();
    let other = tunnels.fabric_mod().unwrap();
    p.update_mods(vec![other.clone(), own.clone()].into()).unwrap();
    assert_eq!(p.join(player()).unwrap().actions, [log(both), log(iter2), log(peer)]);
    assert_eq!(p.fabric_mod().unwrap(), own);
    p.update_mods(vec![own.clone()].into()).unwrap();
    assert_eq!(p.join(player()).unwrap().actions, [log(solo), log(iter1)]);
    let (replacement, out) = Plugin::load_with_mods(Kind::Fabric, &bytes, 1, 0, &[own.clone(), other]).unwrap();
    assert_eq!(out.actions, [log(description), log(both), log(iter2), log(peer)]);
    let fresh = replacement.fabric_mod().unwrap();
    assert_ne!(fresh, own);
    for invalid in [vec![], vec![fresh.clone()], vec![fresh.clone(), own.clone()], vec![own.clone(), fresh]] {
        assert!(p.update_mods(invalid.into()).is_err());
        assert_eq!(p.fabric_mod().unwrap(), own);
        assert_eq!(p.join(player()).unwrap().actions, [log(solo), log(iter1)]);
    }
}

#[test]
#[ignore = "Gradle probes"]
fn bukkit_tab_handlers_alias_permissions_executor_and_fallback() {
    let (mut p, _) = Plugin::load(Kind::Bukkit, &jar("hints"), 0, 0).unwrap();
    for (label, words, expected) in [
        ("hints", vec![""], Some(vec!["amber", "azure", "синий"])),
        ("hx", vec!["a"], Some(vec!["amber", "azure"])),
        ("hx", vec!["с"], Some(vec!["синий"])),
        ("hx", vec!["who", "abc"], Some(vec!["Player1-hints-hx-2-abc"])),
        ("Hx", vec!["who", "abc"], Some(vec!["Player1-hints-Hx-2-abc"])),
        ("hx", vec!["fallback"], Some(vec!["plugin-hx"])),
        ("hx", vec!["empty"], Some(vec![])),
        ("hints", vec!["names"], None),
        ("hintreset", vec![""], Some(vec!["plugin-hintreset"])),
        ("hintlambda", vec![""], Some(vec!["lambda-hintlambda"])),
        ("hintexec", vec![""], Some(vec!["exec-hintexec"])),
        ("hintexec", vec!["names"], None),
        ("hintplain", vec![""], None),
        ("hintop", vec![""], Some(vec![])),
        ("hxo", vec![""], Some(vec![])),
    ] {
        let args = words.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        let result = p.complete(player(), label, &args).unwrap();
        assert_eq!(result, expected.map(|items| items.into_iter().map(String::from).collect()), "{label} {args:?}");
    }
    assert_eq!(p.complete(console(), "hxo", &["".into()]).unwrap(), Some(vec!["plugin-hxo".into()]));
    assert_eq!(p.command(player(), "hx", &[]).unwrap().actions, [reply("ran-hx")]);
    assert_eq!(p.command(player(), "Hx", &[]).unwrap().actions, [reply("ran-Hx")]);
    assert_eq!(p.command(player(), "hintplain", &[]).unwrap().actions, [reply("ran-hintplain")]);
    let batch = ["batch".to_string(), "строка".to_string(), String::new()];
    let source = ["source".to_string()];
    for (actor, expected) in [
        (player(), "sender/false/false/true/true/false"),
        (console(), "sender/true/false/false/true/true"),
        (Actor { name: "Console".into(), kind: ActorKind::CommandBlock, level: 2 },
         "sender/false/true/false/false/false"),
        (Actor { level: 4, ..player() }, "sender/false/false/true/true/true"),
        (Actor { level: 0, ..console() }, "sender/true/false/false/true/false"),
    ] {
        assert_eq!(p.command(actor, "hx", &source).unwrap().actions, [reply(expected)]);
    }
    assert_eq!(p.command(player(), "Hx", &batch).unwrap().actions,
        [reply("hints"), reply("hx"), reply("Hx"), reply("batch"), reply("строка"), reply("")]);
    assert_eq!(p.command(console(), "hints", &batch).unwrap().actions,
        [reply("hints"), reply("hx"), reply("hints"), reply("console"), reply("batch"), reply("строка"), reply("")]);
    assert!(!p.command(player(), "hxo", &batch).unwrap().success);
    for arg in ["null-array", "null-item"] {
        let (mut p, _) = Plugin::load(Kind::Bukkit, &jar("hints"), 0, 0).unwrap();
        assert!(p.command(player(), "hx", &[arg.into()]).is_err(), "{arg}");
    }
    for arg in ["badtext", "baditem", "emit", "emit-array", "task"] {
        let (mut p, _) = Plugin::load(Kind::Bukkit, &jar("hints"), 0, 0).unwrap();
        assert!(p.complete(player(), "hx", &[arg.into()]).is_err(), "{arg}");
        assert!(!p.wants_tick(u64::MAX));
    }
}

#[test]
#[ignore = "Gradle probes"]
fn bukkit_joins_commands_aliases_chat_tasks_and_disable() {
    let bytes = jar("bukkit");
    assert_eq!(inspect(Kind::Bukkit,&bytes).unwrap().name,"jarwelcome");
    let (mut p, out) = Plugin::load(Kind::Bukkit,&bytes,10,0).unwrap();
    assert_eq!(out.actions,[log("bukkit load"),log("bukkit enabled")]);
    assert_eq!(p.commands().len(),4);
    assert!(!p.wants_tick(12));
    assert!(p.wants_tick(13));
    assert_eq!(p.join(player()).unwrap().actions,[message("Добро пожаловать, Player1 ✨ 1")]);
    assert_eq!(p.tick(13).unwrap().actions,[log("bukkit delayed 1")]);
    assert!(!p.wants_tick(14));
    let args = ["Я😀".to_string(),"two".to_string()];
    assert_eq!(p.command(player(),"ja",&args).unwrap().actions,[reply("player/Player1/ja/Я😀/6/1/1 🚀")]);
    assert_eq!(p.command(console(),"jarhi",&args).unwrap().actions,[reply("console/Console/jarhi/Я😀/6/2/1 🚀")]);
    let usage = p.command(player(),"jhi",&[]).unwrap();
    assert!(!usage.success);
    assert_eq!(usage.actions,[reply("/jhi <слово>")]);
    assert!(!p.command(player(),"jaradmin",&[]).unwrap().success);
    assert_eq!(p.command(player(),"ja",&["rights".into()]).unwrap().actions,[reply("JarWelcome/P/false/true/false")]);
    assert_eq!(p.command(console(),"ja",&["rights".into()]).unwrap().actions,[reply("JarWelcome/O/true/true/true")]);
    assert_eq!(p.command(console(),"jaradmin",&[]).unwrap().actions,[reply("operator Console")]);
    assert_eq!(p.chat(player(),"hi world").unwrap().replacement.as_deref(),Some("[JAR] hi world"));
    assert!(p.chat(player(),"hide-me").unwrap().cancelled);
    assert!(!p.chat(player(),"normal").unwrap().cancelled);
    assert_eq!(p.quit(player()).unwrap().actions,[log("bukkit quit Player1")]);
    for _ in 0..2000 {
        assert!(p.command(console(),"jarhi",&args).unwrap().success);
    }
    assert_eq!(p.stop().unwrap().actions,[log("bukkit disabled 2002")]);
}

#[test]
#[ignore = "Gradle probes"]
fn bukkit_permissions_aliases_metadata_and_persistent_collections() {
    let bytes = jar("access");
    let (mut p, out) = Plugin::load(Kind::Bukkit, &bytes, 10, 0).unwrap();
    assert_eq!(out.actions, [
        log("before enable false"),
        log("AccessProbe v1.3/AccessProbe/1.3/Visits/probe.AccessPlugin/true"),
        log("scheduled true/true/true/false"),
    ]);
    assert!(!p.wants_tick(13));
    for label in ["visits", "vis", "locked", "ld"] {
        let denied = p.command(console(), label, &[]).unwrap();
        assert!(!denied.success, "{label}");
        assert_eq!(denied.actions, [reply("На это у тебя нет прав")]);
    }
    for label in ["locked", "ld"] {
        assert!(!p.command(player(), label, &[]).unwrap().success);
    }
    let first = p.command(player(), "vis", &["details".into()]).unwrap();
    assert!(first.success);
    assert_eq!(first.actions, [reply("visits/vis/Player1/1/vis/1/1/true/true/false"),
                               reply("Counter /<command> 255 🚀")]);
    let other = Actor { name: "Player2".into(), kind: ActorKind::Player("two".into()), level: 1 };
    assert_eq!(p.command(other, "visits", &[]).unwrap().actions,
               [reply("visits/visits/Player2/1/vis/2/2/true/true/false")]);
    assert_eq!(p.command(player(), "visits", &[]).unwrap().actions,
               [reply("visits/visits/Player1/2/vis/2/2/true/true/false")]);
    assert_eq!(p.stop().unwrap().actions, [log("after disable false")]);
}

#[test]
#[ignore = "Gradle probes"]
fn cycles_without_roots_are_collected_and_static_fields_survive() {
    let bytes = jar("bukkit");
    let (mut p, _) = Plugin::load(Kind::Bukkit, &bytes, 0, 0).unwrap();
    let args = ["gc".into()];
    // Каждое обращение создаёт четыре объекта при лимите 1024 на весь плагин.
    // Одна пара сразу теряет корень, вторая нужна до следующего обращения.
    for n in 1..=10_000 {
        let out = p.command(player(), "ja", &args).unwrap();
        assert_eq!(out.actions, [reply(&format!("gc/{n}"))]);
    }
    let (mut other, _) = Plugin::load(Kind::Bukkit, &bytes, 0, 0).unwrap();
    assert_eq!(other.command(player(), "ja", &args).unwrap().actions, [reply("gc/1")]);
    assert_eq!(p.command(player(), "ja", &args).unwrap().actions, [reply("gc/10001")]);
}

#[test]
#[ignore = "Gradle probes"]
fn tick_boundaries_and_stopping_allow_events_in_between() {
    use mcsa_jar::TickPart::{End, Start, Tasks};
    let bytes = jar("named");
    let (mut p, _) = Plugin::load(Kind::Fabric, &bytes, 10, 0).unwrap();
    assert!(p.tick_part(10, End).unwrap().actions.is_empty());
    assert_eq!(p.tick_part(11, Start).unwrap().actions, [log("named tick start")]);
    assert!(!p.wants_tick_part(11, Start));
    assert!(p.tick_part(11, Tasks).unwrap().actions.is_empty());
    assert_eq!(p.join(player()).unwrap().actions, [log("named play join"), log("named player join")]);
    assert_eq!(p.tick_part(11, End).unwrap().actions, [log("named tick end")]);
    assert!(!p.wants_tick_part(11, End));
    let (mut swapped, _) = Plugin::load(Kind::Fabric, &bytes, 11, 0).unwrap();
    assert!(!swapped.wants_tick_part(11, End));
    assert_eq!(swapped.tick(12).unwrap().actions, [log("named tick start"), log("named tick end")]);
    assert_eq!(p.begin_stopping().unwrap().actions, [log("named stopping")]);
    assert!(p.begin_stopping().unwrap().actions.is_empty());
    assert!(!p.wants_tick(12));
    assert!(p.tick(12).unwrap().actions.is_empty());
    assert_eq!(p.quit(player()).unwrap().actions, [log("named play disconnect"), log("named player leave")]);
    assert!(p.before_save().unwrap().actions.is_empty());
    assert_eq!(p.stop().unwrap().actions, [log("named stopped")]);
    assert!(p.stop().unwrap().actions.is_empty());
    let (mut plugin, _) = Plugin::load(Kind::Bukkit, &jar("bukkit"), 0, 0).unwrap();
    assert!(plugin.begin_stopping().unwrap().actions.is_empty());
    assert_eq!(plugin.before_save().unwrap().actions, [log("bukkit disabled 0")]);
    assert!(plugin.stop().unwrap().actions.is_empty());
}

#[test]
#[ignore = "Gradle probes"]
fn named_fabric_callbacks_follow_the_pinned_descriptors() {
    let (mut p, out) = Plugin::load(Kind::Fabric, &jar("named"), 0, 0).unwrap();
    assert_eq!(out.actions, [log("named main"), log("named server"), log("named commands"),
        log("named starting"), log("named started")]);
    assert!(p.wants_tick(1));
    assert_eq!(p.tick(1).unwrap().actions, [log("named tick start"), log("named tick end")]);
    assert!(p.tick(2).unwrap().actions.is_empty());
    assert_eq!(p.join(player()).unwrap().actions, [log("named play join"), log("named player join")]);
    let sample = || Block { pos: [1, 2, 3], material: "STONE".into(), has_entity: false };
    assert_eq!(p.block_break(player(), sample(), false).unwrap().actions, [log("named before")]);
    assert_eq!(p.block_break(player(), sample(), true).unwrap().actions, [log("named canceled")]);
    assert!(p.observes_after_break());
    assert_eq!(p.after_break(player(), sample()).unwrap().actions, [log("named after")]);
    assert_eq!(p.quit(player()).unwrap().actions, [log("named play disconnect"), log("named player leave")]);
    assert_eq!(p.stop().unwrap().actions, [log("named stopping"), log("named stopped")]);
}

#[test]
#[ignore = "Gradle probes"]
fn fabric_lifecycle_connections_and_command() {
    let bytes = jar("fabric");
    let (mut p,out) = Plugin::load(Kind::Fabric,&bytes,0,0).unwrap();
    assert_eq!(out.actions,[log("fabric main"),log("fabric server"),log("fabric started")]);
    assert_eq!(p.commands().len(),1);
    assert_eq!(p.command(console(),"tunnels",&[]).unwrap().actions,[reply("tunnels/Console/0 attempts=0 cancelled=0")]);
    assert_eq!(p.join(player()).unwrap().actions,[log("fabric join 1")]);
    assert_eq!(p.command(player(),"tunnels",&[]).unwrap().actions,[reply("tunnels/Player1/1 attempts=0 cancelled=0")]);
    let extra = p.command(player(),"tunnels",&["oops".into()]).unwrap();
    assert!(!extra.success);
    assert_eq!(extra.actions,[reply("/tunnels не принимает аргументов")]);
    assert_eq!(p.quit(player()).unwrap().actions,[log("fabric quit 0")]);
    assert_eq!(p.stop().unwrap().actions,[log("fabric stopping 0")]);
}

#[test]
#[ignore = "Gradle probes"]
fn block_callbacks_distinguish_material_coordinates_and_block_entities() {
    let (mut b,_) = Plugin::load(Kind::Bukkit,&jar("bukkit"),0,0).unwrap();
    let (mut f,_) = Plugin::load(Kind::Fabric,&jar("fabric"),0,0).unwrap();
    assert!(b.observes_break(false) && !b.observes_break(true));
    assert!(f.observes_break(false) && f.observes_break(true));
    let gold = Block { pos: [1,100,1], material: "GOLD_BLOCK".into(), has_entity: false };
    let protected = b.block_break(player(),gold.clone(),false).unwrap();
    assert!(protected.cancelled);
    assert_eq!(protected.actions,[message("Bukkit отменил добычу GOLD_BLOCK"),log("bukkit break Player1/GOLD_BLOCK/1/100/1/true")]);
    let other = Block { pos: [1,-32,1], ..gold.clone() };
    assert!(!b.block_break(player(),other,false).unwrap().cancelled);
    let chest = Block { pos: [-2,100,1], material: "CHEST".into(), has_entity: true };
    let res = f.block_break(player(),chest.clone(),false).unwrap();
    assert!(res.cancelled);
    assert_eq!(res.actions,[log("fabric before -2/100/1/true")]);
    assert_eq!(f.block_break(player(),chest,true).unwrap().actions,[log("fabric canceled -2/100/1")]);
    let res = f.block_break(player(),gold,false).unwrap();
    assert!(!res.cancelled);
    assert_eq!(res.actions,[log("fabric before 1/100/1/false")]);
    assert_eq!(f.command(console(),"tunnels",&[]).unwrap().actions,[reply("tunnels/Console/0 attempts=2 cancelled=1")]);
}

#[test]
#[ignore = "Gradle probes"]
fn original_modsdk_fixtures_are_executable_as_class_files() {
    let (mut p,out) = Plugin::load(Kind::Fabric,&jar("sdk"),0,0).unwrap();
    assert_eq!(out.actions,[log("mod-fixture started"),Action::Broadcast("mod:start".into())]);
    assert_eq!(p.join(player()).unwrap().actions,[message("mod:join:1:Player1"),message("mod:join:2:example")]);
    assert_eq!(p.command(player(),"mod_echo",&["one".into()]).unwrap().actions,
        [reply("mod_echo:Player1:one:"),log("command fixture ran")]);
    assert!(!p.command(player(),"mod_admin",&[]).unwrap().success);
    assert_eq!(p.command(console(),"mod_admin",&[]).unwrap().actions,[reply("operator-only")]);
    assert!(p.tick(1).unwrap().actions.is_empty());
    assert_eq!(p.tick(2).unwrap().actions,[Action::Broadcast("mod:periodic".into())]);
    assert!(p.tick(3).unwrap().actions.is_empty());
    assert_eq!(p.tick(4).unwrap().actions,[Action::Broadcast("mod:periodic".into())]);
    let chat = p.chat(player(),"text").unwrap();
    assert!(chat.cancelled);
    assert_eq!(chat.actions,[Action::Broadcast("chat:first:Player1:text".into()),Action::Broadcast("chat:second:example:text".into())]);
    assert_eq!(p.stop().unwrap().actions,[Action::Broadcast("mod:stop".into())]);
}

#[test]
#[ignore = "Gradle probes"]
fn preflight_links_calls_without_initialization() {
    assert_eq!(check(Kind::Bukkit,&jar("bukkit")).unwrap().name,"jarwelcome");
    assert_eq!(check(Kind::Fabric,&jar("fabric")).unwrap().name,"tunnels");
    assert!(check(Kind::Bukkit,&jar("blocked")).unwrap_err().contains("currentTimeMillis"));
    // У рекурсивного onEnable правильные ссылки. Проверка не должна его вызывать.
    assert!(check(Kind::Bukkit,&jar("cycle")).is_ok());
}

#[test]
#[ignore = "Gradle probes"]
fn refusals_are_explicit_and_unbounded_code_is_stopped() {
    for (name,kind,reason) in [
        ("fabric",Kind::Bukkit,"mods/"), ("bukkit",Kind::Fabric,"plugins/"),
        ("blocked",Kind::Bukkit,"currentTimeMillis"), ("cycle",Kind::Bukkit,"глубина"),
        ("mixin",Kind::Fabric,"mixins"),
    ] {
        let error = Plugin::load(kind,&jar(name),0,0).err().unwrap();
        assert!(error.contains(reason),"{name} returned {error}");
    }
    let (mut p,_) = Plugin::load(Kind::Bukkit,&jar("spin"),0,0).unwrap();
    let error = p.command(console(),"jarspin",&[]).unwrap_err();
    assert!(error.contains("лимит операций"),"{error}");
}
