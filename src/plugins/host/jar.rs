//! JAR живут в том же последовательном потоке, что и компоненты WASM.
//! Расширение получает только значения. Его ответы поступают в ядро после
//! успешного завершения обработчика и проверки всего набора команд.
use std::collections::BTreeSet;
use std::fs;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::time::Instant;

use mcsa_jar::{Action, Actor, ActorKind, Block, BukkitEvent, Dispatch, FabricMod, FabricPhase, FabricStartup,
    Info, Kind, Output, Plugin, Priority, TickPart};

use super::{Crash, Host, InsideGuard, Outcome, PLUGINS_DIR, PlayerView, Stats, Verdict};
use crate::plugins::api::{self, mcsa::api::types as wit};
use crate::{log_info, log_warn};

mod jvm;

pub(crate) const MODS_DIR: &str = "mods";
const LIMIT: usize = 64;

// Тип исполнителя задаёт источник команды, а уровень прав приходит от
// исходного отправителя. При /execute as это могут быть разные участники.
fn command_actor(from: wit::Sender, level: u8) -> Option<Actor> {
    let kind = match (from.kind, from.uuid) {
        (wit::SenderKind::Console, None) => ActorKind::Console,
        (wit::SenderKind::CommandBlock, None) => ActorKind::CommandBlock,
        (wit::SenderKind::Player, Some(id)) if api::parse_uuid(&id).is_some() => ActorKind::Player(id),
        _ => return None,
    };
    Some(Actor { name: from.name, kind, level })
}

#[test]
fn jar_senders_distinguish_block_console_and_player_even_with_identical_authority() {
    let id = crate::network::login::format_uuid(&[3; 16]);
    let actor = |kind, uuid| command_actor(wit::Sender { kind, uuid, name: "Console".into() }, 2);
    for (sender, uuid, want) in [
        (wit::SenderKind::Console, None, ActorKind::Console),
        (wit::SenderKind::CommandBlock, None, ActorKind::CommandBlock),
        (wit::SenderKind::Player, Some(id.clone()), ActorKind::Player(id.clone())),
    ] {
        let got = actor(sender, uuid).unwrap();
        assert_eq!(got.kind, want);
        assert_eq!(got.level, 2);
    }
    assert!(actor(wit::SenderKind::Player, None).is_none());
    assert!(actor(wit::SenderKind::Player, Some("bad".into())).is_none());
    assert!(actor(wit::SenderKind::Console, Some(id.clone())).is_none());
    assert!(actor(wit::SenderKind::CommandBlock, Some(id)).is_none());
}

#[derive(Clone)]
struct Candidate {
    kind: Kind,
    // У вложенного мода это только ключ в реестре. На диске открываем
    // исключительно внешний файл, даже при ручной перезагрузке.
    path: PathBuf,
    origin: Origin,
}

#[derive(Clone)]
enum Origin {
    Disk,
    Rejected(String),
    Nested { outer: PathBuf, member: String, snapshot: Option<std::sync::Arc<Vec<u8>>> },
}

impl Candidate {
    fn label(&self) -> String {
        let filename = |p: &Path| p.file_name().unwrap_or_default().to_string_lossy().chars()
            .filter(|c| !c.is_control()).collect::<String>();
        match &self.origin {
            Origin::Nested { outer, member, .. } => format!("{}!/{member}", filename(outer)),
            _ => filename(&self.path),
        }
    }

    fn bytes(&self) -> Result<Vec<u8>, String> {
        match &self.origin {
            Origin::Disk => Self::read_file(&self.path, self.kind),
            Origin::Rejected(error) => Err(error.clone()),
            Origin::Nested { snapshot: Some(data), .. } => Ok(data.as_ref().clone()),
            Origin::Nested { outer, member, snapshot: None } => {
                let bytes = Self::read_file(outer, Kind::Fabric)?;
                mcsa_jar::fabric_bundle(&bytes)?.into_iter().flatten()
                    .find(|(name, _)| name == member).map(|(_, data)| data)
                    .ok_or_else(|| format!("в архиве больше нет мода {member}"))
            }
        }
    }

    fn read_file(path: &Path, kind: Kind) -> Result<Vec<u8>, String> {
        let metadata = path.symlink_metadata().map_err(|e| e.to_string())?;
        let limit = mcsa_jar::jar_limit(kind);
        if !metadata.is_file() || metadata.len() > limit as u64 {
            return Err(format!("нужен обычный JAR до {} МиБ", limit >> 20));
        }
        let mut bytes = Vec::with_capacity(metadata.len() as usize + 1);
        fs::File::open(path).map_err(|e| e.to_string())?.take(limit as u64 + 1)
            .read_to_end(&mut bytes).map_err(|e| e.to_string())?;
        if bytes.len() > limit { return Err("слишком большой JAR".into()); }
        Ok(bytes)
    }
}

#[derive(Default)]
struct Scan {
    files: Vec<Candidate>,
    skipped: Vec<Candidate>,
}

fn scan(root: &Path) -> io::Result<Scan> {
    let mut files = Vec::new();
    for (folder, kind) in [(PLUGINS_DIR, Kind::Bukkit), (MODS_DIR, Kind::Fabric)] {
        let path = root.join(folder);
        match path.symlink_metadata() {
            Ok(meta) if !meta.is_dir() => continue,
            Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
            Err(e) => return Err(e),
            _ => (),
        }
        for entry in fs::read_dir(path)? {
            let entry = entry?;
            let path = entry.path();
            if path.extension().is_some_and(|s| s.eq_ignore_ascii_case("jar"))
                && entry.file_type()?.is_file() {
                files.push(Candidate { kind, path, origin: Origin::Disk });
            }
        }
    }
    files.sort_by(|a,b| a.path.cmp(&b.path));
    // Сначала отбираем файлы на диске: содержимое одного контейнера
    // не должно вытеснить независимые моды или библиотеки из поиска.
    let skipped = files.split_off(files.len().min(LIMIT));
    Ok(Scan { files: expand_bundles(files), skipped })
}

fn expand_bundles(files: Vec<Candidate>) -> Vec<Candidate> {
    let mut expanded = Vec::new();
    let mut remaining = 16 * 1024 * 1024;
    let mut slots = LIMIT;
    for mut file in files {
        if file.kind == Kind::Fabric {
            match file.bytes().and_then(|bytes| mcsa_jar::fabric_bundle(&bytes)) {
                Ok(Some(children)) => {
                    let size = children.iter().map(|(_, bytes)| bytes.len()).sum::<usize>();
                    // При нехватке места отклоняем весь контейнер, иначе можно
                    // случайно запустить только часть объявленных модов.
                    if children.len() > slots || size > remaining {
                        file.origin = Origin::Rejected("превышен общий лимит 64 JAR или 16 МиБ вложенных модов".into());
                    } else {
                        remaining -= size;
                        slots -= children.len();
                        for (member, bytes) in children {
                            expanded.push(Candidate {
                                kind: Kind::Fabric, path: file.path.join(&member),
                                origin: Origin::Nested { outer: file.path.clone(), member, snapshot: Some(bytes.into()) },
                            });
                        }
                        continue;
                    }
                }
                Ok(None) => (),
                Err(error) => file.origin = Origin::Rejected(error),
            }
        }
        expanded.push(file);
    }
    expanded
}

fn candidates(root: &Path) -> Scan {
    scan(root).unwrap_or_else(|e| {
        log_warn!("Не удалось получить список JAR ({})", e);
        Scan::default()
    })
}

// Ручной поиск и список на диске используют ту же границу, что автозагрузка.
fn selectable(root: &Path) -> impl Iterator<Item = Candidate> + use<> {
    candidates(root).files.into_iter()
}

// Холодный запуск и предварительная проверка должны выбрать одни и те же
// имена. Не занимаем ни одного имени, пока не проверили весь набор.
fn reserve_mod_ids<'a>(ids: &mut BTreeSet<String>, names: impl Iterator<Item = &'a str> + Clone) -> Result<(), String> {
    if let Some(id) = names.clone().find(|id| ids.contains(*id)) {
        return Err(format!("повтор id Fabric ({id})"));
    }
    ids.extend(names.map(str::to_owned));
    Ok(())
}

// Сначала собираем только явно объявленные библиотеки без точек входа.
// Имя файла потребителя может идти раньше имени библиотеки. В памяти на
// время работы сервера остаются только JAR в пределах бюджета Libraries.
#[derive(Default)]
pub(super) struct Catalog {
    libraries: mcsa_jar::Libraries,
    files: BTreeSet<PathBuf>,
}

type Discoveries = std::collections::BTreeMap<PathBuf, Result<FabricMod, String>>;

impl Catalog {
    fn scan(files: &[Candidate]) -> (Self, Discoveries) {
        let mut catalog = Self::default();
        let mut found = Discoveries::new();
        for source in files.iter().filter(|s| s.kind == Kind::Fabric) {
            match source.bytes().and_then(|b| catalog.libraries.register(b)) {
                Ok(None) => (),
                Ok(Some(lib)) => {
                    catalog.files.insert(source.path.clone());
                    found.insert(source.path.clone(), Ok(lib));
                }
                Err(e) => { found.insert(source.path.clone(), Err(e)); }
            }
        }
        (catalog, found)
    }

    fn translated(&self, source: &Candidate, ids: &mut BTreeSet<String>,
                  access: Option<(&Path, &crate::config::plugin_access::PluginAccess)>) -> Result<FabricStartup, String> {
        let mut m = FabricStartup::translate_with_libraries(&source.bytes()?, &self.libraries)?;
        // --check-jars не открывает даже разрешённые папки. При запуске
        // проверяем права до резервирования id, чтобы отказ не занял имя.
        if let Some((root, rules)) = access {
            m.set_io(super::super::access::Access::jar(root, rules, Kind::Fabric, m.container().id())?)?;
        }
        reserve_mod_ids(ids, m.container().ids())?;
        Ok(m)
    }
}

#[test]
fn rejected_mod_occupies_neither_primary_nor_free_aliases() {
    let mut ids = BTreeSet::new();
    reserve_mod_ids(&mut ids, ["alpha", "old_name"].into_iter()).unwrap();
    for duplicate in ["alpha", "old_name"] {
        assert!(reserve_mod_ids(&mut ids, ["beta", "new_name", duplicate].into_iter()).is_err());
        assert!(reserve_mod_ids(&mut ids, [duplicate, "beta"].into_iter()).is_err());
        assert_eq!(ids.len(), 2);
    }
    reserve_mod_ids(&mut ids, ["new_name", "beta"].into_iter()).unwrap();
    assert_eq!(ids.len(), 4);
}

/// Отдельный режим консоли. Не инициализирует настройки, мир, сеть и обработчики.
pub(crate) fn check_jars(root: &Path) -> io::Result<()> {
    if !root.is_dir() {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "укажи папку сервера с plugins/ и mods/"));
    }
    let Scan { files, skipped } = scan(root)?;
    let total = files.len() + skipped.len();
    let (catalog, discovered) = Catalog::scan(&files);
    let mut out = io::stdout().lock();
    let mut translated = 0;
    let mut ids = BTreeSet::new();
    for (index, source) in files.iter().chain(&skipped).enumerate() {
        let folder = match source.kind { Kind::Bukkit => PLUGINS_DIR, Kind::Fabric => MODS_DIR };
        let path = format!("{}/{}", folder, source.label());
        if index >= files.len() {
            writeln!(out, "ПРОПУСК  {path} — сверх лимита {LIMIT} JAR")?;
            continue;
        }
        if let Some(result) = discovered.get(&source.path) {
            match result {
                Ok(lib) => writeln!(out, "БИБЛИОТЕКА  {path} — Fabric {} {} (нет точки запуска)", lib.id(), lib.version())?,
                Err(e) => writeln!(out, "ОШИБКА  {path} — {}", clean(e))?,
            }
            continue;
        }
        if translated >= LIMIT {
            writeln!(out, "ОШИБКА  {path} — лимит 64 активных JAR")?;
            continue;
        }
        let checked = match source.kind {
            Kind::Bukkit => source.bytes().and_then(|b| mcsa_jar::check(source.kind, &b)),
            Kind::Fabric => catalog.translated(source, &mut ids, None).map(FabricStartup::into_info),
        };
        match checked {
            Ok(info) => {
                translated += 1;
                writeln!(out, "OK  {path} — {} {} {}", info.kind.label(), info.name, info.version)?;
            }
            Err(e) => writeln!(out, "ОШИБКА  {path} — {}", clean(&e))?,
        }
    }
    if files.is_empty() {
        writeln!(out, "В plugins/ и mods/ нет JAR. Укажи родительскую папку сервера.")?;
    } else {
        let n = catalog.files.len();
        if n != 0 {
            writeln!(out, "Отдельных библиотек без точки запуска — {n}. Их методы проверяются при обращении из мода.")?;
        }
        if n == total {
            writeln!(out, "Найдены только библиотеки. Отдельных модов и плагинов для запуска нет.")?;
        } else {
            writeln!(out, "Перевод прошли {translated} из {}. Обработчики не запускались.", total - n)?;
        }
    }
    if translated + catalog.files.len() != total {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "часть JAR не прошла проверку"));
    }
    Ok(())
}

/// Подготовка на том же потоке, где впоследствии исполняются обработчики.
/// До открытия мира у модов нет ссылок на сервер и на файлы сохранения.
#[derive(Default)]
pub(crate) struct Startup {
    pub found: usize,
    errors: Vec<Outcome>,
    catalog: Catalog,
    mods: Vec<(Candidate, FabricStartup)>,
    plugins: Vec<Candidate>,
}

impl Startup {
    pub fn prepare(root: &Path, enabled: bool, access: &crate::config::plugin_access::PluginAccess) -> Self {
        if !enabled { return Self::default(); }
        let Scan { files, skipped } = candidates(root);
        let (catalog, discovered) = Catalog::scan(&files);
        let mut batch = Self { found: files.len() + skipped.len(), catalog, ..Self::default() };
        if !skipped.is_empty() {
            batch.errors.push(Err("прочитаны первые 64 JAR, остальные пропущены".into()));
        }
        let mut ids = BTreeSet::new();
        for source in files {
            if source.kind == Kind::Bukkit {
                batch.plugins.push(source);
                continue;
            }
            if let Some(result) = discovered.get(&source.path) {
                if let Err(e) = result { batch.errors.push(Err(format!("{} — {}", source.label(), clean(e)))); }
                continue;
            }
            if batch.mods.len() == LIMIT {
                batch.errors.push(Err(format!("{} — лимит 64 активных JAR", source.label())));
                continue;
            }
            // Права определяет основной id, а не имя файла, библиотека
            // или provides. Даже самая ранняя точка входа получает тот же доступ.
            match batch.catalog.translated(&source, &mut ids, Some((root, access))) {
                Ok(m) => batch.mods.push((source, m)),
                Err(e) => batch.errors.push(Err(format!("{} — {}", source.label(), clean(&e)))),
            }
        }
        for phase in FabricPhase::BEFORE_WORLD {
            let mut peers = batch.peers();
            batch.mods.retain_mut(|(source, m)| {
                match m.advance(phase, peers.clone()) {
                    Ok(lines) => {
                        for line in lines { log_info!("[{}] {}", m.container().id(), clean(&line)); }
                        true
                    }
                    Err(e) => {
                        batch.errors.push(Err(format!("{} — {}", source.label(), clean(&e))));
                        peers = peers.iter().filter(|p| *p != m.container()).cloned().collect();
                        false
                    }
                }
            });
        }
        batch
    }

    fn peers(&self) -> std::sync::Arc<[FabricMod]> {
        self.mods.iter().map(|(_, m)| m.container().clone()).collect()
    }
}

// Список команд, очередь и приоритеты общие. Только исполнение обработчика
// зависит от выбранного способа загрузки.
pub(in crate::plugins) enum Running {
    Translated(Box<Plugin>),
    Jvm(Box<jvm::Jvm>),
}

impl Running {
    fn info(&self) -> &Info {
        match self { Self::Translated(p) => p.info(), Self::Jvm(p) => &p.manifest.info }
    }

    pub(in crate::plugins) fn commands(&self) -> &[mcsa_jar::Command] {
        match self { Self::Translated(p) => p.commands(), Self::Jvm(p) => &p.manifest.commands }
    }

    fn translated(&self) -> Option<&Plugin> {
        match self { Self::Translated(p) => Some(p), Self::Jvm(_) => None }
    }

    fn fabric(&mut self) -> Result<&mut Plugin, String> {
        match self {
            Self::Translated(p) if p.info().kind == Kind::Fabric => Ok(p),
            _ => Err("обработчик предназначен только для Fabric".into()),
        }
    }

    fn fabric_mod(&self) -> Option<FabricMod> { self.translated().and_then(Plugin::fabric_mod) }

    fn snapshot(&mut self, now: u64, online: i32) {
        match self { Self::Translated(p) => p.snapshot(now, online), Self::Jvm(p) => p.snapshot(now) }
    }

    fn stop(&mut self) -> Result<Output, String> {
        match self { Self::Translated(p) => p.stop(), Self::Jvm(p) => p.disable() }
    }

    fn begin_stopping(&mut self) -> Result<Output, String> {
        match self {
            Self::Translated(p) => p.begin_stopping(),
            Self::Jvm(p) => { p.begin_stopping(); Ok(Output::default()) }
        }
    }

    fn before_save(&mut self) -> Result<Output, String> {
        match self { Self::Translated(p) => p.before_save(), Self::Jvm(p) => p.disable() }
    }

    fn command(&mut self, actor: Actor, name: &str, args: &[String]) -> Result<Output, String> {
        match self {
            Self::Translated(p) => p.command(actor, name, args),
            Self::Jvm(p) => p.command(actor, name, args),
        }
    }

    fn complete(&mut self, actor: Actor, name: &str, args: &[String]) -> Result<Option<Vec<String>>, String> {
        match self {
            Self::Translated(p) => p.complete(actor, name, args),
            Self::Jvm(p) => p.complete(actor, name, args),
        }
    }

    fn observes(&self, event: &BukkitEvent, priority: Priority) -> bool {
        match self {
            Self::Translated(p) => event.observes(p, priority),
            Self::Jvm(p) => p.observes(event, priority),
        }
    }

    fn observes_break(&self, cancelled: bool) -> bool {
        match self {
            Self::Translated(p) => p.observes_break(cancelled),
            Self::Jvm(p) => !cancelled && p.observes_break(),
        }
    }

    fn dispatch(&mut self, view: &PlayerView, event: &mut BukkitEvent, priority: Priority,
                state: &mut Dispatch, viewers: &mut String) -> Result<Output, String> {
        match self {
            Self::Translated(p) => event.dispatch(p, priority, state),
            Self::Jvm(p) => p.event(view, event, priority, viewers),
        }
    }

    fn wants_tick_part(&self, now: u64, part: TickPart) -> bool {
        match self {
            Self::Translated(p) => p.wants_tick_part(now, part),
            Self::Jvm(p) => part == TickPart::Tasks && p.due(now),
        }
    }

    fn tick_part(&mut self, now: u64, part: TickPart) -> Result<Output, String> {
        match self { Self::Translated(p) => p.begin_tick_part(now, part), Self::Jvm(p) => p.tasks(now) }
    }
}

pub(crate) struct LoadedJar {
    pub(in crate::plugins) plugin: Running,
    source: Candidate,
    pub stats: Stats,
}

impl LoadedJar {
    pub fn info(&self) -> &Info { self.plugin.info() }

    pub fn summary(&self) -> String {
        let i = self.info();
        let mode = if matches!(self.plugin, Running::Jvm(_)) { " JVM" } else { "" };
        format!("{} {} (JAR {}{mode}, {})", i.name, i.version, i.kind.label(), self.source.label())
    }
}

fn clean(s: &str) -> String {
    s.chars().filter(|c| !c.is_control()).take(512).collect()
}

impl Host {
    pub(super) fn jar_index(&self, name: &str) -> Option<usize> {
        self.jars.iter().position(|j| j.info().name.eq_ignore_ascii_case(name))
    }

    pub(in crate::plugins) fn library_names(&self) -> Vec<&str> {
        self.jar_catalog.libraries.containers().map(FabricMod::id).collect()
    }

    pub(in crate::plugins) fn idle_jars(&self) -> Vec<String> {
        if !self.shared.settings.jar_runtime { return vec![]; }
        selectable(&self.root).filter(|f| !self.jar_catalog.files.contains(&f.path))
            .filter(|f| !self.jars.iter().any(|j| j.source.path == f.path))
            .map(|f| f.label()).collect()
    }

    fn online(&self) -> i32 {
        self.shared.players.lock().expect("игроки").online() as i32
    }

    pub(super) fn publish_mods(&mut self) {
        self.tick_listeners = self.jars.iter().any(|j| j.plugin.translated().is_some_and(Plugin::watches_ticks));
        if self.jars.is_empty() { return; }
        let current: std::sync::Arc<[_]> = self.jars.iter().filter_map(|j| j.plugin.fabric_mod()).collect();
        for jar in &mut self.jars {
            if let Running::Translated(plugin) = &mut jar.plugin
                && let Err(error) = plugin.update_mods(current.clone()) {
                log_warn!("Список модов для {} оставлен без изменений — {}", jar.info().name, clean(&error));
            }
        }
    }

    fn apply_actions(&self, name: &str, actions: Vec<Action>) -> Vec<String> {
        let mut replies = Vec::new();
        for action in actions {
            match action {
                Action::Log(s) => log_info!("[{}] {}", name, clean(&s)),
                Action::Broadcast(s) => api::broadcast(&self.shared,&s),
                Action::Message { uuid, text } => { api::send_message(&self.shared,&uuid,&text); }
                Action::Reply(text) => replies.push(text.chars().filter(|c| !c.is_control() || *c == '\n').collect::<String>()),
            }
        }
        replies
    }

    fn check_jar_name(&self, name: &str, replace: Option<usize>) -> Result<(), String> {
        if let Some(i) = replace {
            if self.jars[i].info().name != name { return Err("при перезагрузке изменилось имя расширения".into()); }
        } else if self.is_loaded(name) {
            return Err(format!("{name} уже загружен"));
        }
        Ok(())
    }

    // Переводим новый экземпляр целиком до замены уже работающего. Конфликт
    // хотя бы одного псевдонима не оставляет ни команд, ни приветствий.
    fn activate_jar(&mut self, source: Candidate, bytes: &[u8], replace: Option<usize>) -> Outcome {
        if replace.is_none() && self.jars.len() >= LIMIT { return Err("лимит 64 JAR".into()); }
        if replace.is_none() && self.jars.iter().any(|j| j.source.path == source.path) {
            return Err(format!("файл {} уже загружен", source.label()));
        }
        if source.kind == Kind::Bukkit
            && let Some(file) = source.path.file_name().and_then(|s| s.to_str())
            && self.shared.settings.plugin_access.jvm_plugin(file) {
            let manifest = mcsa_jar::bukkit_manifest(bytes)?;
            self.check_jar_name(&manifest.info.name, replace)?;
            self.check_jar_commands(&manifest.info.name, &manifest.commands, replace)?;
            let _inside = InsideGuard::enter();
            // При отказе нет повторного запуска того же кода другим способом.
            let (plugin, out) = jvm::Jvm::load(self, file, bytes, manifest)?;
            return self.install_jar(source, Running::Jvm(plugin), out, replace);
        }
        // Только перезагрузка того же мода разрешает занять его прежние id.
        // Отсекаем подмену до вызова точек входа нового экземпляра.
        let info = mcsa_jar::inspect_with_libraries(source.kind, bytes, &self.jar_catalog.libraries)?;
        self.check_jar_name(&info.name, replace)?;
        let io = super::super::access::Access::jar(&self.root, &self.shared.settings.plugin_access, source.kind, &info.name)?;
        let peers: Vec<_> = self.jars.iter().filter_map(|j| j.plugin.fabric_mod()).collect();
        let (plugin, out) = Plugin::load_with_io(source.kind, bytes, self.shared_tick(),
            self.online(), &peers, &self.jar_catalog.libraries, io)?;
        self.install_jar(source, Running::Translated(Box::new(plugin)), out, replace)
    }

    fn check_jar_commands(&self, name: &str, commands: &[mcsa_jar::Command], replace: Option<usize>) -> Result<(), String> {
        let registry = self.registry.lock().expect("список команд");
        for command in commands {
            api::validate_command(&command.name)?;
            if let Some(owner) = registry.get(&command.name)
                && (replace.is_none() || owner != name) {
                return Err(format!("команду «{}» уже занял плагин {owner}", command.name));
            }
        }
        Ok(())
    }

    fn install_jar(&mut self, mut source: Candidate, plugin: Running, out: Output, replace: Option<usize>) -> Outcome {
        let name = plugin.info().name.clone();
        self.check_jar_name(&name, replace)?;
        self.check_jar_commands(&name, plugin.commands(), replace)?;

        // Снимок нужен только на время поиска библиотек и перевода.
        if let Origin::Nested { snapshot, .. } = &mut source.origin { *snapshot = None; }
        let jar = LoadedJar { plugin, source, stats: Stats::default() };
        let summary = jar.summary();
        // При повторной регистрации слушатели одного приоритета идут за
        // теми, кто продолжал работать во время перезагрузки.
        if let Some(i) = replace { self.remove_jar(i,true); }
        {
            let mut registry = self.registry.lock().expect("список команд");
            for cmd in jar.plugin.commands() { registry.insert(cmd.name.clone(),name.clone()); }
        }
        self.jars.push(jar);
        self.publish_names();
        self.apply_actions(&name,out.actions);
        Ok(summary)
    }

    pub(super) fn load_jars(&mut self, mut batch: Startup, report: &mut Vec<Outcome>) {
        if !self.shared.settings.jar_runtime { return; }
        self.jar_catalog = batch.catalog;
        for lib in self.jar_catalog.libraries.containers() {
            log_info!("Библиотека Fabric без точки запуска — {} {}", lib.id(), lib.version());
        }
        report.append(&mut batch.errors);
        // Сразу исключаем конфликты с уже работающими модулями WASM.
        batch.mods.retain(|(source, m)| {
            let result = (|| -> Result<(), String> {
                if self.is_loaded(m.container().id()) {
                    return Err(format!("{} уже загружен", m.container().id()));
                }
                let registry = self.registry.lock().expect("список команд");
                for cmd in m.commands() {
                    api::validate_command(&cmd.name)?;
                    if registry.contains_key(&cmd.name) {
                        return Err(format!("команда «{}» уже занята", cmd.name));
                    }
                }
                Ok(())
            })();
            if let Err(e) = result {
                report.push(Err(format!("{} — {}", source.label(), clean(&e))));
                return false;
            }
            true
        });
        let mut pending = std::collections::VecDeque::from(batch.mods);
        while let Some((source, m)) = pending.pop_front() {
            let label = source.label();
            let result = (|| {
                // До успешного SERVER_STARTED занятость команды предварительна.
                // Если первый кандидат упал, следующий получает его место.
                let mut names: std::collections::BTreeSet<_> = self.registry.lock()
                    .expect("список команд").keys().cloned().collect();
                if let Some(cmd) = m.commands().iter().find(|c| names.contains(&c.name)) {
                    return Err(format!("команда «{}» уже занята", cmd.name));
                }
                let loaded = self.jars.iter().filter_map(|j| j.plugin.fabric_mod());
                let mut peers: Vec<_> = loaded.collect();
                for next in std::iter::once(&m).chain(pending.iter().map(|(_, m)| m)) {
                    if next.commands().iter().any(|c| names.contains(&c.name)) { continue; }
                    names.extend(next.commands().iter().map(|c| c.name.clone()));
                    peers.push(next.container().clone());
                }
                let declared = m.commands().len();
                let (p, out) = m.finish(peers.into())?;
                // Команда, добавленная только в onStart, не должна вытеснять
                // уже зарегистрированную обработчиком COMMANDS другого мода.
                if let Some(cmd) = p.commands().iter().skip(declared).find(|c| names.contains(&c.name)) {
                    return Err(format!("команда «{}» уже занята", cmd.name));
                }
                self.install_jar(source, Running::Translated(Box::new(p)), out, None)
            })();
            report.push(result.map_err(|e| format!("{label} — {}", clean(&e))));
        }
        for source in batch.plugins {
            let label = source.label();
            let result = source.bytes().and_then(|bytes| self.activate_jar(source,&bytes,None));
            report.push(result.map_err(|e| format!("{label} — {}",clean(&e))));
        }
    }

    pub(super) fn load_jar_by_name(&mut self, name: &str) -> Outcome {
        if self.shared.settings.jar_runtime {
            const LIBRARY: &str = "это библиотека без точки запуска, для замены перезапусти сервер";
            let explicit = Path::new(name).extension().is_some_and(|e| e.eq_ignore_ascii_case("jar"));
            let mut by_file = None;
            let mut ambiguous = false;
            let library_id = !explicit && self.jar_catalog.libraries.containers()
                .any(|lib| lib.ids().any(|id| id.eq_ignore_ascii_case(name)));
            for source in selectable(&self.root) {
                // Короткое имя прежде всего означает id из описания. Совпадение
                // с именем файла без расширения учитываем после поиска по id.
                if !explicit && !self.jar_catalog.files.contains(&source.path)
                    && let Ok(bytes) = source.bytes()
                    && mcsa_jar::inspect_with_libraries(source.kind, &bytes, &self.jar_catalog.libraries)
                        .is_ok_and(|i| i.name.eq_ignore_ascii_case(name)) {
                    return self.activate_jar(source,&bytes,None).map_err(|e| clean(&e));
                }
                let file = if explicit { source.path.file_name() } else { source.path.file_stem() };
                if file.is_some_and(|s| s.eq_ignore_ascii_case(name))
                    || (matches!(source.origin, Origin::Nested { .. }) && source.label() == name) {
                    ambiguous |= by_file.replace(source).is_some();
                }
            }
            if library_id { return Err(LIBRARY.into()); }
            if ambiguous { return Err("несколько JAR с таким именем, укажи id расширения".into()); }
            if let Some(source) = by_file {
                if self.jar_catalog.files.contains(&source.path) { return Err(LIBRARY.into()); }
                let bytes = source.bytes()?;
                return self.activate_jar(source,&bytes,None).map_err(|e| clean(&e));
            }
        }
        Err(format!("нет такого плагина: {name}"))
    }

    pub(super) fn reload_jar(&mut self, index: usize) -> Outcome {
        let source = self.jars[index].source.clone();
        let bytes = source.bytes()?;
        self.activate_jar(source,&bytes,Some(index))
            .map(|s| format!("перезагружен {s}"))
            .map_err(|e| format!("старая версия продолжает работать — {}",clean(&e)))
    }

    pub(super) fn remove_jar(&mut self, index: usize, polite: bool) {
        let mut jar = self.jars.remove(index);
        let name = jar.info().name.clone();
        if polite {
            match jar.plugin.stop() {
                Ok(out) => { self.apply_actions(&name,out.actions); }
                Err(reason) => log_warn!("[{}] ошибка при остановке JAR — {}", name, clean(&reason)),
            }
        }
        self.registry.lock().expect("список команд").retain(|_,owner| owner != &name);
        self.publish_names();
    }

    pub(in crate::plugins) fn begin_stopping(&mut self) {
        // После запроса остановки обычный tick_end может уже не прийти.
        self.tick_jars(self.shared_tick(), TickPart::End);
        let mut failures = Vec::new();
        for i in 0..self.jars.len() {
            if let Err(crash) = self.call_jar(i, Running::begin_stopping) {
                failures.push(crash);
            }
        }
        self.bury(failures);
    }

    // У ушедшего экземпляра больше нет команд и других событий. Оставляем
    // до конца сохранения только тех, кто подписан на SERVER_STOPPED.
    pub(super) fn detach_jars(&mut self) {
        if self.jars.is_empty() { return; }
        while let Some(mut jar) = self.jars.pop() {
            let name = jar.info().name.clone();
            match jar.plugin.before_save() {
                Ok(out) => {
                    self.apply_actions(&name, out.actions);
                    if let Running::Translated(p) = jar.plugin && p.watches_stopped() {
                        self.finishing.push(*p);
                    }
                }
                Err(reason) => log_warn!("[{}] ошибка при остановке JAR — {}", name, clean(&reason)),
            }
            self.registry.lock().expect("список команд").retain(|_, owner| owner != &name);
        }
        self.publish_names();
    }

    pub(super) fn finish_jars(&mut self) {
        for mut plugin in std::mem::take(&mut self.finishing) {
            match plugin.stop() {
                Ok(out) => { self.apply_actions(&plugin.info().name, out.actions); }
                Err(reason) => log_warn!("[{}] ошибка при завершении JAR — {}", plugin.info().name, clean(&reason)),
            }
        }
    }

    fn call_jar(&mut self, i: usize, f: impl FnOnce(&mut Running) -> Result<Output,String>) -> Result<(Output,Vec<String>), Crash> {
        let _inside = InsideGuard::enter();
        let now = self.shared_tick();
        let online = self.online();
        let jar = &mut self.jars[i];
        let name = jar.info().name.clone();
        let started = Instant::now();
        jar.plugin.snapshot(now,online);
        let mut output = f(&mut jar.plugin).map_err(|reason| Crash { plugin: name.clone(), reason: clean(&reason) })?;
        jar.stats.add(started.elapsed().as_nanos() as u64);
        let reply = self.apply_actions(&name,std::mem::take(&mut output.actions));
        Ok((output,reply))
    }

    fn actor(&self, who: &PlayerView) -> Actor {
        Actor {
            name: who.name.clone(),
            kind: ActorKind::Player(crate::network::login::format_uuid(&who.uuid)),
            level: crate::plugins::player_level(&self.shared, &who.uuid),
        }
    }

    pub(super) fn jar_complete(&mut self, i: usize, from: wit::Sender, level: u8, name: &str, args: &[String]) -> Vec<String> {
        let _inside = InsideGuard::enter();
        let Some(actor) = command_actor(from, level) else { return Vec::new() };
        let started = Instant::now();
        let (now, online) = (self.shared_tick(), self.online());
        self.jars[i].plugin.snapshot(now, online);
        let result = self.jars[i].plugin.complete(actor, name, args);
        self.jars[i].stats.add(started.elapsed().as_nanos() as u64);
        match result {
            Ok(Some(items)) => items.into_iter().filter(|s| s.len() <= 512).take(100).collect(),
            Ok(None) => {
                let part = args.last().map(|s| s.to_lowercase()).unwrap_or_default();
                let names = self.shared.players.lock().expect("игроки").names();
                names.into_iter().filter(|s| s.to_lowercase().starts_with(&part)).take(100).collect()
            }
            Err(reason) => {
                let plugin = self.jars[i].info().name.clone();
                drop(_inside);
                self.bury(vec![Crash { plugin, reason: clean(&reason) }]);
                Vec::new()
            }
        }
    }

    pub(super) fn jar_command(&mut self, index: usize, from: wit::Sender, level: u8, name: &str, args: &[String]) -> (bool,Vec<String>) {
        let Some(actor) = command_actor(from, level) else {
            return (false, vec!["Некорректный отправитель команды".into()]);
        };
        match self.call_jar(index, |p| p.command(actor,name,args)) {
            Ok((output,reply)) => (output.success,reply),
            Err(crash) => {
                self.bury(vec![crash]);
                (false,vec!["Команда JAR завершилась с ошибкой, расширение выгружено".into()])
            }
        }
    }

    // Уровень меняется сразу у всех плагинов. До конца цепочки индексы
    // неизменны, а упавший плагин больше не получает это событие.
    // Для чата сохраняем отбор получателей между приоритетами и режимами.
    // Ошибка фильтра не должна превращать личное сообщение в общее.
    fn bukkit_event(&mut self, view: &PlayerView, event: &mut BukkitEvent) -> Option<String> {
        let mut viewers = if event.name() == "chat" { "*".into() } else { String::new() };
        let mut dispatches: Vec<_> = self.jars.iter().map(|j|
            (j.info().kind == Kind::Bukkit).then(Dispatch::default)
        ).collect();
        let mut failures = Vec::new();
        for priority in Priority::ALL {
            for (i, slot) in dispatches.iter_mut().enumerate() {
                let Some(dispatch) = slot else { continue };
                if self.jars[i].plugin.observes(event, priority)
                    && let Err(crash) = self.call_jar(i, |p| p.dispatch(view, event, priority, dispatch, &mut viewers)) {
                    self.apply_actions(&crash.plugin, dispatch.take_completed_actions());
                    *slot = None;
                    failures.push(crash);
                }
            }
        }
        let ok = failures.is_empty();
        self.bury(failures);
        ok.then_some(viewers)
    }

    // События, которые пока поддерживает только режим с JVM.
    fn jvm_event(&mut self, kind: &str, mut fire: impl FnMut(&mut jvm::Jvm, Priority) -> Result<Output, String>) -> bool {
        if !self.jars.iter().any(|jar| matches!(&jar.plugin, Running::Jvm(j) if j.subscribed(kind))) { return true; }
        let mut failures = Vec::new();
        let mut failed = [false; LIMIT];
        for priority in Priority::ALL {
            for (i, skip) in failed.iter_mut().take(self.jars.len()).enumerate() {
                if *skip || !matches!(&self.jars[i].plugin, Running::Jvm(j) if j.observes_priority(kind, priority)) { continue; }
                if let Err(crash) = self.call_jar(i, |p| match p {
                    Running::Jvm(plugin) => fire(plugin, priority),
                    Running::Translated(_) => unreachable!(),
                }) {
                    *skip = true;
                    failures.push(crash);
                }
            }
        }
        let success = failures.is_empty();
        self.bury(failures);
        success
    }

    pub(super) fn jar_world_change(&mut self, view: &PlayerView, from: wit::Dimension) {
        self.jvm_event("world", |plugin, priority| plugin.world(view, from, priority));
    }

    pub(in crate::plugins) fn jar_preprocess_command(&mut self, view: &PlayerView, line: &mut String) -> bool {
        // Битая строка клиента не должна считаться ошибкой обработчика.
        if !jvm::valid_command_line(line) { return false; }
        let mut cancelled = false;
        let success = self.jvm_event("pre_command", |plugin, priority| {
            plugin.preprocess(view, line, &mut cancelled, priority)
        });
        success && !cancelled
    }

    pub(super) fn jar_connection(&mut self, view: &PlayerView, joined: bool) {
        if self.jars.is_empty() { return; }
        let actor = self.actor(view);
        let mut failures = Vec::new();
        for i in 0..self.jars.len() {
            if self.jars[i].info().kind != Kind::Fabric { continue; }
            let result = self.call_jar(i,|p| if joined { p.fabric()?.join(actor.clone()) } else { p.fabric()?.quit(actor.clone()) });
            if let Err(crash) = result { failures.push(crash); }
        }
        self.bury(failures);
        let _ = self.bukkit_event(view, &mut BukkitEvent::connection(actor, joined));
    }

    pub(super) fn jar_chat(&mut self, view: &PlayerView, text: &mut String) -> bool {
        if self.jars.is_empty() { return false; }
        let actor = self.actor(view);
        let mut cancelled = false;
        let mut failures = Vec::new();
        for i in 0..self.jars.len() {
            if self.jars[i].info().kind != Kind::Fabric { continue; }
            match self.call_jar(i, |p| p.fabric()?.chat(actor.clone(),text)) {
                Ok((out,_)) => {
                    if out.cancelled { cancelled = true; break; }
                    if let Some(s) = out.replacement {
                        *text = s.chars().filter(|c| !c.is_control() && *c != '§').take(crate::chat::MAX_MESSAGE).collect();
                    }
                }
                Err(crash) => failures.push(crash),
            }
        }
        if !failures.is_empty() {
            self.bury(failures);
            return true;
        }
        if cancelled { return true; }
        let mut event = BukkitEvent::chat(actor, text.clone());
        let Some(viewers) = self.bukkit_event(view, &mut event) else { return true };
        if self.paper_chat(view, text, &mut event, viewers) { return true; }
        if event.message() != text {
            *text = event.message().chars().filter(|c| !c.is_control() && *c != '§')
                .take(crate::chat::MAX_MESSAGE).collect();
        }
        event.cancelled()
    }

    pub(super) fn jar_break_mode(&self) -> bool {
        self.jars.iter().any(|jar| jar.plugin.observes_break(false) || jar.plugin.observes_break(true))
    }

    fn block_snapshot(at: &wit::BlockPos, name: &str) -> Block {
        let kind = name.strip_prefix("minecraft:").unwrap_or(name);
        let has_entity = crate::blocks::state_by_name(kind).is_some_and(|s|
            crate::containers::Kind::of(s).is_some() || crate::redstone::block_entity_type(s).is_some());
        Block { pos: [at.x, at.y, at.z], material: kind.to_ascii_uppercase(), has_entity }
    }

    pub(in crate::plugins) fn after_break_listeners(&self) -> Vec<FabricMod> {
        self.jars.iter().filter(|j| j.plugin.translated().is_some_and(Plugin::observes_after_break))
            .filter_map(|j| j.plugin.fabric_mod()).collect()
    }

    pub(in crate::plugins) fn after_break(&mut self, who: &PlayerView, at: &wit::BlockPos,
                                         name: &str, listeners: &[FabricMod]) {
        let actor = self.actor(who);
        let block = Self::block_snapshot(at, name);
        let mut failures = Vec::new();
        for i in 0..self.jars.len() {
            if self.jars[i].plugin.fabric_mod().is_some_and(|id| listeners.contains(&id))
                && let Err(crash) = self.call_jar(i, |p| p.fabric()?.after_break(actor.clone(), block.clone())) {
                failures.push(crash);
            }
        }
        self.bury(failures);
    }

    // Сначала действуют независимые запреты WASM и Fabric BEFORE. После
    // разрешения Bukkit может менять своё решение вплоть до конца события.
    // CANCELED видит только результат и не срабатывает на временную отмену.
    pub(super) fn jar_block_break(&mut self, who: &PlayerView, at: &wit::BlockPos, name: &str, mut verdict: Verdict) -> Verdict {
        if !self.jar_break_mode() { return verdict; }
        let actor = self.actor(who);
        let block = Self::block_snapshot(at, name);
        let mut failures = Vec::new();
        if verdict != Verdict::Deny {
            for i in 0..self.jars.len() {
                let jar = &self.jars[i];
                if jar.info().kind != Kind::Fabric || !jar.plugin.observes_break(false) { continue; }
                match self.call_jar(i, |p| p.fabric()?.block_break(actor.clone(), block.clone(), false)) {
                    Ok((out,_)) if out.cancelled => {
                        verdict = Verdict::Deny;
                        break;
                    }
                    Err(crash) => failures.push(crash),
                    _ => (),
                }
            }
            self.bury(std::mem::take(&mut failures));
        }
        if verdict != Verdict::Deny {
            let mut event = BukkitEvent::block_break(actor.clone(), block.clone());
            let _ = self.bukkit_event(who, &mut event);
            if event.cancelled() { verdict = Verdict::Deny; }
        }
        if verdict == Verdict::Deny {
            for i in 0..self.jars.len() {
                if self.jars[i].plugin.observes_break(true)
                    && let Err(crash) = self.call_jar(i, |p| p.fabric()?.block_break(actor.clone(), block.clone(), true)) {
                    failures.push(crash);
                }
            }
            self.bury(failures);
        }
        verdict
    }

    pub(in crate::plugins) fn tick_jars(&mut self, now: u64, part: TickPart) {
        if part == TickPart::Start {
            super::TICK.store(now, std::sync::atomic::Ordering::Relaxed);
        }
        let mut failures = Vec::new();
        for i in 0..self.jars.len() {
            if self.jars[i].plugin.wants_tick_part(now, part)
                && let Err(crash) = self.call_jar(i, |p| p.tick_part(now, part)) {
                failures.push(crash);
            }
        }
        if part != TickPart::Tasks {
            for i in 0..self.jars.len() {
                if self.jars[i].plugin.translated().is_some_and(Plugin::has_pending_tick_part)
                    && let Err(crash) = self.call_jar(i, |p| p.fabric()?.finish_tick_part()) {
                    failures.push(crash);
                }
            }
        }
        self.bury(failures);
    }
}
