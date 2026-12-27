// Проверки хозяина плагинов на настоящих компонентах.
//
// Компоненты — примеры из plugins-examples/ (собираются отдельно:
// `cd plugins-examples && cargo build --release --target wasm32-wasip2`).
// Нет собранного — ошибка: нельзя принять пропуск за успешную загрузку.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use super::api::mcsa::api::types as wit;
use super::host::Host;
use super::{ChatOutcome, PlayerView, Verdict};
use crate::players::{Member, Position};
use crate::shared::Shared;
use crate::world::World;

fn example_file(name: &str) -> Option<PathBuf> {
    let file = Path::new(env!("CARGO_MANIFEST_DIR")).join("plugins-examples/target/wasm32-wasip2/release").join(format!("{}.wasm", name.replace('-', "_")));

    assert!(file.is_file(), "нет {} (соберите plugins-examples под wasm32-wasip2)", file.display());
    Some(file)
}

#[test]
fn race_menu_requires_one_trusted_owner_and_preserves_choice_across_reload() {
    use super::race_menu::Request;
    let root = server_root("client-races");
    for (folder, name) in [("plugins", "ordinary"), ("modules", "first"), ("modules", "second")] {
        assert!(install(&root, folder, "race-demo", name, ""));
    }
    let mut host = Host::new(shared(), root).unwrap();
    let uuid = crate::network::login::format_uuid(&[1; 16]);
    let choose = ("coast".to_string(), "pilot".to_string());
    assert!(host.load("ordinary").unwrap_err().contains("доверенному"));
    host.load("first").unwrap();
    assert!(host.load("second").unwrap_err().contains("другой модуль"));
    let first = host.client_races(uuid.clone(), "Alice".into(), Request::Open).unwrap();
    assert_eq!(first.offered.len(), 2);
    assert!(first.offered.contains_key(&choose));
    host.unload("first").unwrap();
    assert_eq!(first.owner.strong_count(), 0);
    host.load("first").unwrap();
    let stale = Request::Select(first.owner, choose.clone());
    assert!(host.client_races(uuid.clone(), "Alice".into(), stale).is_none());
    let current = host.client_races(uuid.clone(), "Alice".into(), Request::Open).unwrap();
    assert_eq!(current.offered.len(), 2);
    let selected = Request::Select(current.owner, choose);
    let result = host.client_races(uuid.clone(), "Alice".into(), selected).unwrap();
    assert!(result.offered.is_empty());
    let confirmed: serde_json::Value = serde_json::from_str(&result.json).unwrap();
    assert_eq!(confirmed["profile"]["race"], "pilot");
    assert_eq!(confirmed["open"], false);
    host.unload("first").unwrap();
    host.load("first").unwrap();
    let saved = host.client_races(uuid, "Alice".into(), Request::Open).unwrap();
    assert!(saved.offered.is_empty());
    let restored: serde_json::Value = serde_json::from_str(&saved.json).unwrap();
    assert_eq!(restored["profile"], confirmed["profile"]);
    let other = crate::network::login::format_uuid(&[2; 16]);
    assert_eq!(host.client_races(other, "Bob".into(), Request::Open).unwrap().offered.len(), 2);
}

/// Своя папка на каждый вызов: параллельные проверки не удаляют чужие ops.
fn server_root(label: &str) -> PathBuf {
    static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let next = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("tmp/test-plugins").join(format!("{label}-{}-{next}", std::process::id()));

    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    root
}

/// Кладёт пример в `<root>/<dir>/<name>/`.
fn install(root: &Path, dir: &str, example: &str, name: &str, extra: &str) -> bool {
    let Some(file) = example_file(example) else { return false };
    let folder = root.join(dir).join(name);

    std::fs::create_dir_all(&folder).unwrap();
    std::fs::copy(file, folder.join(format!("{name}.wasm"))).unwrap();
    std::fs::write(folder.join("plugin.toml"), format!("name = \"{name}\"\nversion = \"0.1.0\"\napi = \"0.1\"\n{extra}")).unwrap();
    true
}

fn shared() -> Arc<Shared> {
    let ops = server_root("ops").join("ops.json");
    let shared = Shared::new(World::in_memory(), World::in_memory(), PathBuf::new(), PathBuf::new(), Default::default(), crate::ops::Ops::open(&ops), crate::skins::Settings::default());

    shared.players.lock().unwrap().join(
        Member {
            uuid: [1; 16],
            name: "Первый".to_string(),
            game_mode: 1,
            entity_id: 1,
            skin: None,
            skin_parts: 0x7F,
            main_hand: 1,
            held: None,
            position: Position { x: 0.0, y: 70.0, z: 0.0, yaw: 0.0, pitch: 0.0, on_ground: true },
            dimension: Default::default(),
            sneaking: false,
            swings: 0,
            shoved: ((0.0, 0.0, 0.0), 0),
            unsettled: 0,
        },
        1,
    );

    Arc::new(shared)
}

fn view() -> PlayerView {
    PlayerView { uuid: [1; 16], name: "Первый".to_string(), game_mode: 1, dimension: Default::default(), x: 0.0, y: 70.0, z: 0.0, yaw: 0.0, pitch: 0.0 }
}

fn console() -> wit::Sender {
    wit::Sender { kind: wit::SenderKind::Console, uuid: None, name: "Console".to_string() }
}

#[test]
fn load_run_command_and_unload() {
    let root = server_root("hello");

    if !install(&root, "plugins", "hello", "hello", "") {
        return;
    }

    let mut host = Host::new(shared(), root).unwrap();

    assert!(host.load("hello").unwrap().starts_with("hello 0.1.0"));
    assert!(host.load("hello").is_err(), "второй раз загрузить нельзя");
    assert_eq!(host.command_level("hello"), Some(0));

    let (success, message) = host.run_command(console(), "hello", &["Аня".to_string()]).unwrap();

    assert!(success);
    assert_eq!(message, "Привет, Аня!");

    // Без аргумента — имя вызвавшего.
    assert_eq!(host.run_command(console(), "hello", &[]).unwrap().1, "Привет, Console!");

    host.player_join(&view());
    assert_eq!(host.damage(&view(), "CUSTOM", 4.0), Some(4.0));
    assert_eq!(host.damage(&view(), "FALL", 5.0), Some(5.0));
    let mut destination = view();destination.x += 1.0;
    assert_eq!(host.player_move(&view(), &destination, true).unwrap().x, destination.x);
    assert_eq!(host.respawn(&view(), &destination, false, false).x, destination.x);
    assert_eq!(host.interact(&view(), 3, 0, None, 6), 0);
    host.death(&view(), false);

    assert_eq!(host.unload("hello").unwrap(), "hello выгружен");
    assert!(host.command_level("hello").is_none());
    assert!(host.run_command(console(), "hello", &[]).is_none());
    // После выгрузки загружается снова — имя команды освободилось.
    assert!(host.load("hello").is_ok());
}

#[test]
fn chat_can_be_cancelled_and_changed() {
    let root = server_root("chat");

    if !install(&root, "plugins", "chat-filter", "chat-filter", "") {
        return;
    }

    let mut host = Host::new(shared(), root).unwrap();

    host.load("chat-filter").unwrap();

    assert_eq!(host.chat(&view(), "привет всем"), ChatOutcome::Pass);
    assert_eq!(host.chat(&view(), "это СПАМ"), ChatOutcome::Cancel);
    assert_eq!(host.chat(&view(), "ПРИВЕТ ВСЕМ"), ChatOutcome::Replace("привет всем".to_string()));
    assert_eq!(host.loaded.len(), 1, "плагин остался на месте");
}

#[test]
fn plugins_cannot_shadow_current_gameplay_and_admin_commands() {
    use super::api::mcsa::api::command::{CommandSpec, Host as _};

    let root = server_root("reserved");
    assert!(install(&root, "plugins", "hello", "hello", ""));
    let mut host = Host::new(shared(), root).unwrap();
    host.load("hello").unwrap();

    let ctx = host.loaded[0].store.data_mut();
    for name in ["advancement", "place", "loot", "ride", "tnt", "bossbar", "schedule", "datapack", "return", "teammsg"]
        .into_iter().chain(crate::commands_admin::NAMES.iter().copied())
    {
        let result = ctx.register(CommandSpec { name: name.to_uppercase(), description: String::new(), usage: String::new(), level: 0, permission: None });
        assert!(result.unwrap_err().contains("принадлежит ядру"), "{name}");
    }
    assert_eq!(ctx.commands.len(), 1);
    assert_eq!(host.run_command(console(), "hello", &[]).unwrap().1, "Привет, Console!");
}

#[test]
fn repeated_chat_calls_preserve_results_and_release_guest_returns() {
    let root = server_root("repeated-chat");

    if !install(&root, "plugins", "chat-filter", "chat-filter", "") {
        return;
    }

    let mut host = Host::new(shared(), root).unwrap();

    host.load("chat-filter").unwrap();
    let calls = host.loaded[0].stats.calls;
    let who = view();

    // Разные ветви ABI: пустой ответ, вызов хозяина из WASM и строка из
    // памяти гостя. Повтор проверяет также освобождение результата (post-return).
    for _ in 0..1000 {
        assert_eq!(host.chat(&who, "привет всем"), ChatOutcome::Pass);
        assert_eq!(host.chat(&who, "это СПАМ"), ChatOutcome::Cancel);
        assert_eq!(host.chat(&who, "ПРИВЕТ ВСЕМ"), ChatOutcome::Replace("привет всем".to_string()));
    }

    assert!(host.is_loaded("chat-filter"));
    assert_eq!(host.loaded[0].stats.calls - calls, 3000);
    host.unload("chat-filter").unwrap();
    host.load("chat-filter").unwrap();
    assert_eq!(host.chat(&who, "ПРИВЕТ ВСЕМ"), ChatOutcome::Replace("привет всем".to_string()));
}

#[test]
fn spawn_is_protected_with_the_radius_from_config() {
    let root = server_root("spawn");

    if !install(&root, "plugins", "protect-spawn", "protect-spawn", "") {
        return;
    }

    let shared = shared();
    let (sx, _, sz) = shared.world_in(crate::dimension::Dimension::Overworld).lock().unwrap().spawn_position();
    let mut host = Host::new(Arc::clone(&shared), root.clone()).unwrap();

    host.load("protect-spawn").unwrap();

    // Конфиг создан из текста по умолчанию.
    assert!(std::fs::read_to_string(root.join("plugins/protect-spawn/config.toml")).unwrap().contains("radius = 16"));

    let at = |dx: i32| wit::BlockPos { dimension: wit::Dimension::Overworld, x: sx as i32 + dx, y: 64, z: sz as i32 };

    assert_eq!(host.block_break(&view(), &at(3), "minecraft:stone"), Verdict::Deny);
    assert_eq!(host.block_place(&view(), &at(3), "minecraft:stone"), Verdict::Deny);
    assert_eq!(host.block_break(&view(), &at(40), "minecraft:stone"), Verdict::Allow);

    // Другой радиус — после перезагрузки.
    std::fs::write(root.join("plugins/protect-spawn/config.toml"), "radius = 50\n").unwrap();
    host.reload("protect-spawn").unwrap();
    assert_eq!(host.block_break(&view(), &at(40), "minecraft:stone"), Verdict::Deny);
}

#[test]
fn a_misbehaving_plugin_is_unloaded_and_the_host_goes_on() {
    let root = server_root("bad");

    if !install(&root, "plugins", "misbehave", "misbehave", "") || !install(&root, "plugins", "chat-filter", "chat-filter", "") {
        return;
    }

    let mut host = Host::new(shared(), root).unwrap();

    host.load("chat-filter").unwrap();

    for (word, why) in [("loop", "бесконечный цикл"), ("panic", "паника"), ("memory", "память")] {
        host.load("misbehave").unwrap();

        let started = std::time::Instant::now();

        // Хозяин отвечает, не падая и не зависая; плохой плагин выгружен.
        assert_eq!(host.chat(&view(), word), ChatOutcome::Pass, "{why}");
        assert!(!host.is_loaded("misbehave"), "{why}: плагин должен быть выгружен");
        assert!(started.elapsed().as_secs() < 5, "{why}: слишком долго — {:?}", started.elapsed());
        assert!(host.is_loaded("chat-filter"), "{why}: честный плагин не задет");
    }

    // Долгая, но честная работа в лимит укладывается.
    host.load("misbehave").unwrap();
    assert_eq!(host.chat(&view(), "slow"), ChatOutcome::Pass);
    assert!(host.is_loaded("misbehave"));
}

#[test]
fn sandbox_refuses_privileged_plugins_but_modules_get_them() {
    let root = server_root("sandbox");

    if !install(&root, "plugins", "modinfo", "modinfo", "") || !install(&root, "modules", "modinfo", "modinfo", "") {
        return;
    }

    // Один и тот же компонент: в plugins/ — отказ, в modules/ — работает.
    // `find_folder` ищет сперва модули, поэтому plugins/ убираем на время.
    let plugins_copy = root.join("plugins/modinfo");
    let hidden = root.join("hidden-modinfo");

    std::fs::rename(&plugins_copy, &hidden).unwrap();

    let mut host = Host::new(shared(), root.clone()).unwrap();
    let loaded = host.load("modinfo").unwrap();

    assert!(loaded.contains("(модуль)"));

    let (_, message) = host.run_command(console(), "modinfo", &[]).unwrap();

    assert_eq!(message, "Загружено: modinfo");
    host.unload("modinfo").unwrap();

    // Теперь — только в plugins/.
    std::fs::remove_dir_all(root.join("modules/modinfo")).unwrap();
    std::fs::rename(&hidden, &plugins_copy).unwrap();

    let error = host.load("modinfo").unwrap_err();

    assert!(error.contains("privileged") || error.contains("не запустился"), "{error}");
    assert!(!host.is_loaded("modinfo"));
}

#[test]
fn dependencies_load_first_and_block_unload() {
    let root = server_root("deps");

    if !install(&root, "plugins", "hello", "base", "") || !install(&root, "plugins", "chat-filter", "child", "dependencies = [\"base\"]\n") {
        return;
    }

    let mut host = Host::new(shared(), root).unwrap();

    assert!(host.load("child").unwrap_err().contains("нужен плагин base"));

    let report = host.load_all();

    assert!(report.iter().all(Result::is_ok), "{report:?}");
    assert_eq!(host.loaded.iter().map(|plugin| plugin.manifest.name.as_str()).collect::<Vec<_>>(), ["base", "child"]);
    assert!(host.unload("base").unwrap_err().contains("child"));

    // Перезагрузка основы тянет за собой зависящего.
    assert!(host.reload("base").unwrap().contains("child"));
    assert!(host.is_loaded("base") && host.is_loaded("child"));

    host.unload("child").unwrap();
    host.unload("base").unwrap();
    assert!(host.is_empty());
}

#[test]
fn reload_preserves_commands_when_wasm_is_corrupt_or_missing() {
    let root = server_root("reload-corrupt");
    if !install(&root, "plugins", "hello", "hello", "") { return; }
    let folder = root.join("plugins/hello");
    let mut host = Host::new(shared(), root).unwrap();
    host.load("hello").unwrap();

    std::fs::write(folder.join("hello.wasm"), b"broken").unwrap();
    assert!(host.reload("hello").unwrap_err().contains("не wasm-компонент"));
    assert_eq!(host.run_command(console(), "hello", &[]).unwrap().1, "Привет, Console!");
    std::fs::remove_file(folder.join("plugin.toml")).unwrap();
    assert!(host.reload("hello").unwrap_err().contains("нет папки компонента WASM"));
    assert_eq!(host.command_level("hello"), Some(0));
}

#[test]
fn reload_preserves_commands_when_component_lacks_required_exports() {
    let root = server_root("reload-no-exports");
    if !install(&root, "plugins", "hello", "hello", "") { return; }
    let wasm = root.join("plugins/hello/hello.wasm");
    let mut host = Host::new(shared(), root).unwrap();
    host.load("hello").unwrap();

    // Корректный пустой компонент (component) без обязательных интерфейсов MCSA.
    std::fs::write(wasm, b"\0asm\x0d\0\x01\0").unwrap();
    let error = host.reload("hello").unwrap_err();
    assert!(error.contains("hello: не запустился"), "{error}");
    assert_eq!(host.command_level("hello"), Some(0));
    assert_eq!(host.run_command(console(), "hello", &[]).unwrap().1, "Привет, Console!");
}

#[test]
fn reload_all_preflights_every_component_and_restarts_each_once() {
    let root = server_root("reload-all-wasm");
    if !install(&root, "plugins", "hello", "base", "")
        || !install(&root, "plugins", "chat-filter", "child", "dependencies = [\"base\"]\n") { return; }
    let folder = root.join("plugins/child");
    let mut host = Host::new(shared(), root).unwrap();
    assert!(host.reload_all_wasm().unwrap().is_empty());
    host.load("base").unwrap();
    host.load("child").unwrap();
    let manifest = folder.join("plugin.toml");
    let old = std::fs::read_to_string(&manifest).unwrap();
    std::fs::write(&manifest, old.replace("\"base\"", "\"missing\"")).unwrap();
    assert!(host.reload_all_wasm().unwrap_err().contains("missing"));
    assert!(host.is_loaded("child"));
    assert_eq!(host.run_command(console(), "hello", &[]).unwrap().1, "Привет, Console!");
    std::fs::write(&manifest, old).unwrap();
    let loaded = host.reload_all_wasm().unwrap();
    assert_eq!(loaded.len(), 2);
    assert!(loaded[0].starts_with("base ") && loaded[1].starts_with("child "), "{loaded:?}");
}

#[test]
fn reload_preserves_commands_on_menu_conflict() {
    let root = server_root("reload-menu");
    assert!(install(&root, "modules", "race-demo", "first", ""));
    assert!(install(&root, "modules", "hello", "second", ""));
    let mut host = Host::new(shared(), root.clone()).unwrap();
    host.load("first").unwrap();
    host.load("second").unwrap();
    assert!(install(&root, "modules", "race-demo", "second", ""));
    assert!(host.reload("second").unwrap_err().contains("другой модуль"));
    assert!(host.reload_all_wasm().unwrap_err().contains("другой модуль"));
    assert_eq!(host.run_command(console(), "hello", &[]).unwrap().1, "Привет, Console!");
    assert!(install(&root, "modules", "hello", "first", ""));
    assert_eq!(host.reload_all_wasm().unwrap().len(), 2);
}

#[cfg(unix)]
#[test]
fn reload_continues_after_start_failure_but_skips_missing_dependencies() {
    let root = server_root("reload-partial");
    assert!(install(&root, "modules", "race-demo", "first", ""));
    assert!(install(&root, "modules", "chat-filter", "second", ""));
    assert!(install(&root, "plugins", "chat-filter", "child", "dependencies = [\"second\"]\n"));
    assert!(install(&root, "plugins", "hello", "independent", ""));
    let mut server = shared();
    let config = root.join("test.properties");
    std::fs::write(&config, "plugin-folders-full=module/second:assets\n").unwrap();
    Arc::get_mut(&mut server).unwrap().settings = crate::config::mcsheriffanya::Settings::load(&config);
    let assets = root.join("assets");
    std::fs::create_dir(&assets).unwrap();
    let mut host = Host::new(server, root.clone()).unwrap();
    for name in ["first", "second", "child", "independent"] { host.load(name).unwrap(); }
    // Компонент исправен, но при запуске больше нельзя открыть разрешённую папку.
    std::fs::remove_dir(&assets).unwrap();
    let error = host.reload_all_wasm().unwrap_err();
    assert!(error.contains("не запущен second") && error.contains("child пропущен"), "{error}");
    assert!(host.is_loaded("first") && !host.is_loaded("second") && !host.is_loaded("child"));
    assert_eq!(host.run_command(console(), "hello", &[]).unwrap().1, "Привет, Console!");
}

#[test]
fn reload_checks_dependents_before_disabling_the_base() {
    let root = server_root("reload-child");
    if !install(&root, "plugins", "hello", "base", "")
        || !install(&root, "plugins", "chat-filter", "child", "dependencies = [\"base\"]\n") { return; }
    let child = root.join("plugins/child/child.wasm");
    let mut host = Host::new(shared(), root).unwrap();
    host.load("base").unwrap();
    host.load("child").unwrap();
    let original = std::fs::read(&child).unwrap();
    std::fs::write(&child, b"broken").unwrap();
    assert!(host.reload("base").unwrap_err().contains("на child"));
    assert!(host.is_loaded("child"));
    assert_eq!(host.run_command(console(), "hello", &[]).unwrap().1, "Привет, Console!");
    std::fs::write(child, original).unwrap();
    assert!(host.reload("base").unwrap().contains("child"));
    assert_eq!(host.command_level("hello"), Some(0));
}

#[test]
fn repeating_tasks_run_on_their_ticks() {
    let root = server_root("tasks");

    if !install(&root, "plugins", "hello", "hello", "") {
        return;
    }

    let mut host = Host::new(shared(), root).unwrap();

    host.load("hello").unwrap();

    // `hello` просит повтор раз в 1200 тактов после включения. Общий
    // счётчик уже могли продвинуть другие параллельные проверки.
    assert_eq!(host.loaded[0].store.data().tasks.len(), 1);
    let enabled_at = host.loaded[0].store.data().tick;
    host.tick(enabled_at + 10);
    assert_eq!(host.loaded[0].store.data().tasks[0].due, enabled_at + 1200);
    host.tick(enabled_at + 1200);
    assert_eq!(host.loaded[0].store.data().tasks[0].due, enabled_at + 2400);
    assert!(host.is_loaded("hello"));
}

#[test]
fn quit_and_player_command_events_reach_plugins() {
    let root = server_root("events");

    if !install(&root, "plugins", "hello", "hello", "") {
        return;
    }

    let mut host = Host::new(shared(), root).unwrap();

    host.load("hello").unwrap();
    host.player_quit(&view());
    assert_eq!(host.player_command(&view(), "gamemode creative"), Verdict::Allow);
}

#[test]
fn plugman_and_plugin_commands_go_through_the_command_runner() {
    // У настоящей очереди плагинов флаги ACTIVE и STOPPING общие для
    // процесса. Загрузка hello посреди соседнего теста меняла цели мобов
    // и выключала параллельный расчёт между двумя сравниваемыми тактами.
    const CHILD: &str = "MCSA_PLUGMAN_TEST_CHILD";
    const TEST: &str = "plugins::tests::plugman_and_plugin_commands_go_through_the_command_runner";
    const DONE: &str = "MCSA_PLUGMAN_TEST_COMPLETED";
    if std::env::var(CHILD).as_deref() != Ok(TEST) {
        let output = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", TEST, "--nocapture"])
            .env(CHILD, TEST)
            .output().unwrap();
        let stdout = String::from_utf8_lossy(&output.stdout);
        assert!(output.status.success() && stdout.contains(DONE),
            "{stdout}\n{}", String::from_utf8_lossy(&output.stderr));
        return;
    }

    let root = server_root("plugman");

    if !install(&root, "plugins", "hello", "hello", "") {
        return;
    }

    let shared = shared();

    super::enabled::start_in(Arc::clone(&shared), root);
    assert!(super::active());

    let run = |text: &str| crate::commands::run(text, &crate::commands::Source::Console, &shared).reply;

    assert!(run("plugman list").contains("hello 0.1.0"));
    assert_eq!(run("hello Аня"), "Привет, Аня!");
    assert!(run("plugman info hello").contains("/hello"));
    assert!(run("plugman unload hello").contains("выгружен"));
    assert!(run("plugman unload hello").contains("не загружен"));
    assert!(!super::active());
    assert!(run("plugman load hello").contains("Загружен hello"));
    assert!(run("plugman reload hello").contains("перезагружено"));
    assert!(run("plugman load nope").contains("нет такого плагина"));
    assert!(run("plugman bogus").contains("/plugman list"));

    // Игрок без прав ни плагины не трогает, ни команду плагина с уровнем выше не вызовет.
    let player = crate::commands::Source::Player { uuid: [1; 16], name: "Первый".to_string() };

    assert_eq!(crate::commands::run("plugman list", &player, &shared).reply, "На это у тебя нет прав");

    // Игрок — оператор: /plugman доступен.
    shared.ops.lock().unwrap().give(&[1; 16], "Первый", crate::ops::HIGHEST_LEVEL);
    assert!(crate::commands::run("plugman list", &player, &shared).reply.contains("hello"));

    // Регистрация после enable должна обновить дерево у уже вошедших игроков.
    let manager = super::plugman::Manager::Player([1; 16]);
    let register = |host: &mut Host| {
        use super::api::mcsa::api::command::{CommandSpec, Host as _};
        host.loaded[0].store.data_mut().register(CommandSpec {
            name: "late".into(), description: String::new(), usage: String::new(), level: 4, permission: None,
        })
    };
    let before = super::command_generation();
    super::enabled::with_host_always(manager, register).unwrap().unwrap().unwrap();
    let after = super::command_generation();
    assert_ne!(before, after);
    assert!(super::command_names(&shared, &[1;16]).iter().any(|name| name == "late"));
    assert!(super::enabled::with_host_always(manager, register).unwrap().unwrap().is_err());
    assert_eq!(super::command_generation(), after);

    // Запрос уже прошёл начальную проверку, но к моменту выполнения
    // полномочия отозваны. Обработчик на потоке плагинов не должен вызываться.
    assert!(manager.allowed(&shared));
    shared.ops.lock().unwrap().take_away(None, "Первый");
    let result = super::enabled::with_host_always(manager, |_| true);
    assert!(matches!(result, Some(Err(message)) if message.contains("нет прав")));
    assert!(!super::command_names(&shared, &[1;16]).iter().any(|name| name == "late"));
    assert_eq!(super::tab_complete(&shared, &[1;16], "late "), Some(Vec::new()));
    assert_eq!(crate::commands::run("late", &player, &shared).result, None);

    super::shutdown();
    assert!(!super::active());
    println!("{DONE}");
}

/// Замер только хозяина: ни сеть, ни такт, ни сервер не запускаются.
#[test]
#[ignore = "ручной замер: --ignored --nocapture --test-threads=1"]
fn benchmark_host() {
    fn rss() -> u64 {
        std::fs::read_to_string("/proc/self/status").unwrap().lines()
            .find_map(|line| line.strip_prefix("VmRSS:").map(|value| value.split_whitespace().next().unwrap().parse().unwrap())).unwrap()
    }
    let root = server_root("benchmark");
    assert!(install(&root, "plugins", "chat-filter", "chat-filter", ""));
    let shared = shared();
    let base_rss = rss();
    let start = std::time::Instant::now();
    let mut host = Host::new(shared, root).unwrap();
    let engine_ms = start.elapsed().as_secs_f64() * 1000.0;
    let empty_rss = rss();
    let start = std::time::Instant::now();
    host.load("chat-filter").unwrap();
    let load_ms = start.elapsed().as_secs_f64() * 1000.0;
    let loaded_rss = rss();
    let who = view();
    for _ in 0..1000 {
        assert_eq!(host.chat(&who, "привет всем"), ChatOutcome::Pass);
    }
    let start = std::time::Instant::now();
    for _ in 0..100_000 {
        assert_eq!(std::hint::black_box(host.chat(&who, std::hint::black_box("привет всем"))), ChatOutcome::Pass);
    }
    let hot_ms = start.elapsed().as_secs_f64() * 1000.0;
    assert!(host.is_loaded("chat-filter"));
    println!("BENCH base_rss_kib={base_rss} empty_rss_kib={empty_rss} loaded_rss_kib={loaded_rss} engine_ms={engine_ms:.3} load_ms={load_ms:.3} hot_100k_ms={hot_ms:.3}");
}

fn java_info(shared: &Shared) {
    shared.players.lock().unwrap().ui.info.insert([1;16], crate::presentation::Info {ping:42,health:17.0,max_health:24.0,food:18,level:3,exp:0.5,..Default::default()});
}

#[test]
fn custom_tablist_loads_defaults_yields_core_and_cleans_up() {
    let root = server_root("custom-tablist");
    assert!(install(&root, "plugins", "custom-tablist", "custom-tablist", ""));
    let shared = shared();
    java_info(&shared);
    let mut host = Host::new(Arc::clone(&shared), root.clone()).unwrap();
    host.load("custom-tablist").unwrap();
    let first_tick=host.loaded[0].store.data().tick+1;host.tick(first_tick);
    assert_eq!(host.command_level("tablist"), Some(2));
    assert_eq!(std::fs::read_to_string(root.join("plugins/custom-tablist/data/config.yml")).unwrap(), include_str!("../../plugins-examples/custom-tablist/config.yml"));
    {
        let mut players = shared.players.lock().unwrap();
        assert_eq!(players.ui.headers.get(&[1;16]).map(|tab| tab.owner.as_str()), Some("custom-tablist"));
        let owned = &players.ui.owned[&("custom-tablist".into(), [1;16])];
        assert_eq!(owned.teams.len(),1);
        assert_eq!(owned.objectives.len(),1);
        let packets = players.take_orders(&[1;16]);
        assert!(packets.iter().any(|o|matches!(o, crate::players::Order::Packet(p) if p[0]==0x7a)));
        assert!(packets.iter().any(|o|matches!(o, crate::players::Order::Packet(p) if p[0]==0x46)));
    }
    crate::presentation::tick_footer(&shared);
    assert!(shared.players.lock().unwrap().take_orders(&[1;16]).is_empty());
    let base_tick = host.loaded[0].store.data().tick;
    host.tick(base_tick + 19);
    assert!(shared.players.lock().unwrap().take_orders(&[1;16]).is_empty());
    host.tick(base_tick + 20);
    assert!(shared.players.lock().unwrap().take_orders(&[1;16]).iter().any(|o|matches!(o, crate::players::Order::Packet(p) if p[0]==0x7a)));
    host.unload("custom-tablist").unwrap();
    {
        let mut players=shared.players.lock().unwrap();
        assert!(players.ui.headers.is_empty());assert!(players.ui.owned.is_empty());assert!(players.ui.list_names.is_empty());assert!(players.ui.slots.is_empty());
        players.take_orders(&[1;16]);
    }
    crate::presentation::tick_footer(&shared);
    assert!(shared.players.lock().unwrap().take_orders(&[1;16]).iter().any(|o|matches!(o, crate::players::Order::Packet(p) if p[0]==0x7a)));
}

#[test]
fn custom_tablist_reload_commands_chat_and_all_hud_features() {
    let root=server_root("custom-all");
    assert!(install(&root,"plugins","custom-tablist","custom-tablist",""));
    let folder=root.join("plugins/custom-tablist/data");std::fs::create_dir_all(&folder).unwrap();
    let config="bossbar:\n  enabled: true\n  format: '<red>%tps% TPS'\n  progress: 0.25\n  color: BLUE\n  style: SEGMENTED_10\nactionbar:\n  enabled: true\n  lines: ['first', 'second']\n  update-interval: 10\nscoreboard:\n  enabled: true\n  title: '<bold>Статистика'\n  lines: ['%online%', '%mspt%', '%unknown%']\n";
    std::fs::write(folder.join("config.yml"),config).unwrap();
    let shared=shared();java_info(&shared);
    // Проверяем команды и HUD, а не срок 200 мс: чужая сборка может снять
    // поток с ядра даже во время enable. Лимиты топлива и памяти прежние.
    let mut host=Host::new(Arc::clone(&shared),root).unwrap().with_test_call_epochs(1000);
    host.load("custom-tablist").unwrap();
    let first_tick=host.loaded[0].store.data().tick+1;host.tick(first_tick);
    {
        let mut players=shared.players.lock().unwrap();
        let owned=&players.ui.owned[&("custom-tablist".into(),[1;16])];
        assert_eq!(owned.bars.len(),1);assert_eq!(owned.objectives.len(),2);
        let bar=owned.bars.values().next().unwrap();assert_eq!((bar.color,bar.style,bar.value),(1,2,250000));
        assert_eq!(players.ui.slots.len(),2);
        assert!(players.take_orders(&[1;16]).iter().any(|o|matches!(o, crate::players::Order::Packet(p) if p[0]==0x57)));
    }
    assert_eq!(host.chat(&view(),"<red>hello %player%"),ChatOutcome::Cancel);
    assert!(shared.chat.lock().unwrap().since(0).iter().any(|line| line.contains("Первый: <red>hello %player%")));
    assert!(host.run_command(console(),"cprefix",&["Первый".into(),"<gold>[Admin]".into()]).unwrap().0);
    assert!(std::fs::read_to_string(folder.join("config.yml")).unwrap().contains("[Admin]"));
    let result=host.run_command(console(),"tablist",&["toggle".into(),"all".into(),"off".into()]).unwrap();
    assert!(result.0, "{}", result.1);
    assert!(shared.players.lock().unwrap().ui.owned.is_empty());
    assert_eq!(host.chat(&view(),"hello"),ChatOutcome::Pass);
    std::fs::write(folder.join("config.yml"),"bad: [").unwrap();
    assert!(!host.run_command(console(),"tablist",&["reload".into()]).unwrap().0);
    assert!(host.is_loaded("custom-tablist"));
}

#[test]
fn presentation_api_validates_ownership_and_bedrock_is_not_sent_java_packets() {
    use super::api::mcsa::api::presentation::{Host as _, TabComponent};
    let root=server_root("ui-api");assert!(install(&root,"plugins","hello","hello",""));
    let shared=shared();let mut host=Host::new(Arc::clone(&shared),root).unwrap();host.load("hello").unwrap();
    let uuid=crate::network::login::format_uuid(&[1;16]);
    let ctx=host.loaded[0].store.data_mut();
    assert!(!ctx.set_tab_header_footer(uuid.clone(),"\"head\"".into(),"\"foot\"".into()));
    java_info(&shared);
    assert!(!ctx.set_tab_header_footer(uuid.clone(),"not JSON".into(),"\"foot\"".into()));
    assert!(!ctx.set_action_bar("bad uuid".into(),"\"text\"".into()));
    assert!(!ctx.set_action_bar(uuid.clone(),r#"{"text":"a","extra":"bad"}"#.into()));
    assert!(ctx.set_tab_header_footer(uuid.clone(),"\"head\"".into(),"\"foot\"".into()));
    assert!(ctx.set_display_name(uuid.clone(), "\"display\"".into()));
    assert!(ctx.set_player_list_name(uuid.clone(), "\"list\"".into()));
    ctx.name="other".into();
    assert_eq!(ctx.get_tab_component(uuid.clone(),TabComponent::Header).as_deref(),Some("\"head\""));
    assert_eq!(ctx.get_tab_component(uuid.clone(),TabComponent::Footer).as_deref(),Some("\"foot\""));
    assert_eq!(ctx.get_tab_component(uuid.clone(),TabComponent::ListName).as_deref(),Some("\"list\""));
    assert!(!ctx.reset_tab_header_footer(uuid.clone()));
    assert!(ctx.set_display_name(uuid.clone(), "null".into()));
    assert!(ctx.set_player_list_name(uuid.clone(), "null".into()));
    assert_eq!(ctx.get_player_info(uuid.clone()).unwrap().display_name, "\"display\"");
    assert_eq!(shared.players.lock().unwrap().ui.list_names[&[1;16]].1, serde_json::json!("list"));
    assert!(ctx.set_tab_header_footer(uuid.clone(),"\"other\"".into(),"\"foot\"".into()));
    ctx.name="hello".into();
    assert!(!ctx.set_display_name(uuid.clone(), "{}".into()));
    assert!(!ctx.set_player_list_name(uuid.clone(), "{}".into()));
    assert!(ctx.set_display_name(uuid.clone(), "null".into()));
    assert!(ctx.set_player_list_name(uuid.clone(), "null".into()));
    assert_eq!(ctx.get_player_info(uuid.clone()).unwrap().display_name, "\"Первый\"");
    assert!(!shared.players.lock().unwrap().ui.list_names.contains_key(&[1;16]));
    assert!(ctx.reset_player(uuid.clone()));
    assert_eq!(shared.players.lock().unwrap().ui.headers.get(&[1;16]).map(|tab| tab.owner.as_str()),Some("other"));
    let info=ctx.get_player_info(uuid.clone()).unwrap();assert_eq!((info.ping,info.health,info.max_health),(42,17.0,24.0));assert_eq!(info.world,"world");
    assert_eq!(ctx.get_server_info().online,1);
    shared.players.lock().unwrap().leave(&[1;16]);
    assert!(shared.players.lock().unwrap().ui.headers.is_empty());
    assert!(ctx.get_tab_component(uuid.clone(),TabComponent::Header).is_none());
    assert!(ctx.get_tab_component(uuid.clone(),TabComponent::Footer).is_none());
    assert!(ctx.get_tab_component(uuid.clone(),TabComponent::ListName).is_none());
    assert!(ctx.get_player_info(uuid).is_none());
}

#[test]
fn presentation_resource_updates_removal_and_crash_cleanup() {
    use super::api::mcsa::api::presentation::{self as ui, Host as _};
    let root=server_root("ui-resources");assert!(install(&root,"plugins","misbehave","misbehave",""));
    let shared=shared();java_info(&shared);
    let mut host=Host::new(Arc::clone(&shared),root).unwrap();host.load("misbehave").unwrap();
    let uuid=crate::network::login::format_uuid(&[1;16]);
    let ctx=host.loaded[0].store.data_mut();
    let team=ui::Team{id:"test".into(),prefix:"\"pre\"".into(),suffix:"\"post\"".into(),color:"green".into(),visibility:"never".into(),members:vec!["Первый".into()]};
    assert!(ctx.set_team(uuid.clone(),team.clone()));
    shared.players.lock().unwrap().take_orders(&[1;16]);
    assert!(ctx.set_team(uuid.clone(),team));assert!(shared.players.lock().unwrap().take_orders(&[1;16]).is_empty());
    let objective=ui::Objective{id:"test".into(),title:"\"title\"".into(),hearts:false};
    assert!(ctx.set_objective(uuid.clone(),objective));
    assert!(ctx.set_display_slot(uuid.clone(),"sidebar".into(),Some("test".into())));
    assert!(!ctx.set_display_slot(uuid.clone(),"bad".into(),Some("test".into())));
    assert!(!ctx.set_display_slot(uuid.clone(),"sidebar".into(),Some("missing".into())));
    assert!(ctx.set_score(uuid.clone(),ui::Score{objective:"test".into(),holder:"row".into(),value:17,display:Some("\"text\"".into()),number:Some("\"❤\"".into())}));
    assert!(ctx.remove_score(uuid.clone(),"test".into(),"row".into()));
    assert!(ctx.set_display_slot(uuid.clone(),"sidebar".into(),None));
    assert!(ctx.remove_objective(uuid.clone(),"test".into()));
    assert!(ctx.remove_team(uuid.clone(),"test".into()));
    let mut bar=ui::BossBar{id:"bar".into(),title:"\"title\"".into(),progress:0.5,color:"red".into(),style:"progress".into()};
    assert!(ctx.set_boss_bar(uuid.clone(),bar.clone()));shared.players.lock().unwrap().take_orders(&[1;16]);
    bar.progress=0.25;assert!(ctx.set_boss_bar(uuid.clone(),bar));
    let packets=shared.players.lock().unwrap().take_orders(&[1;16]);
    assert_eq!(packets.len(),1);
    assert!(matches!(&packets[0],crate::players::Order::Packet(p) if p[0]==crate::scoreboard::BOSS_PACKET as u8 && p[17]==2));
    assert!(ctx.remove_boss_bar(uuid.clone(),"bar".into()));
    assert!(ctx.set_tab_header_footer(uuid.clone(),"\"head\"".into(),"\"foot\"".into()));
    assert!(ctx.set_action_bar(uuid,"\"action\"".into()));
    assert_eq!(host.chat(&view(),"panic"),ChatOutcome::Pass);
    assert!(!host.is_loaded("misbehave"));
    let players=shared.players.lock().unwrap();assert!(players.ui.headers.is_empty());assert!(players.ui.actions.is_empty());assert!(players.ui.owned.is_empty());
}

#[test]
fn custom_tablist_handles_a_default_capacity_server() {
    let root=server_root("custom-capacity");assert!(install(&root,"plugins","custom-tablist","custom-tablist",""));
    let shared=shared();java_info(&shared);
    {
        let mut players=shared.players.lock().unwrap();
        let original=players.members()[0].clone();
        for n in 2..=20u8 {
            let mut member=original.clone();member.uuid=[n;16];member.name=format!("Player{n}");member.entity_id=i32::from(n);
            players.join(member,i32::from(n));
            players.ui.info.insert([n;16],crate::presentation::Info{health:20.0,max_health:20.0,..Default::default()});
        }
    }
    let mut host=Host::new(Arc::clone(&shared),root).unwrap();
    host.load("custom-tablist").unwrap();
    let first_tick=host.loaded[0].store.data().tick+1;host.tick(first_tick);let base_tick=host.loaded[0].store.data().tick;host.tick(base_tick+20);
    assert!(host.is_loaded("custom-tablist"));
    assert_eq!(shared.players.lock().unwrap().ui.headers.len(),20);
}

/// Сначала build-fixtures.py и translate.py для трёх JAR в tmp/java-test/plugins.
#[test]
#[ignore = "нужны переведённые Java-компоненты из tools/plugin-translator"]
fn translated_bukkit_jars() {
    let root = server_root("java-jars");
    for name in ["java-command", "java-events", "java-scheduler"] {
        let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("tmp/java-test/plugins").join(name);
        let folder = root.join("plugins").join(name);
        std::fs::create_dir_all(folder.join("data")).unwrap();
        for file in ["plugin.toml", "plugin.wasm"] {
            std::fs::copy(source.join(file), folder.join(file)).unwrap();
        }
        if name == "java-scheduler" {
            std::fs::copy(source.join("data/config.yml"), folder.join("data/config.yml")).unwrap();
        }
    }
    let shared = shared();
    let mut host = Host::new(Arc::clone(&shared), root).unwrap();
    for name in ["java-command", "java-events", "java-scheduler"] { host.load(name).unwrap(); }
    let sender = wit::Sender { kind: wit::SenderKind::Player, uuid: Some(crate::network::login::format_uuid(&[1;16])), name: "Первый".into() };
    assert_eq!(host.run_command(sender.clone(), "javahello", &[]), Some((false, String::new())), "без Java-снимка игрок ещё не готов для Bukkit");
    assert!(host.is_loaded("java-command"), "отсутствие готового игрока не должно выгружать компонент");
    java_info(&shared);
    assert!(host.run_command(sender.clone(), "javahello", &[]).unwrap().0);
    assert_eq!(host.complete(sender.clone(), "javahello", vec!["java-tab".into()]).unwrap(), vec!["java-tab-ok", "java-tab-two"]);
    host.player_join(&view());
    assert_eq!(host.damage(&view(), "CUSTOM", 4.0), Some(1.0));
    assert_eq!(host.damage(&view(), "FALL", 5.0), None);
    host.death(&view(), false);
    assert_eq!(host.chat(&view(), "cancel-java"), ChatOutcome::Cancel);
    assert_eq!(host.chat(&view(), "обычный чат"), ChatOutcome::Pass);
    assert_eq!(host.player_command(&view(), "java-blocked"), Verdict::Deny);
    assert_eq!(host.block_break(&view(), &wit::BlockPos { dimension: wit::Dimension::Overworld, x: 3, y: 70, z: 0 }, "minecraft:stone"), Verdict::Deny);
    let messages = shared.players.lock().unwrap().take_orders(&[1;16]).into_iter().filter(|order| matches!(order, crate::players::Order::Message { .. })).count();
    assert!(messages >= 5, "ответ команды, вход и три отмены");
    let due = host.loaded.iter().flat_map(|plugin| &plugin.store.data().tasks).map(|task| task.due).min().unwrap();
    host.tick(due);
    assert_eq!(host.loaded.len(), 3);
    assert!(shared.chat.lock().unwrap().count() > 0, "задача прочитала YAML и разослала сообщение");
    host.player_quit(&view());
    for name in ["java-command", "java-events", "java-scheduler"] { host.unload(name).unwrap(); }
    assert!(host.is_empty());
}

/// Отдельный настоящий Java-плагин, переведённый TeaVM в WASM; без ASM-заглушек.
#[test]
#[ignore = "нужен переведённый fixtures/handlers в tmp/java-test/plugins/java-handlers"]
fn translated_bukkit_listener_unregistration() {
    let root = server_root("java-handlers");
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("tmp/java-test/plugins/java-handlers");
    let folder = root.join("plugins/java-handlers");
    std::fs::create_dir_all(folder.join("data")).unwrap();
    for file in ["plugin.toml", "plugin.wasm"] {
        std::fs::copy(source.join(file), folder.join(file)).unwrap();
    }
    let shared = shared();
    java_info(&shared);
    let mut host = Host::new(Arc::clone(&shared), root).unwrap();
    host.load("java-handlers").unwrap();
    let assert_messages = |expected: &[&str]| {
        let mut actual: Vec<_> = shared.players.lock().unwrap().take_orders(&[1;16]).into_iter().filter_map(|order| {
            if let crate::players::Order::Message { component } = order { Some(component) } else { None }
        }).collect();
        let mut expected: Vec<_> = expected.iter().map(|text| crate::network::nbt::text_component(text)).collect();
        actual.sort();
        expected.sort();
        assert_eq!(actual, expected, "точные сообщения настоящего Java-компонента");
    };
    assert_messages(&[]);
    host.player_join(&view());
    assert!(host.is_loaded("java-handlers"));
    assert_messages(&["Handler first 1", "Handler second 1"]);
    host.player_join(&view());
    assert!(host.is_loaded("java-handlers"));
    assert_messages(&["Handler second 2"]);
    let sender = wit::Sender { kind: wit::SenderKind::Player, uuid: Some(crate::network::login::format_uuid(&[1;16])), name: "Первый".into() };
    assert!(host.run_command(sender, "handlerprobe", &["rearm".into()]).unwrap().0);
    assert!(host.is_loaded("java-handlers"));
    assert_messages(&["Handler first rearmed"]);
    host.player_join(&view());
    assert!(host.is_loaded("java-handlers"));
    assert_messages(&["Handler first 2", "Handler second 3"]);
    host.player_join(&view());
    assert!(host.is_loaded("java-handlers"));
    assert_messages(&["Handler second 4"]);
    host.unload("java-handlers").unwrap();
    assert!(host.is_empty());
    assert!(host.command_level("handlerprobe").is_none());
    host.player_join(&view());
    assert_messages(&[]);
}

#[test]
fn bukkit_host_operations_remain_typed_and_bounded() {
    use super::api::mcsa::api::{command::Host as _, player::Host as _, world::Host as _};
    let root = server_root("bukkit-api");
    install(&root, "plugins", "hello", "hello", "");
    let shared = shared();
    let mut host = Host::new(Arc::clone(&shared), root).unwrap();
    host.load("hello").unwrap();
    let ctx = host.loaded[0].store.data_mut();
    let uuid = crate::network::login::format_uuid(&[1;16]);
    assert_eq!(ctx.operator_level(uuid.clone()), Some(0));
    for (raw, expected) in [(-1, 0), (256, 4)] {
        shared.ops.lock().unwrap().give(&[1; 16], "Первый", raw);
        assert_eq!(ctx.operator_level(uuid.clone()), Some(expected));
    }
    shared.ops.lock().unwrap().take_away(None, "Первый");
    assert_eq!(ctx.operator_level("ошибка".into()), None);
    shared.players.lock().unwrap().ui.info.insert([1;16], crate::presentation::Info { health: 20.0, max_health: 20.0, ..Default::default() });
    for value in [f64::NAN, f64::INFINITY, -1.0, 20.1] { assert!(ctx.set_health(uuid.clone(), value).is_err()); }
    assert!(ctx.set_health(uuid.clone(), 18.0).is_ok());
    assert!(ctx.set_health(uuid.clone(), 0.0).is_ok());
    assert!(ctx.set_health("не UUID".into(), 1.0).is_err());
    let effect = super::api::mcsa::api::player::PotionEffect { kind: "night_vision".into(), duration: 100, amplifier: 0, ambient: false, particles: false, icon: true };
    assert!(ctx.add_potion_effect(uuid.clone(), effect.clone()).is_ok());
    assert!(ctx.add_potion_effect(uuid.clone(), super::api::mcsa::api::player::PotionEffect { duration: -2, ..effect.clone() }).is_err());
    assert!(ctx.add_potion_effect(uuid.clone(), super::api::mcsa::api::player::PotionEffect { amplifier: 256, ..effect.clone() }).is_err());
    assert!(ctx.add_potion_effect(uuid.clone(), super::api::mcsa::api::player::PotionEffect { kind: "несуществующий".into(), ..effect }).is_err());
    assert!(ctx.remove_potion_effect(uuid.clone(), "night_vision".into()).is_ok());
    let orders = shared.players.lock().unwrap().take_orders(&[1;16]);
    assert!(orders.iter().any(|order| matches!(order, crate::players::Order::Health { value } if *value == 18.0)));
    assert!(orders.iter().any(|order| matches!(order, crate::players::Order::Effect(effect) if effect.show_icon && !effect.visible)));
    assert!(ctx.set_game_mode(uuid.clone(), wit::GameMode::Survival));
    assert_eq!(shared.players.lock().unwrap().members()[0].game_mode, 0);
    assert!(ctx.set_inventory_slot(uuid.clone(), 36, Some(wit::ItemStack { item: "stone".into(), count: 3 })).is_ok());
    assert!(ctx.set_inventory_slot(uuid.clone(), 8, None).is_err());
    assert!(ctx.set_inventory_slot(uuid, 36, Some(wit::ItemStack { item: "stone".into(), count: 65 })).is_err());
    ctx.set_time(wit::Dimension::Overworld, 25001);
    assert_eq!(ctx.time(wit::Dimension::Overworld), 1001);
    assert!(ctx.set_weather(wit::Dimension::Overworld, "thunder".into(), 100).is_ok());
    assert_eq!(ctx.weather(wit::Dimension::Overworld), "thunder");
    assert!(ctx.set_weather(wit::Dimension::Overworld, "ошибка".into(), 100).is_err());
    assert!(ctx.set_weather(wit::Dimension::Overworld, "rain".into(), u32::MAX).is_err());
    let overworld = shared.world_in(crate::dimension::Dimension::Overworld);
    let from = overworld.lock().unwrap().watch_events(0);
    let at = wit::Location { dimension: wit::Dimension::Overworld, x: -1.5, y: 70.0, z: 2.25, yaw: None, pitch: None };
    assert!(ctx.play_sound(at, "minecraft:entity.warden.sonic_charge".into(), 0.6, 1.2).is_ok());
    assert!(ctx.play_sound(at, "minecraft:unregistered".into(), 0.6, 1.2).is_err());
    assert!(ctx.play_sound(at, "other:entity.warden.sonic_charge".into(), 0.6, 1.2).is_err());
    assert!(ctx.spawn_particle(at, "totem_of_undying".into(), 3, 0.25, 0.5, 1.0).is_ok());
    assert!(ctx.spawn_particle(at, "block".into(), 3, 0.25, 0.5, 1.0).is_err());
    assert!(ctx.spawn_particle(at, "totem_of_undying".into(), 4097, 0.25, 0.5, 1.0).is_err());
    for speed in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
        let spread = super::api::mcsa::api::world::ParticleSpread { dx: 0.25, dy: 0.5, dz: 1.0, speed };
        assert!(ctx.spawn_particle_with_speed(at, "totem_of_undying".into(), 0, spread).is_err());
    }
    let (events, _) = overworld.lock().unwrap().events_since(from, 0);
    let [crate::world::WorldEvent::Sound(sound), crate::world::WorldEvent::Particle { kind, block, at, offset, speed, count, .. }] = events.as_slice() else {
        panic!("ожидались ровно звук и частица");
    };
    assert_eq!((sound.name, sound.exact, sound.volume, sound.pitch), ("entity.warden.sonic_charge", Some((-1.5, 70.0, 2.25)), 0.6, 1.2));
    assert_eq!(crate::commands_admin::PARTICLES[*kind as usize], "totem_of_undying");
    assert_eq!((*block, *at, *offset, *speed, *count), (None, (-1.5, 70.0, 2.25), (0.25, 0.5, 1.0), 0.0, 3));
    let border = ctx.get_border(wit::Dimension::Overworld);
    assert_eq!(border.size, 59_999_968.0);
    assert!(ctx.set_border(wit::Dimension::Overworld, super::api::mcsa::api::world::Border { size: f64::NAN, center_x: 0.0, center_z: 0.0 }).is_err());
    assert!(ctx.set_border(wit::Dimension::Overworld, super::api::mcsa::api::world::Border { size: 10_000.0, center_x: 1.0, center_z: -2.0 }).is_ok());
    assert_eq!(ctx.get_border(wit::Dimension::Overworld).size, 10_000.0);
    assert_eq!(ctx.get_border(wit::Dimension::Nether).size, 59_999_968.0);
    for name in ["auth", "changepassword", "op", "stop"] {
        let spec = super::api::mcsa::api::command::CommandSpec { name: name.into(), description: String::new(), usage: String::new(), level: 0, permission: None };
        assert!(ctx.register(spec).is_err(), "имя ядра нельзя занимать");
    }
}

#[test]
fn translated_items_and_attributes_are_checked_and_project_pending_edits() {
    use super::api::mcsa::api::{inventory::{self,Host as _},attributes::{self,Host as _}};
    let root=server_root("item-attributes");install(&root,"plugins","hello","hello","");
    let shared=shared();java_info(&shared);
    let mut host=Host::new(Arc::clone(&shared),root).unwrap();host.load("hello").unwrap();
    let ctx=host.loaded[0].store.data_mut();let uuid=crate::network::login::format_uuid(&[1;16]);
    let item=inventory::Item {kind:"diamond_sword".into(),count:1,metadata:r#"{"damage":3,"maxDamage":10,"pdc":{"hello:ability":{"type":"string","value":"blink"}}}"#.into()};
    assert!(ctx.set(uuid.clone(),36,Some(item.clone())).is_ok());
    let snapshot=ctx.snapshot(uuid.clone()).unwrap();assert!(snapshot[36].as_ref().unwrap().metadata.contains("blink"));
    let stack=shared.players.lock().unwrap().ui.info[&[1;16]].inventory[36].unwrap();
    assert_eq!(crate::combat::max_damage(&stack),10);
    let mut forged=item.clone();forged.metadata=r#"{"_native":99999}"#.into();assert!(ctx.set(uuid.clone(),36,Some(forged)).is_err());
    let mut excessive=item;excessive.count=2;assert!(ctx.set(uuid.clone(),36,Some(excessive)).is_err());
    assert!(ctx.set(uuid.clone(),0,None).is_err());
    assert!(ctx.set_base(uuid.clone(),"attack_damage".into(),7.0).is_ok());
    let modifier=attributes::Modifier {id:"hello:race".into(),amount:0.5,operation:1};
    assert!(ctx.add(uuid.clone(),"attack_damage".into(),modifier.clone()).is_ok());
    assert_eq!(ctx.get(uuid.clone(),"attack_damage".into()).unwrap().value,10.5);
    assert!(ctx.add(uuid.clone(),"attack_damage".into(),modifier).is_err());
    assert!(ctx.remove(uuid.clone(),"attack_damage".into(),"minecraft:sprinting".into()).is_err());
    assert!(ctx.remove(uuid.clone(),"attack_damage".into(),"hello:race".into()).is_ok());
    assert_eq!(ctx.get(uuid.clone(),"attack_damage".into()).unwrap().value,7.0);
    assert!(ctx.set_base(uuid,"attack_damage".into(),f64::NAN).is_err());
}

#[test]
fn plugin_chests_validate_items_queue_real_windows_and_expire_on_unload() {
    use super::api::mcsa::api::inventory::{self, Host as _};
    let root = server_root("chests"); install(&root, "plugins", "hello", "hello", "");
    let shared = shared(); java_info(&shared);
    let mut host = Host::new(Arc::clone(&shared), root).unwrap(); host.load("hello").unwrap();
    let ctx = host.loaded[0].store.data_mut();
    let uuid = crate::network::login::format_uuid(&[1; 16]);
    for size in [0, 8, 10, 55, u32::MAX] { assert!(ctx.chest_create(size, r#"{"text":"Race"}"#.into()).is_err()); }
    assert!(ctx.chest_create(27, r#"{"nbt":"secret"}"#.into()).is_err());
    let handle = ctx.chest_create(27, r#"{"text":"Race","color":"red","extra":[]}"#.into()).unwrap();
    let item = inventory::Item { kind: "diamond".into(), count: 1, metadata: r#"{"pdc":{"hello:race":{"type":"string","value":"elf"}}}"#.into() };
    assert!(ctx.chest_set(handle, 13, Some(item.clone())).is_ok());
    assert!(ctx.chest_set(handle, 27, Some(item.clone())).is_err());
    assert!(ctx.chest_set(handle + 1, 0, None).is_err());
    let mut forged = item; forged.metadata = r#"{"_native":99999}"#.into();
    assert!(ctx.chest_set(handle, 0, Some(forged)).is_err());
    assert!(ctx.chest_snapshot(handle).unwrap()[13].as_ref().unwrap().metadata.contains("elf"));
    assert!(ctx.chest_open(crate::network::login::format_uuid(&[2; 16]), handle).is_err());
    assert!(ctx.chest_open(uuid.clone(), handle).is_ok());
    assert_eq!(ctx.chest_current(uuid.clone()), Some(handle));
    assert!(ctx.chest_close(uuid).is_ok());
    let orders = shared.players.lock().unwrap().take_orders(&[1; 16]);
    let chest = orders.iter().find_map(|order| match order { crate::players::Order::PluginOpen { chest } => Some(chest.clone()), _ => None }).unwrap();
    assert!(chest.lock().unwrap().active);
    assert!(!chest.lock().unwrap().title.contains("extra"));
    assert!(orders.iter().any(|order| matches!(order, crate::players::Order::PluginClose { owner } if owner == "hello")));
    host.unload("hello").unwrap();
    assert!(!chest.lock().unwrap().active);
}

#[test]
fn plugin_respawn_points_are_validated_and_queued_without_changing_worlds() {
    use super::api::mcsa::api::player::Host as _;
    let root = server_root("plugin-spawn");install(&root, "plugins", "hello", "hello", "");
    let shared = shared();java_info(&shared);
    let mut host = Host::new(Arc::clone(&shared), root).unwrap();host.load("hello").unwrap();
    let ctx = host.loaded[0].store.data_mut();let uuid = crate::network::login::format_uuid(&[1;16]);
    let point = wit::Location {dimension: wit::Dimension::Nether, x: -0.5, y: 70.0, z: 1.5, yaw: Some(90.0), pitch: Some(12.5)};
    assert!(ctx.set_respawn(uuid.clone(), Some(wit::Location {x: f64::NAN, ..point})).is_err());
    assert!(ctx.set_respawn(uuid.clone(), Some(wit::Location {pitch: Some(f32::INFINITY), ..point})).is_err());
    assert!(ctx.set_respawn(uuid.clone(), Some(point)).is_ok());
    let orders = shared.players.lock().unwrap().take_orders(&[1;16]);
    assert!(orders.iter().any(|order| matches!(order, crate::players::Order::SetRespawn {point: Some(point)} if point.dimension == crate::dimension::Dimension::Nether && point.pos == (-1,70,1) && point.pitch == 12.5 && !point.forced)));
    assert_eq!(shared.players.lock().unwrap().members()[0].dimension, crate::dimension::Dimension::Overworld);
    assert!(ctx.set_respawn(uuid, None).is_ok());
}

#[test]
fn entity_host_mutates_native_items_and_rejects_invalid_motion() {
    use super::api::mcsa::api::{entities::Host as _, inventory::Item};
    let root=server_root("entity-api");assert!(install(&root,"plugins","hello","hello",""));
    let shared=shared();let mut host=Host::new(Arc::clone(&shared),root).unwrap();host.load("hello").unwrap();let ctx=host.loaded[0].store.data_mut();
    let at=wit::Location {dimension:wit::Dimension::Overworld,x:3.0,y:80.0,z:4.0,yaw:None,pitch:None};
    let item=Item {kind:"potion".into(),count:1,metadata:r#"{"potion":"minecraft:long_poison"}"#.into()};
    let uuid=ctx.drop_item(at,item,false).unwrap();assert!(ctx.valid(uuid.clone()));
    let stack=ctx.item_stack(uuid.clone()).unwrap();assert!(stack.metadata.contains("minecraft:long_poison"));
    let native=shared.items_in(crate::dimension::Dimension::Overworld).lock().unwrap().items()[0].stack;
    assert_eq!(native.extras().potion,crate::survival::potion_number("long_poison"));
    assert!(ctx.set_velocity(uuid.clone(),super::api::mcsa::api::entities::Vector {x:f64::NAN,y:0.0,z:0.0}).is_err());
    ctx.set_velocity(uuid.clone(),super::api::mcsa::api::entities::Vector {x:0.2,y:0.4,z:-0.3}).unwrap();assert_eq!(ctx.velocity(uuid.clone()).unwrap().y,0.4);
    ctx.set_item_stack(uuid.clone(),Item {kind:"diamond".into(),count:2,metadata:String::new()}).unwrap();assert_eq!(ctx.item_stack(uuid.clone()).unwrap().count,2);
    assert!(ctx.item_teleport(uuid.clone(),wit::Location {x:9.0,..at}).unwrap());assert_eq!(ctx.item_location(uuid.clone()).unwrap().x,9.0);
    assert!(ctx.item_teleport(uuid.clone(),wit::Location {dimension:wit::Dimension::Nether,..at}).is_err());
    assert!(ctx.remove(crate::network::login::format_uuid(&[1;16])).is_err());ctx.remove(uuid.clone()).unwrap();assert!(!ctx.valid(uuid.clone()));assert!(ctx.item_stack(uuid).is_err());
    assert!(ctx.drop_item(wit::Location {y:f64::INFINITY,..at},Item {kind:"stone".into(),count:1,metadata:String::new()},true).is_err());
}

#[test]
fn player_state_and_mutations_use_the_connection_snapshot() {
    use super::api::mcsa::api::player::Host as _;
    let root=server_root("player-state-api");assert!(install(&root,"plugins","hello","hello",""));
    let shared=shared();shared.players.lock().unwrap().ui.info.insert([1;16],crate::presentation::Info {plugin_state:crate::presentation::PlayerState {fire_ticks:80,in_water:true,eye_height:1.27,effects:vec![crate::survival::Effect {kind:crate::survival::EffectKind::Poison,amplifier:1,ticks_left:90,ambient:false,visible:true,show_icon:false}],..Default::default()},..Default::default()});
    let mut host=Host::new(Arc::clone(&shared),root).unwrap();host.load("hello").unwrap();let ctx=host.loaded[0].store.data_mut();let uuid=crate::network::login::format_uuid(&[1;16]);
    let state=ctx.get_state(uuid.clone()).unwrap();assert!(state.in_water&&state.on_ground);assert_eq!(state.fire_ticks,80);assert_eq!(state.effects[0].kind,"poison");assert_eq!(state.effects[0].duration,90);assert!(!state.effects[0].icon);
    ctx.set_fire_ticks(uuid.clone(),0).unwrap();assert_eq!(ctx.get_state(uuid.clone()).unwrap().fire_ticks,0);
    assert!(ctx.damage(uuid.clone(),-1.0).is_err());assert!(ctx.damage(uuid.clone(),f64::NAN).is_err());assert!(ctx.give_experience(uuid.clone(),-1).is_err());ctx.damage(uuid.clone(),3.0).unwrap();ctx.give_experience(uuid.clone(),8).unwrap();
    let orders=shared.players.lock().unwrap().take_orders(&[1;16]);assert!(orders.iter().any(|o| matches!(o,crate::players::Order::Hurt {amount,..} if *amount==3.0)));assert!(orders.iter().any(|o| matches!(o,crate::players::Order::Experience {amount:8,levels:false,set:false})));
    assert!(ctx.get_state("не UUID".into()).is_err());
}

#[test]
fn plugin_flight_projects_state_and_rejects_unpermitted_flying() {
    use super::api::mcsa::api::player::Host as _;
    let root=server_root("flight-api");assert!(install(&root,"plugins","hello","hello",""));
    let shared=shared();let mut host=Host::new(Arc::clone(&shared),root.clone()).unwrap();host.load("hello").unwrap();
    shared.players.lock().unwrap().ui.info.insert([1;16],crate::presentation::Info::default());
    let ctx=host.loaded[0].store.data_mut();let uuid=crate::network::login::format_uuid(&[1;16]);
    assert!(!ctx.get_flight(uuid.clone()).unwrap().allowed);
    assert!(ctx.set_flight(uuid.clone(),1,1).is_err());
    ctx.set_flight(uuid.clone(),0,1).unwrap();ctx.set_flight(uuid.clone(),1,1).unwrap();
    ctx.set_flight(uuid.clone(),2,1).unwrap();
    let state=ctx.get_flight(uuid.clone()).unwrap();assert!(state.allowed&&state.flying);assert_eq!(state.fall_damage,1);
    ctx.set_flight(uuid.clone(),0,0).unwrap();assert!(!ctx.get_flight(uuid.clone()).unwrap().flying);
    ctx.set_flight(uuid.clone(),2,-1).unwrap();assert_eq!(ctx.get_flight(uuid.clone()).unwrap().fall_damage,-1);
    assert!(ctx.set_flight(uuid.clone(),3,0).is_err());assert!(ctx.set_flight(uuid,1,-1).is_err());
    host.unload("hello").unwrap();assert!(shared.players.lock().unwrap().ui.info[&[1;16]].plugin_state.flight_owners.iter().all(Option::is_none));
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn plugin_world_rays_are_bounded_and_monster_limits_release_on_unload() {
    use super::api::mcsa::api::world::Host as _;
    let root=server_root("rays-and-limits");assert!(install(&root,"plugins","hello","hello",""));
    let shared=shared();let mut host=Host::new(Arc::clone(&shared),root.clone()).unwrap();host.load("hello").unwrap();
    {let mut world=shared.world_in(crate::dimension::Dimension::Overworld).lock().unwrap();world.set_block(0,70,4,crate::blocks::state_by_name("stone").unwrap());}
    let ctx=host.loaded[0].store.data_mut();let start=wit::Location {dimension:wit::Dimension::Overworld,x:0.5,y:70.5,z:0.5,yaw:None,pitch:None};
    let hit=ctx.ray_blocks(start,0.0,0.0,4.0,8.0,0,true).unwrap().unwrap();assert_eq!((hit.block.x,hit.block.y,hit.block.z,hit.face),(0,70,4,2));assert_eq!(hit.z,4.0);
    assert!(ctx.ray_blocks(start,0.0,0.0,1.0,3.0,0,true).unwrap().is_none());
    assert!(ctx.ray_blocks(start,0.0,0.0,0.0,8.0,0,true).is_err());assert!(ctx.ray_blocks(start,0.0,0.0,1.0,513.0,0,true).is_err());
    assert!(ctx.ray_blocks(start,f64::NAN,0.0,1.0,8.0,0,true).is_err());
    let original=ctx.monster_limit(wit::Dimension::Overworld);ctx.set_monster_limit(wit::Dimension::Overworld,0).unwrap();assert_eq!(ctx.monster_limit(wit::Dimension::Overworld),0);assert_eq!(ctx.monster_limit(wit::Dimension::Nether),original);
    assert!(ctx.set_monster_limit(wit::Dimension::Overworld,10_001).is_err());
    host.unload("hello").unwrap();assert!(shared.world_in(crate::dimension::Dimension::Overworld).lock().unwrap().plugin_monster_limits.is_empty());
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn entity_snapshots_launch_potions_and_horse_mutations_reach_native_state() {
    use super::api::mcsa::api::{entities::Host as _, player::Host as _, inventory::Item};
    use crate::dimension::Dimension;
    let root=server_root("native-entity-state");assert!(install(&root,"plugins","hello","hello",""));
    let shared=shared();let mut host=Host::new(Arc::clone(&shared),root.clone()).unwrap();host.load("hello").unwrap();
    shared.players.lock().unwrap().ui.info.insert([1;16],crate::presentation::Info {plugin_state:crate::presentation::PlayerState {eye_height:1.62,..Default::default()},..Default::default()});
    let horse=crate::mob::Mob::new(501,crate::mob::Kind::SkeletonHorse,(2.0,70.0,3.0));let horse_uuid=crate::network::login::format_uuid(&horse.uuid);
    shared.items_in(Dimension::Overworld).lock().unwrap().add_mob(horse);
    let ctx=host.loaded[0].store.data_mut();let player=crate::network::login::format_uuid(&[1;16]);
    let snapshot=ctx.describe(horse_uuid.clone()).unwrap();assert_eq!(snapshot.kind,"skeleton_horse");assert!(snapshot.living);assert!(snapshot.width>0.0);assert_eq!(snapshot.at.x,2.0);
    super::api::mcsa::api::entities::Host::set_health(ctx,horse_uuid.clone(),5.0).unwrap();assert_eq!(ctx.describe(horse_uuid.clone()).unwrap().health,5.0);assert!(super::api::mcsa::api::entities::Host::set_health(ctx,horse_uuid.clone(),f64::NAN).is_err());
    let effect=super::api::mcsa::api::player::PotionEffect {kind:"speed".into(),duration:200,amplifier:1,ambient:false,particles:true,icon:true};ctx.add_potion_effect(horse_uuid.clone(),effect).unwrap();assert_eq!(ctx.effects(horse_uuid.clone()).unwrap()[0].duration,200);ctx.remove_potion_effect(horse_uuid.clone(),"speed".into()).unwrap();assert!(ctx.effects(horse_uuid.clone()).unwrap().is_empty());
    ctx.tame_horse(horse_uuid.clone(),true).unwrap();ctx.set_horse_owner(horse_uuid.clone(),Some(player.clone())).unwrap();assert!(ctx.horse(horse_uuid.clone()).unwrap().tamed);
    let saddle=Item {kind:"saddle".into(),count:1,metadata:String::new()};ctx.set_horse_item(horse_uuid.clone(),0,Some(saddle)).unwrap();assert_eq!(ctx.horse(horse_uuid.clone()).unwrap().items[0].as_ref().unwrap().kind,"saddle");
    assert!(ctx.set_horse_item(horse_uuid.clone(),0,Some(Item {kind:"diamond".into(),count:1,metadata:String::new()})).is_err());ctx.set_horse_item(horse_uuid.clone(),0,None).unwrap();assert!(ctx.horse(horse_uuid.clone()).unwrap().items[0].is_none());
    let velocity=||super::api::mcsa::api::entities::Vector {x:0.0,y:0.2,z:1.0};
    let potion=ctx.launch(player.clone(),"splash_potion".into(),velocity()).unwrap();assert_eq!(ctx.describe(potion.clone()).unwrap().shooter,player);ctx.set_potion_item(potion.clone(),Item {kind:"splash_potion".into(),count:1,metadata:r#"{"potion":"minecraft:healing"}"#.into()}).unwrap();assert!(ctx.effects(potion).unwrap().iter().any(|effect|effect.kind=="instant_health"));
    let ball=ctx.launch(player.clone(),"fireball".into(),velocity()).unwrap();ctx.set_explosive(ball.clone(),Some(0.0),Some(false)).unwrap();assert!(ctx.set_explosive(ball.clone(),Some(f32::NAN),None).is_err());
    assert!(ctx.launch(player,"tnt".into(),velocity()).is_err());
    {let thrown=shared.thrown.lock().unwrap();let shot=thrown.flying.iter().find(|shot|crate::network::login::format_uuid(&shot.uuid)==ball).unwrap();assert!(shot.in_owner);assert_eq!(shot.plugin_yield,Some(0.0));assert_eq!(shot.plugin_incendiary,Some(false));assert_eq!(shot.vz,1.0);}
    shared.world_in(Dimension::Overworld).lock().unwrap().set_block(0,63,0,crate::blocks::state_by_name("stone").unwrap());
    let at=wit::Location {dimension:wit::Dimension::Overworld,x:0.5,y:70.0,z:0.5,yaw:Some(45.0),pitch:None};
    let vex=ctx.create_mob(at,"vex".into()).unwrap();assert_eq!(ctx.describe(vex.clone()).unwrap().at.yaw,Some(45.0));assert!(!ctx.in_world(wit::Dimension::Overworld).unwrap().iter().any(|s|s.uuid==vex));
    ctx.mob_control(vex.clone(),0,0).unwrap();ctx.mob_control(vex.clone(),1,1).unwrap();ctx.mob_control(vex.clone(),2,40).unwrap();ctx.set_target(vex.clone(),Some(crate::network::login::format_uuid(&[1;16]))).unwrap();
    ctx.finish_mob(vex.clone(),true).unwrap();assert!(ctx.valid(vex.clone()));assert_eq!(ctx.get_target(vex.clone()).unwrap(),Some(crate::network::login::format_uuid(&[1;16])));
    let aborted=ctx.create_mob(at,"vex".into()).unwrap();ctx.finish_mob(aborted.clone(),false).unwrap();assert!(!ctx.valid(aborted));
    let items=shared.items_in(Dimension::Overworld).lock().unwrap();let vex=items.mobs().iter().find(|m|crate::network::login::format_uuid(&m.uuid)==vex).unwrap();assert!(!vex.persistent);assert_eq!(vex.illager.life,40);assert_eq!(vex.illager.plugin_limited_life,Some(true));drop(items);
    let mut cloud=crate::thrown::Cloud::lingering(610,Dimension::Overworld,(1.0,70.0,2.0),Vec::new(),1,false);cloud.base_potion=crate::survival::potion_number("long_poison");let cloud_uuid=crate::network::login::format_uuid(&cloud.uuid);shared.thrown.lock().unwrap().clouds.push(cloud);
    assert!(ctx.valid(cloud_uuid.clone()));assert_eq!(ctx.describe(cloud_uuid.clone()).unwrap().kind,"area_effect_cloud");assert_eq!(ctx.cloud_potion(cloud_uuid.clone()).unwrap(),Some("long_poison".into()));assert!(ctx.effects(cloud_uuid.clone()).unwrap().is_empty());ctx.remove(cloud_uuid.clone()).unwrap();assert!(!ctx.valid(cloud_uuid));
    let frame=crate::frame::Frame::new(611,(0,70,0),crate::frame::NORTH,false);let frame_uuid=crate::network::login::format_uuid(&frame.uuid);shared.items_in(Dimension::Overworld).lock().unwrap().add_frame(frame);assert!(ctx.valid(frame_uuid.clone()));assert_eq!(ctx.describe(frame_uuid.clone()).unwrap().kind,"item_frame");ctx.remove(frame_uuid.clone()).unwrap();assert!(!ctx.valid(frame_uuid));
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn bukkit_ready_players_hide_incomplete_login_without_changing_generic_online_list() {
    use super::api::mcsa::api::server::Host as _;
    let root=server_root("ready-players");assert!(install(&root,"plugins","hello","hello",""));
    let shared=shared();let mut host=Host::new(Arc::clone(&shared),root).unwrap();host.load("hello").unwrap();let ctx=host.loaded[0].store.data_mut();
    assert_eq!(ctx.online_players().len(),1);assert!(ctx.ready_players().is_empty());
    shared.players.lock().unwrap().ui.info.insert([1;16],crate::presentation::Info::default());
    assert_eq!(ctx.ready_players().len(),1);assert_eq!(ctx.online_players().len(),1);
    shared.players.lock().unwrap().ui.info.remove(&[1;16]);assert!(ctx.ready_players().is_empty());
}

#[test]
fn mob_attribute_host_edits_are_live_owned_and_do_not_change_other_mobs() {
    use super::api::mcsa::api::attributes::{self,Host as _};
    let root=server_root("mob-attributes");assert!(install(&root,"plugins","hello","hello",""));let shared=shared();
    let mob=crate::mob::Mob::new(101,crate::mob::Kind::Zombie,(0.0,64.0,0.0));let uuid=crate::network::login::format_uuid(&mob.uuid);
    {let mut items=shared.items_in(crate::dimension::Dimension::Overworld).lock().unwrap();items.add_mob(mob);items.add_mob(crate::mob::Mob::new(102,crate::mob::Kind::Zombie,(2.0,64.0,0.0)));}
    let mut host=Host::new(Arc::clone(&shared),root).unwrap();host.load("hello").unwrap();let ctx=host.loaded[0].store.data_mut();
    assert_eq!(ctx.get(uuid.clone(),"max_health".into()).unwrap().base,20.0);
    for (name,amount) in [("max_health",0.25),("attack_damage",0.2)] {
        let modifier=attributes::Modifier {id:"hello:buff".into(),amount,operation:1};ctx.add(uuid.clone(),name.into(),modifier.clone()).unwrap();assert!(ctx.add(uuid.clone(),name.into(),modifier).is_err());
    }
    assert_eq!(ctx.get(uuid.clone(),"max_health".into()).unwrap().value,25.0);
    assert!(ctx.add(uuid.clone(),"max_health".into(),attributes::Modifier {id:"other:buff".into(),amount:1.0,operation:1}).is_err());
    {let items=shared.items_in(crate::dimension::Dimension::Overworld).lock().unwrap();assert_eq!(items.mobs()[0].vitals.max_health,25.0);assert!((items.mobs()[0].effect_melee_damage(3.0)-3.6).abs()<0.0001);assert_eq!(items.mobs()[1].vitals.max_health,20.0);assert_eq!(items.mobs()[1].effect_melee_damage(3.0),3.0);}
    ctx.remove(uuid,"attack_damage".into(),"hello:buff".into()).unwrap();assert_eq!(shared.items_in(crate::dimension::Dimension::Overworld).lock().unwrap().mobs()[0].effect_melee_damage(3.0),3.0);
}

fn fourlegacy_component()->PathBuf {std::env::var_os("MCSA_FOURLEGACY_COMPONENT").map(PathBuf::from).unwrap_or_else(||Path::new(env!("CARGO_MANIFEST_DIR")).join("tmp/fourlegacy/runtime-bulk-translated/fourlegacy"))}

// Требуется неизменённый JAR, переведённый в указанный каталог; выполняется только в WASI.
#[test]
#[ignore = "нужен tmp/fourlegacy/runtime-bulk-translated/fourlegacy"]
fn fourlegacy_runtime_world_features_use_the_real_component() {
    let source=fourlegacy_component();
    let root=server_root("fourlegacy-world");let folder=root.join("plugins/fourlegacy");std::fs::create_dir_all(folder.join("data")).unwrap();
    for name in ["plugin.toml","plugin.wasm"] {std::fs::copy(source.join(name),folder.join(name)).unwrap();}
    std::fs::write(folder.join("data/config.yml"),"config-version: 2\nworld:\n  chest-loot: 0.0\n  animal-drops: 0.0\n  hostile-buff:\n    enabled: true\n    health-percent: 25\n    damage-percent: 20\n").unwrap();
    let shared=shared();let mut host=Host::new(Arc::clone(&shared),root).unwrap();host.load("fourlegacy").unwrap();
    let (zombie,cow)=(crate::mob::Mob::new(110,crate::mob::Kind::Zombie,(0.0,64.0,0.0)),crate::mob::Mob::new(111,crate::mob::Kind::Cow,(2.0,64.0,0.0)));
    let cow_max=cow.vitals.max_health;
    let (zombie_uuid,cow_uuid)=(crate::network::login::format_uuid(&zombie.uuid),crate::network::login::format_uuid(&cow.uuid));
    {let mut items=shared.items_in(crate::dimension::Dimension::Overworld).lock().unwrap();items.add_mob(zombie);items.add_mob(cow);}
    assert!(host.native_event(2,vec![zombie_uuid]).is_some());assert!(host.is_loaded("fourlegacy"));
    {let items=shared.items_in(crate::dimension::Dimension::Overworld).lock().unwrap();let mob=&items.mobs()[0];assert_eq!((mob.vitals.max_health,mob.vitals.health),(25.0,25.0));assert!((mob.effect_melee_damage(3.0)-3.6).abs()<0.0001);assert_eq!(items.mobs()[1].vitals.max_health,cow_max);}
    let emerald=crate::inventory::Stack::new(crate::blocks::item_named("emerald").unwrap(),64);
    let loot=host.generated_loot(crate::dimension::Dimension::Overworld,(0,64,0),vec![Some(emerald);27]);assert!(host.is_loaded("fourlegacy"));assert!(loot.iter().all(Option::is_none));
    // Та же очередь и применение, что у сундука-вагонетки из генератора шахт.
    let mut cart=crate::minecart::Minecart::new(113,crate::minecart::Kind::Chest,(0.5,64.0,0.5));
    cart.slots=crate::loot::fill(crate::loot::Table::Mineshaft.pools(),cart.slots.len(),&mut crate::loot::Dice::new(42));assert!(cart.slots.iter().any(Option::is_some));
    {let mut items=shared.items_in(crate::dimension::Dimension::Overworld).lock().unwrap();items.plugin_cart_loot.push((cart.entity_id,(0,64,0)));items.add_cart(cart);}
    let mut calls=0;crate::tick::generated_cart_loot(&shared,crate::dimension::Dimension::Overworld,|pos,slots|{calls+=1;host.generated_loot(crate::dimension::Dimension::Overworld,pos,slots)});
    assert_eq!(calls,1);assert!(host.is_loaded("fourlegacy"));{let items=shared.items_in(crate::dimension::Dimension::Overworld).lock().unwrap();assert!(items.carts()[0].slots.iter().all(Option::is_none));assert!(items.plugin_cart_loot.is_empty());}
    let drops=host.entity_death(None,&cow_uuid,false,vec![crate::inventory::Stack::new(crate::blocks::item_named("beef").unwrap(),3)]);assert!(host.is_loaded("fourlegacy"));assert!(drops.is_empty());
    let emerald=crate::inventory::Stack::new(crate::blocks::item_named("emerald").unwrap(),5);let chest=crate::inventory::Stack::new(crate::blocks::item_named("chest").unwrap(),1);
    let mut llama=crate::mob::Mob::new(112,crate::mob::Kind::Llama,(4.0,64.0,0.0));llama.land.chest=true;llama.land.cargo=vec![Some(emerald),None,None];let llama_uuid=crate::network::login::format_uuid(&llama.uuid);shared.items_in(crate::dimension::Dimension::Overworld).lock().unwrap().add_mob(llama);
    let drops=host.entity_death(None,&llama_uuid,false,vec![emerald,chest,crate::inventory::Stack::new(crate::blocks::item_named("leather").unwrap(),2)]);assert!(host.is_loaded("fourlegacy"));assert_eq!(drops,vec![emerald,chest]);
    host.unload("fourlegacy").unwrap();
}

#[test]
fn player_health_uses_the_projected_maximum_within_the_same_callback() {
    use super::api::mcsa::api::{attributes::Host as _,player::Host as _};
    let root=server_root("projected-max-health");assert!(install(&root,"plugins","hello","hello",""));let shared=shared();java_info(&shared);
    let mut host=Host::new(Arc::clone(&shared),root).unwrap();host.load("hello").unwrap();let ctx=host.loaded[0].store.data_mut();let uuid=crate::network::login::format_uuid(&[1;16]);
    ctx.set_base(uuid.clone(),"max_health".into(),100.0).unwrap();
    // Подключение успело опубликовать устаревший снимок посреди обработчика.
    shared.players.lock().unwrap().ui.info.get_mut(&[1;16]).unwrap().max_health=16.0;
    ctx.set_health(uuid.clone(),100.0).unwrap();assert!(ctx.set_health(uuid.clone(),101.0).is_err());
    assert_eq!(shared.players.lock().unwrap().ui.info[&[1;16]].health,100.0);
    ctx.set_base(uuid,"max_health".into(),40.0).unwrap();let players=shared.players.lock().unwrap();assert_eq!((players.ui.info[&[1;16]].health,players.ui.info[&[1;16]].max_health),(40.0,40.0));
}

#[test]
#[ignore = "нужны runtime-bulk-translated и bundled-races.json из проверки владельческого JAR"]
fn fourlegacy_all_default_races_apply_native_attributes() {
    let source=fourlegacy_component();
    let root=server_root("fourlegacy-races");let folder=root.join("plugins/fourlegacy");std::fs::create_dir_all(folder.join("data")).unwrap();
    for name in ["plugin.toml","plugin.wasm"] {std::fs::copy(source.join(name),folder.join(name)).unwrap();}
    std::fs::write(folder.join("data/config.yml"),std::fs::read_to_string(source.join("data/config.yml")).unwrap().replace("teleport-on-select: true","teleport-on-select: false")).unwrap();
    let shared=shared();java_info(&shared);{let mut world=shared.world_in(crate::dimension::Dimension::Overworld).lock().unwrap();for x in -1..=1 {for z in -1..=1 {world.ensure(x,z);}}world.set_block_silently(0,69,0,crate::blocks::state_by_name("stone").unwrap());}
    let mut host=Host::new(Arc::clone(&shared),root).unwrap();host.load("fourlegacy").unwrap();let mut native=crate::attributes::Attributes::player();
    let source=Path::new(env!("CARGO_MANIFEST_DIR")).join("tmp/fourlegacy/bundled-races.json");let races:serde_json::Value=serde_json::from_str(&std::fs::read_to_string(source).unwrap()).unwrap();let races=races.as_array().unwrap();assert_eq!(races.len(),35);
    for _round in 0..3 {for race in races {
        let started=std::time::Instant::now();let name=race["id"].as_str().unwrap();assert!(host.run_command(console(),"fl",&["setrace".into(),"Первый".into(),name.into()]).unwrap().0);assert!(host.is_loaded("fourlegacy"),"{name}");
        for (key,value) in race["attributes"].as_object().unwrap() {
            let id=crate::attributes::by_name(key).unwrap();let projected=crate::commands_world::plugin_attribute(&shared,&[1;16],id).unwrap().value();assert!((projected-value.as_f64().unwrap()).abs()<0.000001,"{name}.{key}: {projected}, expected {value}");
        }
        for order in shared.players.lock().unwrap().take_orders(&[1;16]) {if let crate::players::Order::Attribute(edit)=order {crate::commands_world::apply_attribute_edit(&mut native,&edit);crate::commands_world::finish_attribute_edit(&shared,&[1;16],&native);}}
        println!("PASS: native race attributes {name}; fuel={}; elapsed_us={}",super::host::PLUGIN_LIMITS.fuel-host.loaded[0].store.get_fuel().unwrap(),started.elapsed().as_micros());
    }}
    host.unload("fourlegacy").unwrap();
}

#[test]
fn block_cube_reads_do_not_generate_missing_chunks_and_return_fresh_state() {
    use super::api::mcsa::api::{types::BlockPos,world::Host as _};
    let root=server_root("block-cube");assert!(install(&root,"plugins","hello","hello",""));let shared=shared();
    {let mut world=shared.world_in(crate::dimension::Dimension::Overworld).lock().unwrap();world.ensure(0,0);world.set_block_silently(0,64,0,crate::blocks::state_by_name("brewing_stand").unwrap());}
    let mut host=Host::new(Arc::clone(&shared),root).unwrap();host.load("hello").unwrap();let ctx=host.loaded[0].store.data_mut();
    let start=||BlockPos {dimension:super::api::mcsa::api::types::Dimension::Overworld,x:-1,y:64,z:0};let before=ctx.block_cube(start()).unwrap();assert_eq!(before.len(),512);assert!(before[0].is_empty());assert_eq!(before[64],"minecraft:brewing_stand");
    ctx.set_block(BlockPos {x:0,..start()},"minecraft:stone".into()).unwrap();assert_eq!(ctx.block_cube(start()).unwrap()[64],"minecraft:stone");assert_eq!(before[64],"minecraft:brewing_stand");
    assert!(ctx.block_cube(BlockPos {x:i32::MAX,..start()}).is_err());assert!(ctx.block_cube(BlockPos {y:2041,..start()}).is_err());assert!(!shared.world_in(crate::dimension::Dimension::Overworld).lock().unwrap().has_chunk(-1,0));
}

#[test]
#[ignore = "нужен tmp/fourlegacy/runtime-bulk-translated/fourlegacy"]
fn fourlegacy_default_human_menu_stays_within_callback_limits() {
    let source=fourlegacy_component();let root=server_root("fourlegacy-menu");let folder=root.join("plugins/fourlegacy");std::fs::create_dir_all(folder.join("data")).unwrap();
    for name in ["plugin.toml","plugin.wasm"] {std::fs::copy(source.join(name),folder.join(name)).unwrap();}
    std::fs::write(folder.join("data/config.yml"),std::fs::read_to_string(source.join("data/config.yml")).unwrap().replace("teleport-on-select: true","teleport-on-select: false")).unwrap();
    let shared=shared();java_info(&shared);let mut host=Host::new(Arc::clone(&shared),root).unwrap();host.load("fourlegacy").unwrap();
    assert!(host.run_command(console(),"fl",&["setclan".into(),"Первый".into(),"humans".into()]).unwrap().0);assert!(host.is_loaded("fourlegacy"));
    assert!(!host.loaded[0].store.data().chests.viewers.is_empty());host.unload("fourlegacy").unwrap();
}

#[test]
fn player_attributes_do_not_wait_for_mob_tick_locks() {
    let shared=shared();java_info(&shared);let worker_shared=Arc::clone(&shared);
    let locked=shared.items_in(crate::dimension::Dimension::Overworld).lock().unwrap();
    let (send,receive)=std::sync::mpsc::channel();let worker=std::thread::spawn(move || {
        let edit=crate::commands_world::AttributeEdit::SetBase {attribute:crate::attributes::MAX_HEALTH,value:40.0};
        crate::commands_world::plugin_attribute_edit(&worker_shared,&[1;16],edit).unwrap();
        send.send(crate::commands_world::plugin_attribute(&worker_shared,&[1;16],crate::attributes::MAX_HEALTH).unwrap().value()).unwrap();
    });
    let result=receive.recv_timeout(std::time::Duration::from_secs(1));drop(locked);worker.join().unwrap();assert_eq!(result.unwrap(),40.0);
}

#[test]
fn plugin_block_reads_and_teleports_load_only_the_target_chunk() {
    use super::api::mcsa::api::{world::Host as _,player::Host as _};
    let root=server_root("unloaded-teleport");assert!(install(&root,"plugins","hello","hello",""));let shared=shared();
    let mut host=Host::new(Arc::clone(&shared),root).unwrap();host.load("hello").unwrap();let ctx=host.loaded[0].store.data_mut();
    let at=wit::Location {dimension:wit::Dimension::Nether,x:-800.5,y:70.0,z:1600.5,yaw:Some(10.0),pitch:Some(20.0)};
    assert!(ctx.teleport(crate::network::login::format_uuid(&[1;16]),at));
    {let world=shared.world_in(crate::dimension::Dimension::Nether).lock().unwrap();assert!(world.has_chunk(-51,100));assert!(!world.has_chunk(-50,100));}
    assert!(matches!(shared.players.lock().unwrap().take_orders(&[1;16]).first(),Some(crate::players::Order::ChangeDimension {dimension:crate::dimension::Dimension::Nether,..})));
    let pos=||wit::BlockPos {dimension:wit::Dimension::Nether,x:3200,y:64,z:-3201};
    assert!(ctx.get_block(pos()).is_some());assert!(ctx.block_details(pos()).is_ok());assert!(ctx.highest_block(wit::Dimension::Nether,3200,-3201).is_ok());
    assert!(ctx.get_block(wit::BlockPos {x:i32::MAX,..pos()}).is_none());
    assert!(ctx.highest_block(wit::Dimension::Nether,i32::MIN,0).is_err());
}

#[test]
#[ignore = "нужен переведённый FourLegacy с исправленным владением входов генерации"]
fn fourlegacy_population_releases_canonical_inputs_between_chunks() {
    let source=fourlegacy_component();let root=server_root("fourlegacy-population-memory");let folder=root.join("plugins/fourlegacy");std::fs::create_dir_all(folder.join("data")).unwrap();
    for name in ["plugin.toml","plugin.wasm"] {std::fs::copy(source.join(name),folder.join(name)).unwrap();}
    std::fs::write(folder.join("data/config.yml"),"config-version: 2\nworld:\n  ore-generation: 1.0\n").unwrap();
    let shared=shared();let mut host=Host::new(shared,root).unwrap();host.load("fourlegacy").unwrap();
    let mut chunk=crate::world::Chunk::new();
    chunk.apply_population(crate::gameplay_catalog::Catalog::new(crate::gameplay_catalog::Profile::Java26_1_2), (0..32768).step_by(2).map(|i|format!("{i} netherrack")).collect()).unwrap();
    // Одни входные runs заняли бы свыше 32 МиБ за этот проход без free.
    for x in 0..160 {
        host.populate(crate::dimension::Dimension::Nether,x,0,123,chunk.clone());
        assert!(host.is_loaded("fourlegacy"),"Компонент выгружен на чанке {x}");
    }
    host.unload("fourlegacy").unwrap();
}

#[test]
#[ignore = "нужен переведённый FourLegacy"]
fn fourlegacy_queued_entity_events_discard_retired_sources() {
    let source=fourlegacy_component();let root=server_root("fourlegacy-retired-events");let folder=root.join("plugins/fourlegacy");std::fs::create_dir_all(folder.join("data")).unwrap();
    for name in ["plugin.toml","plugin.wasm"] {std::fs::copy(source.join(name),folder.join(name)).unwrap();}
    let shared=shared();let mut host=Host::new(shared,root).unwrap();host.load("fourlegacy").unwrap();
    let retired=crate::network::login::format_uuid(&[99;16]);
    for (kind,fields) in [(1,vec!["1".into(),retired.clone()]),(2,vec![retired.clone()]),(4,vec![retired.clone(),String::new()]),(11,vec![retired])] {
        assert!(host.native_event(kind,fields).is_some());assert!(host.is_loaded("fourlegacy"));
    }
    host.unload("fourlegacy").unwrap();
}

/// Реальный Java-компонент меняет native Stack через WIT и очередь SetSlot.
#[test]
#[ignore = "нужен переведённый fixtures/enchantments в tmp/java-test/plugins/java-enchantments"]
fn translated_bukkit_enchantment_removal_reaches_native_inventory() {
    let root = server_root("java-enchantments");
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("tmp/java-test/plugins/java-enchantments");
    let folder = root.join("plugins/java-enchantments");
    std::fs::create_dir_all(folder.join("data")).unwrap();
    for file in ["plugin.toml", "plugin.wasm"] {
        std::fs::copy(source.join(file), folder.join(file)).unwrap();
    }
    let shared = shared();
    java_info(&shared);
    let item = crate::blocks::item_named("diamond_sword").unwrap();
    let mut data = crate::stackdata::Data {
        damage: 9,
        name: Some("Keep".into()),
        unbreakable: true,
        plugin_meta: Some(r#"{"name":{"text":"Keep"},"lore":[{"text":"Lore"}],"pdc":{"java-enchantments:probe":{"type":"string","value":"keep"}}}"#.into()),
        ..Default::default()
    };
    data.set_enchant(crate::stackdata::enchantment_number("sharpness").unwrap(), 3);
    data.set_enchant(crate::stackdata::enchantment_number("unbreaking").unwrap(), 2);
    {
        let mut players = shared.players.lock().unwrap();
        let inventory = &mut players.ui.info.get_mut(&[1;16]).unwrap().inventory;
        inventory.resize(46, None);
        inventory[36] = Some(crate::inventory::Stack::new(item, 1).with_extras(data));
    }
    let mut host = Host::new(Arc::clone(&shared), root).unwrap();
    host.load("java-enchantments").unwrap();
    assert!(shared.players.lock().unwrap().take_orders(&[1;16]).is_empty());
    let assert_phase = |sharpness, unbreaking, message: &str, changed: bool| {
        let mut players = shared.players.lock().unwrap();
        let actual = players.ui.info[&[1;16]].inventory[36].unwrap();
        assert_eq!((actual.item, actual.count), (item, 1));
        let extras = actual.extras();
        assert_eq!((extras.level("sharpness"), extras.level("unbreaking")), (sharpness, unbreaking));
        assert_eq!(extras.damage, 9);
        assert_eq!(extras.name.as_deref(), Some("Keep"));
        assert!(extras.unbreakable, "неизвестный Java-метаданным native компонент сохранён");
        let metadata: serde_json::Value = serde_json::from_str(extras.plugin_meta.as_deref().unwrap()).unwrap();
        assert_eq!(metadata["name"], serde_json::json!({"text":"Keep"}));
        assert_eq!(metadata["lore"], serde_json::json!([{"text":"Lore"}]));
        assert_eq!(metadata["pdc"], serde_json::json!({"java-enchantments:probe":{"type":"string","value":"keep"}}));
        if unbreaking == 0 { assert!(extras.enchants.is_empty() && metadata.get("enchants").is_none()); }
        let orders = players.take_orders(&[1;16]);
        let writes: Vec<_> = orders.iter().filter_map(|order| match order {
            crate::players::Order::SetSlot { slot, stack } => Some((*slot, *stack)),
            _ => None,
        }).collect();
        if changed { assert_eq!(writes, [(36, Some(actual))]); } else { assert!(writes.is_empty()); }
        let messages: Vec<_> = orders.into_iter().filter_map(|order| match order {
            crate::players::Order::Message { component } => Some(component),
            _ => None,
        }).collect();
        assert_eq!(messages, [crate::network::nbt::text_component(message)]);
    };
    let sender = wit::Sender { kind: wit::SenderKind::Player, uuid: Some(crate::network::login::format_uuid(&[1;16])), name: "Первый".into() };
    for (phase, message, unbreaking, changed) in [
        ("direct", "Removed stack 3; repeat 0", 2, true),
        ("meta", "Removed meta true; repeat false", 0, true),
        ("absent", "Absent enchantments unchanged", 0, false),
    ] {
        assert!(host.run_command(sender.clone(), "enchantprobe", &[phase.into()]).unwrap().0);
        assert!(host.is_loaded("java-enchantments"));
        assert_phase(0, unbreaking, message, changed);
    }
    host.unload("java-enchantments").unwrap();
    assert!(host.is_empty());
    assert!(host.command_level("enchantprobe").is_none());
}

/// Legacy baseline: фиксирует старый ABI, НЕ заявляет соответствие глобальному Bukkit-порядку.
#[test]
#[ignore = "нужны два legacy priority fixture в tmp/java-priority-baseline/plugins"]
fn translated_bukkit_legacy_priority_baseline() {
    use std::io::Write as _;
    let spec: serde_json::Value = serde_json::from_str(include_str!("../../tools/plugin-translator/fixtures/priority-expected.json")).unwrap();
    let cohorts = spec["cohorts"].as_array().unwrap();
    assert_eq!(cohorts.len(), 12);
    let mut labels = std::collections::BTreeSet::new();
    for cohort in cohorts {
        for reference in ["source_predicted_legacy", "public_contract"] {
            for label in cohort[reference]["trace"].as_array().unwrap() {
                labels.insert(label.as_str().unwrap().to_string());
            }
        }
    }
    let capture_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tmp/java-priority-baseline/capture");
    std::fs::create_dir_all(&capture_dir).unwrap();
    let mut recorded = Vec::new();
    let mut public_mismatches = 0;
    let mut verdict_mismatches = 0;
    for order in [&["a", "b"][..], &["b", "a"][..], &["a"][..], &["b"][..]] {
        let root = server_root(&format!("priority-{}", order.join("-")));
        for letter in order {
            let name = format!("java-priority-{letter}");
            let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("tmp/java-priority-baseline/plugins").join(&name);
            let folder = root.join("plugins").join(&name);
            std::fs::create_dir_all(folder.join("data")).unwrap();
            for file in ["plugin.toml", "plugin.wasm"] {
                std::fs::copy(source.join(file), folder.join(file)).unwrap();
            }
        }
        let shared = shared();
        java_info(&shared);
        let mut host = Host::new(Arc::clone(&shared), root).unwrap();
        for letter in order { host.load(&format!("java-priority-{letter}")).unwrap(); }
        let sender = wit::Sender { kind: wit::SenderKind::Player, uuid: Some(crate::network::login::format_uuid(&[1;16])), name: "Первый".into() };
        for mode in ["order", "cancel", "uncancel"] {
            let name = format!("{}-{mode}", order.join("-"));
            let reference = cohorts.iter().find(|cohort| cohort["name"].as_str() == Some(name.as_str())).unwrap();
            for letter in order {
                let result = host.run_command(sender.clone(), &format!("priority{letter}"), &[mode.into()]).unwrap();
                let messages: Vec<_> = shared.players.lock().unwrap().take_orders(&[1;16]).into_iter().filter_map(|order| match order {
                    crate::players::Order::Message { component } => Some(component),
                    _ => None,
                }).collect();
                assert!(result.0, "fixture mode command failed: {name}/{letter}");
                assert_eq!(messages, [crate::network::nbt::text_component(&format!("mode {} {mode}", letter.to_ascii_uppercase()))]);
            }
            let verdict = match host.block_break(&view(), &wit::BlockPos { dimension: wit::Dimension::Overworld, x: 3, y: 70, z: 0 }, "minecraft:stone") {
                Verdict::Allow => "allow",
                Verdict::Deny => "deny",
            };
            assert_eq!(host.loaded.len(), order.len());
            let messages: Vec<_> = shared.players.lock().unwrap().take_orders(&[1;16]).into_iter().filter_map(|order| match order {
                crate::players::Order::Message { component } => Some(component),
                _ => None,
            }).collect();
            let raw: Vec<String> = messages.iter().map(|bytes| bytes.iter().map(|byte| format!("{byte:02x}")).collect()).collect();
            let trace: Vec<String> = messages.iter().zip(&raw).map(|(component, hex)| {
                labels.iter().find(|label| component == &crate::network::nbt::text_component(label.as_str())).cloned().unwrap_or_else(|| format!("<unknown NBT {hex}>"))
            }).collect();
            let public_match = serde_json::json!(&trace) == reference["public_contract"]["trace"] && verdict == reference["public_contract"]["verdict"].as_str().unwrap();
            if !public_match { public_mismatches += 1; }
            if verdict != reference["public_contract"]["verdict"].as_str().unwrap() { verdict_mismatches += 1; }
            let row = serde_json::json!({"name":&name,"load_order":order,"mode":mode,"trace":&trace,"verdict":verdict,"raw_message_nbt_hex":&raw,"public_contract_match":public_match});
            println!("PRIORITY_LEGACY_BASELINE {row}");
            let mut file = std::fs::OpenOptions::new().write(true).create_new(true).open(capture_dir.join(format!("{}-{}.json", name, std::process::id()))).unwrap();
            writeln!(file, "{}", serde_json::to_string_pretty(&row).unwrap()).unwrap();
            recorded.push(row.clone());
            assert_eq!(row["trace"], reference["source_predicted_legacy"]["trace"], "неожиданная legacy последовательность: {name}");
            assert_eq!(row["verdict"], reference["source_predicted_legacy"]["verdict"]);
            assert_eq!(public_match, reference["expected_contract_match"].as_bool().unwrap(), "legacy baseline не является Bukkit conformance");
        }
        host.unload_all();
        assert!(host.is_empty());
    }
    assert_eq!((recorded.len(), public_mismatches, verdict_mismatches), (12, 6, 2));
    let output = serde_json::json!({"baseline_kind":"legacy-current-not-public-conformance","wasm_rust_runtime_executed":true,"cohorts":recorded,"public_contract_mismatches":public_mismatches,"public_verdict_mismatches":verdict_mismatches});
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("tmp/java-priority-baseline/legacy-capture-{}.json", std::process::id()));
    let mut file = std::fs::OpenOptions::new().write(true).create_new(true).open(&path).unwrap();
    writeln!(file, "{}", serde_json::to_string_pretty(&output).unwrap()).unwrap();
    println!("PRIORITY_CAPTURE {}", path.display());
}

include!("priority_tests.rs");

include!("place_priority_tests.rs");

include!("bossbar_tests.rs");

// Собственный ModSDK: проверка через существующий Host, только в тестах.
include!(concat!(env!("CARGO_MANIFEST_DIR"), "/tools/mod-translator/host_tests.rs"));
