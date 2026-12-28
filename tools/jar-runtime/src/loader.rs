//! Классы одного расширения вместе с объявленными библиотеками образуют
//! одну программу. Вложенные архивы читаем по одному, только из памяти.
use std::collections::BTreeMap;

use crate::class::{self, Class};
use crate::descriptor::{self, Descriptor};
use crate::runtime::JAVA_PLUGIN;
use crate::{Jar, Kind, MAX_CLASS, MAX_CLASSES, MAX_CODE, MAX_ENTRIES, Result, Text, archive, resource};

const MAX_LIBRARY_BYTES: usize = 4 * 1024 * 1024;
const MAX_OPS: usize = 65_536;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Mode { Metadata, Translate }

struct Source<'a> {
    library: Option<&'a str>,
    bytes: Vec<u8>,
}

fn safe_path(path: &str) -> bool {
    path.len() <= 512 && !path.contains(['\\', ':']) && !path.chars().any(char::is_control)
        && path.split('/').all(|part| !matches!(part, "" | "." | ".."))
}

pub(super) fn class_path(path: &str) -> Result<()> {
    if !safe_path(path) || path.contains("..")
        || ["META-INF/", "java/", "javax/", "jdk/", "sun/", "net/minecraft/", "net/fabricmc/",
            "org/bukkit/", "org/slf4j/", "ru/mcsa/modapi/", "com/mojang/"]
            .iter().any(|prefix| path.starts_with(prefix)) {
        return Err("переопределение API или недопустимое имя класса".into());
    }
    Ok(())
}

// Сначала проверяем пути, чтобы не зависеть от порядка классов в каталоге ZIP.
// Библиотеки содержат только классы и обычный манифест. Рекурсии нет.
fn collect<'a>(jar: &mut Jar<'_>, library: Option<&'a str>, mode: Mode,
               sources: &mut BTreeMap<String, Source<'a>>, left: &mut usize) -> Result<()> {
    if library.is_some() && ["fabric.mod.json", "quilt.mod.json", "plugin.yml", "paper-plugin.yml",
        "META-INF/mods.toml", "META-INF/neoforge.mods.toml"].iter().any(|path| jar.index_for_name(path).is_some()) {
        return Err("вложенные моды и плагины не поддерживаются, ожидается библиотека Java".into());
    }
    let mut paths = Vec::new();
    for path in jar.file_names() {
        if path.ends_with(".class") {
            class_path(path)?;
            if sources.len() + paths.len() >= MAX_CLASSES { return Err("ожидается 1–128 классов".into()); }
            if sources.contains_key(path) { return Err(format!("повтор класса ({path})")); }
            paths.push(path.to_owned());
        } else if library.is_some() && path != "META-INF/MANIFEST.MF"
            && !path.strip_suffix('/').is_some_and(safe_path) {
            return Err("неподдерживаемая запись библиотеки Java, разрешены только классы и манифест".into());
        }
    }
    if library.is_some() && paths.is_empty() { return Err("нет классов в библиотеке Java".into()); }
    for path in paths {
        let bytes = if mode == Mode::Translate {
            let bytes = resource(jar, &path, (*left).min(MAX_CLASS))?;
            *left -= bytes.len();
            bytes
        } else {
            Vec::new()
        };
        sources.insert(path, Source { library, bytes });
    }
    Ok(())
}

pub(crate) fn read(kind: Kind, bytes: &[u8], mode: Mode, available: &crate::Libraries)
    -> Result<(Descriptor, BTreeMap<Text, Class>)> {
    let mut jar = crate::root_archive(bytes, kind)?;
    let mut required = Vec::new();
    let (mut descriptor, libraries) = descriptor::read(&mut jar, kind, available, &mut required)?;
    // По одному описанию нельзя отличить наблюдателя от отменяющего внедрения.
    let mode = if descriptor.observer_classes.is_empty() { mode } else { Mode::Translate };
    let mut classes = BTreeMap::new();
    if mode == Mode::Metadata && libraries.is_empty() { return Ok((descriptor, classes)); }
    let mut sources = BTreeMap::new();
    let mut code_left = MAX_CODE;
    collect(&mut jar, None, mode, &mut sources, &mut code_left)?;
    // У групп с библиотеками прежний общий предел. Большой одиночный
    // архив не получает дополнительного места для вложенных записей.
    let mut entries_left = MAX_ENTRIES.saturating_sub(jar.len());
    let mut bytes_left = MAX_LIBRARY_BYTES;
    for name in &libraries {
        let context = |e: String| format!("jars {name} ({e})");
        let data = resource(&mut jar, name, bytes_left).map_err(context)?;
        bytes_left -= data.len();
        let mut child = archive(&data, entries_left).map_err(context)?;
        entries_left -= child.len();
        collect(&mut child, Some(name), mode, &mut sources, &mut code_left).map_err(context)?;
    }
    for (entry, _) in &descriptor.entries {
        if sources.get(&format!("{entry}.class")).is_some_and(|s| s.library.is_some()) {
            return Err(format!("точка входа {entry} должна находиться в основном JAR"));
        }
    }
    if mode == Mode::Metadata { return Ok((descriptor, classes)); }
    if sources.is_empty() { return Err("ожидается 1–128 классов".into()); }
    let mut ops = MAX_OPS;
    let mut hooks: BTreeMap<_, Vec<_>> = descriptor.observer_classes.iter()
        .map(|owner| (owner.as_str(), Vec::new())).collect();
    for (path, source) in sources {
        let owner = path.strip_suffix(".class").ok_or("неверный путь класса")?;
        let class = if let Some(methods) = hooks.get_mut(owner) {
            if source.library.is_some() { return Err("Mixin должен находиться в основном JAR".into()); }
            class::parse_observer(&source.bytes, owner, &mut ops, methods)
                .map_err(|e| format!("требует Mixin на сервере: {path} ({e})"))?
        } else { class::parse(&source.bytes, &mut ops).map_err(|e| format!("{path} ({e})"))? };
        crate::api::fabric::validate_listeners(&class)?;
        if !matches!(class.parent.as_ref(), "java/lang/Object" | JAVA_PLUGIN) {
            return Err(format!("неподдерживаемый родитель {}", class.parent));
        }
        if let Some(name) = source.library
            && (class.parent.as_ref() == JAVA_PLUGIN || class.interfaces.iter().any(|i| matches!(i.as_ref(),
                "net/fabricmc/api/ModInitializer" | "net/fabricmc/api/DedicatedServerModInitializer"
                | "net/fabricmc/api/ClientModInitializer" | "ru/mcsa/modapi/Mod"))) {
            return Err(format!("точка входа мода или плагина в библиотеке {name} ({path})"));
        }
        if path.strip_suffix(".class") != Some(class.name.as_ref()) || classes.insert(class.name.clone(), class).is_some() {
            return Err(format!("имя класса не совпадает с путём или повторяется ({path})"));
        }
    }
    if !required.is_empty() {
        let limits = crate::library::Limits { entries_left, bytes_left, code_left, ops };
        available.link(&required, &mut classes, limits)?;
    }
    // Регистрация следует порядку объявлений, а не сортировке путей в sources.
    for owner in &descriptor.observer_classes {
        let methods = hooks.get_mut(owner.as_str()).filter(|v| !v.is_empty())
            .ok_or_else(|| format!("не найден наблюдатель Mixin {owner}"))?;
        descriptor.observers.append(methods);
    }
    // Обычный код не должен создавать экземпляр Mixin или вызывать его
    // обработчики в обход порядка фаз. Проверяем также подключённые библиотеки.
    if !hooks.is_empty() {
        use crate::translate::Op;
        for op in classes.values().flat_map(|c| &c.methods).flat_map(|m| &m.ops) {
            let target = match op {
                Op::New(name) | Op::Cast(name) | Op::InstanceOf(name) | Op::GuestArrayNew(name)
                    | Op::Const(class::Literal::Class(name)) => name,
                Op::Call(call) | Op::DelegateRecord(call) => &call.member.owner,
                Op::Lambda(site) => &site.target.member.owner,
                Op::Field { key, .. } => &key.owner,
                _ => continue,
            };
            if hooks.contains_key(target.as_ref()) { return Err("прямое обращение к классу Mixin".into()); }
        }
    }
    Ok((descriptor, classes))
}
