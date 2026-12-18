// Команда `/plugman`: управление плагинами на ходу.
//
//   /plugman list                  — что загружено и что лежит на диске
//   /plugman info <имя>            — сведения о плагине и его команды
//   /plugman load <имя>            — загрузить
//   /plugman unload <имя>          — выгрузить
//   /plugman stats                 — сколько плагины тратят времени
//   /plugman reload <имя|all>      — выгрузить и загрузить заново
//
// Только консоль и операторы высшего уровня: плагин — это чужой код.

use super::enabled::with_host_always as enabled_with;
use super::{Answer, Source, command_answer};
use crate::shared::Shared;

/// Через очередь передаём только личность отправителя. Его права
/// проверяются и перед постановкой запроса, и на потоке плагинов.
#[derive(Clone, Copy)]
pub(super) enum Manager {
    Console,
    Player([u8; 16]),
}

impl Manager {
    pub(super) fn allowed(self, shared: &Shared) -> bool {
        match self {
            Self::Console => true,
            Self::Player(uuid) => super::player_level(shared, &uuid) == crate::ops::HIGHEST_LEVEL as u8,
        }
    }
}

const USAGE: &str = "Плагины: /plugman list | info <имя> | stats | load <имя> | unload <имя> | reload <имя|all>";

pub fn run(args: &[String], source: &Source, shared: &Shared) -> Answer {
    let manager = match source {
        Source::Console => Manager::Console,
        Source::Player { uuid, .. } => Manager::Player(*uuid),
        Source::Block { .. } => return command_answer(false, "На это у тебя нет прав".into()),
    };
    if !manager.allowed(shared) {
        return command_answer(false, "На это у тебя нет прав".into());
    }

    let Some(sub) = args.first().map(|word| word.to_ascii_lowercase()) else {
        return command_answer(false, USAGE.into());
    };

    let name: Option<String> = args.get(1).cloned();

    let reply = enabled_with(manager, move |host| match (sub.as_str(), name.as_deref()) {
        ("list" | "ls", _) => list(host),
        ("stats", _) => Ok(stats(host)),
        ("info", Some(name)) => info(host, name),
        ("load", Some(name)) => host.load(name).map(|summary| format!("Загружен {summary}")),
        ("unload", Some(name)) => host.unload(name),
        ("reload", Some("all")) => {
            let names: Vec<String> = host.loaded.iter().map(|plugin| plugin.manifest.name.clone())
                .chain(host.jars.iter().map(|j| j.info().name.clone())).collect();
            let mut done = 0;
            let mut errors = Vec::new();

            for name in names {
                // Уже перезагруженный вместе с основой пропускаем.
                if !host.is_loaded(&name) {
                    continue;
                }

                match host.reload(&name) {
                    Ok(_) => done += 1,
                    Err(error) => errors.push(error),
                }
            }

            if errors.is_empty() { Ok(format!("Перезагружено плагинов: {done}")) } else { Err(errors.join("; ")) }
        }
        ("reload", Some(name)) => host.reload(name).map(|text| format!("Плагин {text}")),
        ("info" | "load" | "unload" | "reload", None) => Err(USAGE.to_string()),
        _ => Err(USAGE.to_string()),
    });

    match reply {
        None => command_answer(false, "Плагины не запущены".into()),
        Some(Err(text)) | Some(Ok(Err(text))) => command_answer(false, format!("Не вышло: {text}")),
        Some(Ok(Ok(text))) => Answer::saying(text),
    }
}

fn list(host: &super::host::Host) -> Result<String, String> {
    let on_disk = host.available();
    let loaded: Vec<String> = host
        .loaded
        .iter()
        .map(|plugin| format!("{} {}{}", plugin.manifest.name, plugin.manifest.version, if plugin.trusted { " (модуль)" } else { "" }))
        .chain(host.jars.iter().map(|j| j.summary()))
        .collect();
    let idle: Vec<String> = on_disk.into_iter().filter(|(name, _)| !host.is_loaded(name)).map(|(name, _)| name)
        .chain(host.idle_jars()).collect();

    let mut text = format!("Загружено ({}): {}", loaded.len(), if loaded.is_empty() { "нет".to_string() } else { loaded.join(", ") });

    let libraries = host.library_names();
    if !libraries.is_empty() {
        text.push_str(&format!("\nБиблиотеки Fabric без точки запуска ({}): {}", libraries.len(), libraries.join(", ")));
    }
    if !idle.is_empty() {
        text.push_str(&format!("\nНа диске, не загружено: {}", idle.join(", ")));
    }

    Ok(text)
}

fn jar_access(level: u8, operator: bool) -> String {
    match (level, operator) {
        (0, false) => "только без прав оператора".into(),
        (_, false) => "команда недоступна".into(),
        _ => format!("уровень {level}"),
    }
}

fn info(host: &super::host::Host, name: &str) -> Result<String, String> {
    if let Some(j) = host.jars.iter().find(|j| j.info().name.eq_ignore_ascii_case(name)) {
        let mut text = j.summary();
        for command in j.plugin.commands() {
            let access = jar_access(command.level, command.allows(crate::ops::HIGHEST_LEVEL as u8));
            text.push_str(&format!("\n/{} ({access}) — {}", command.name, command.description));
        }
        return Ok(text);
    }
    let plugin = host.loaded.iter().find(|plugin| plugin.manifest.name == name).ok_or_else(|| format!("{name} не загружен"))?;
    let manifest = &plugin.manifest;
    let mut text = format!("{} {} ({})", manifest.name, manifest.version, if plugin.trusted { "модуль" } else { "плагин, песочница" });

    text.push_str(&format!("\nBlockBreakEvent: {}",host.block_break_mode()));
    text.push_str(&format!("\nBlockPlaceEvent: {}",host.block_place_mode()));

    if !manifest.author.is_empty() {
        text.push_str(&format!("\nАвтор: {}", manifest.author));
    }

    if !manifest.description.is_empty() {
        text.push_str(&format!("\n{}", manifest.description));
    }

    if !manifest.dependencies.is_empty() {
        text.push_str(&format!("\nЗависит от: {}", manifest.dependencies.join(", ")));
    }

    for command in &plugin.store.data().commands {
        let usage = if command.usage.is_empty() { format!("/{}", command.name) } else { command.usage.clone() };

        text.push_str(&format!("\n{usage} — {}", command.description));
    }

    Ok(text)
}

fn stats(host: &super::host::Host) -> String {
    let mut text = format!(
        "Такт плагинов: {:.1} мкс в среднем, худший {:.0} мкс (тактов: {})",
        host.tick_stats.average_micros(),
        host.tick_stats.worst as f64 / 1000.0,
        host.tick_stats.calls
    );

    for plugin in &host.loaded {
        text.push_str(&format!(
            "\n{}: вызовов {}, в среднем {:.1} мкс, худший {:.0} мкс",
            plugin.manifest.name,
            plugin.stats.calls,
            plugin.stats.average_micros(),
            plugin.stats.worst as f64 / 1000.0
        ));
    }

    for jar in &host.jars {
        text.push_str(&format!(
            "\n{} (JAR): вызовов {}, в среднем {:.1} мкс, худший {:.1} мкс",
            jar.info().name, jar.stats.calls, jar.stats.average_micros(), jar.stats.worst as f64 / 1000.0
        ));
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn jar_info_distinguishes_non_operator_only_and_disabled_commands() {
        assert_eq!(jar_access(0, true), "уровень 0");
        assert_eq!(jar_access(2, true), "уровень 2");
        assert_eq!(jar_access(4, true), "уровень 4");
        assert_eq!(jar_access(0, false), "только без прав оператора");
        assert_eq!(jar_access(4, false), "команда недоступна");
    }

    #[test]
    fn denied_management_is_a_failure_even_for_execute_store() {
        use crate::world::World;
        use std::path::{Path, PathBuf};

        let shared = Shared::new(World::in_memory(), World::in_memory(), PathBuf::new(), PathBuf::new(),
            Default::default(), crate::ops::Ops::open(Path::new("")), crate::skins::Settings::default());
        let player = Source::Player { name: "Console".into(), uuid: [1; 16] };
        let block = Source::Block { x: 0, y: 0, z: 0, dimension: Default::default(), name: "Console".into() };
        for source in [&player, &block] {
            let answer = crate::commands::run("PlUgMaN reload all", source, &shared);
            assert_eq!(answer.result, None);
            assert!(answer.reply.contains("нет прав"));
        }
        let console = |line: &str| crate::commands::run(line, &Source::Console, &shared);
        assert!(console("scoreboard objectives add access dummy").result.is_some());
        assert_eq!(console("scoreboard players set probe access 1").result, Some(1));
        let answer = crate::commands::run("execute store success score probe access run plugman list", &block, &shared);
        assert_eq!(answer.result, None);
        assert!(answer.reply.contains("нет прав"));
        assert_eq!(console("scoreboard players get probe access").result, Some(0));
    }
}
