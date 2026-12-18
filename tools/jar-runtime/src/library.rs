//! Отдельные библиотеки в mods/. Сами ничего не запускают. Каждый мод получает
//! только явно указанные в depends классы и собственное состояние этих классов.
//! Формат описания https://wiki.fabricmc.net/documentation:fabric_mod_json_spec
use std::collections::{BTreeMap, BTreeSet, VecDeque};

use crate::class::{Class, LibraryClass, Member, Method};
use crate::translate::{Mode, Op};
use crate::{FabricMod, Jar, MAX_CLASS, MAX_CLASSES, MAX_ENTRIES, MAX_JAR, Result, Text, archive,
    descriptor, loader, resource, version};

struct Library {
    metadata: FabricMod,
    bytes: Box<[u8]>,
}

/// Неизменные на время работы сервера файлы без точек входа.
/// Горячая замена загруженного мода не меняет чужую копию библиотеки.
#[derive(Default)]
pub struct Libraries {
    items: Vec<Library>,
    ids: BTreeMap<String, usize>,
    size: usize,
    entries: usize,
}

impl Libraries {
    /// Возвращает None для обычного мода. Никаких внешних файлов или кода
    /// на этом этапе не требуется. До успеха все имена остаются свободными.
    pub fn register(&mut self, bytes: Vec<u8>) -> Result<Option<FabricMod>> {
        let mut jar = archive(&bytes, MAX_ENTRIES)?;
        let Some(info) = descriptor::library(&mut jar)? else { return Ok(None) };
        if self.items.len() >= 64 || bytes.len() > MAX_JAR - self.size || jar.len() > MAX_ENTRIES - self.entries {
            return Err("общий лимит внешних библиотек Fabric (64 файла, 16 МиБ, 4096 записей)".into());
        }
        let metadata = FabricMod::from_descriptor(&info).ok_or("нужно описание Fabric")?;
        // Диапазон допустим в depends. У поставщика нужна конкретная версия,
        // иначе его id заблокирует рабочий файл, не удовлетворяя даже "*".
        if !version::supports_library(metadata.version(), &serde_json::Value::String("*".into())) {
            return Err(format!("неподдерживаемая версия библиотеки {}", metadata.id()));
        }
        for id in metadata.ids() {
            if version::fabric_api_module(id) { return Err(format!("библиотека не может подменить {id}")); }
            if self.ids.contains_key(id) { return Err(format!("повтор id библиотеки Fabric ({id})")); }
        }
        let mut has_class = false;
        for path in jar.file_names() {
            if path.ends_with(".class") {
                loader::class_path(path)?;
                has_class = true;
            } else if path.ends_with(".jar") || matches!(path, "quilt.mod.json" | "paper-plugin.yml"
                | "META-INF/mods.toml" | "META-INF/neoforge.mods.toml") {
                return Err("внешняя библиотека Fabric содержит другое расширение".into());
            }
        }
        if !has_class { return Err("нет классов и серверных точек входа Fabric".into()); }
        self.entries += jar.len();
        self.size += bytes.len();
        drop(jar);
        for id in metadata.ids() { self.ids.insert(id.to_owned(), self.items.len()); }
        self.items.push(Library { metadata: metadata.clone(), bytes: bytes.into_boxed_slice() });
        Ok(Some(metadata))
    }

    pub fn containers(&self) -> impl Iterator<Item = &FabricMod> {
        self.items.iter().map(|l| &l.metadata)
    }

    pub(crate) fn provider(&self, name: &str) -> Option<(usize, &str)> {
        let &i = self.ids.get(name)?;
        Some((i, self.items[i].metadata.version()))
    }

    pub(crate) fn link(&self, required: &[usize], classes: &mut BTreeMap<Text, Class>, mut limits: Limits) -> Result<()> {
        let mut archives = Vec::new();
        let mut names = BTreeMap::<Text, usize>::new();
        for &idx in required {
            let item = &self.items[idx];
            limits.bytes_left = limits.bytes_left.checked_sub(item.bytes.len())
                .ok_or("больше 4 МиБ библиотек у одного мода")?;
            let jar = archive(&item.bytes, limits.entries_left)?;
            limits.entries_left -= jar.len();
            for path in jar.file_names() {
                let Some(name) = path.strip_suffix(".class") else { continue };
                if classes.contains_key(name) || names.insert(name.into(), archives.len()).is_some() {
                    return Err(format!("повтор класса ({path})"));
                }
            }
            archives.push(jar);
        }
        let mut work = Work {
            archives, names, limits, indexes: BTreeMap::new(), methods: BTreeSet::new(),
            active_classes: BTreeSet::new(), requests: VecDeque::new(),
        };
        for class in classes.values() {
            for method in &class.methods { work.follow(method, classes, false)?; }
        }
        work.finish(classes)
    }
}

/// Все пределы общие с основным JAR и его вложенными библиотеками.
pub(super) struct Limits {
    pub entries_left: usize,
    pub bytes_left: usize,
    pub code_left: usize,
    pub ops: usize,
}

enum Access {
    Class(Text),
    New(Text),
    Field(Member, bool, bool),
    Call(Member, bool),
}

impl Access {
    fn owner(&self) -> &Text {
        match self {
            Self::Class(name) | Self::New(name) => name,
            Self::Field(key, ..) | Self::Call(key, _) => &key.owner,
        }
    }
}

struct Work<'a> {
    archives: Vec<Jar<'a>>,
    names: BTreeMap<Text, usize>,
    limits: Limits,
    indexes: BTreeMap<Text, LibraryClass>,
    methods: BTreeSet<Member>,
    active_classes: BTreeSet<Text>,
    requests: VecDeque<(Member, Access)>,
}

impl Work<'_> {
    // Только статически видимые ссылки. Ни один вызов на стороне библиотеки
    // не должен давать доступ к закрытым полям кода, который её подключил.
    fn follow(&mut self, method: &Method, classes: &BTreeMap<Text, Class>, external: bool) -> Result<()> {
        for op in &method.ops {
            let access = match op {
                Op::New(name) => Access::New(name.clone()),
                Op::Cast(name) | Op::InstanceOf(name) => Access::Class(name.clone()),
                Op::Field { key, static_, write } => Access::Field(key.clone(), *static_, *write),
                Op::Call(call) => Access::Call(call.member.clone(), call.mode == Mode::Static),
                Op::Lambda(lambda) => Access::Call(lambda.target.member.clone(), lambda.target.mode == Mode::Static),
                _ => continue,
            };
            if self.names.contains_key(access.owner()) {
                self.requests.push_back((method.key.clone(), access));
            } else if external && classes.contains_key(access.owner()) {
                return Err("внешняя библиотека ссылается на классы основного мода".into());
            }
        }
        Ok(())
    }

    fn add_class(&mut self, name: &Text, classes: &mut BTreeMap<Text, Class>) -> Result<()> {
        if classes.len() >= MAX_CLASSES { return Err("больше 128 классов вместе с библиотеками".into()); }
        let file = format!("{name}.class");
        let bytes = resource(&mut self.archives[self.names[name]], &file, self.limits.code_left.min(MAX_CLASS))?;
        self.limits.code_left -= bytes.len();
        let (class, index) = LibraryClass::parse(&bytes).map_err(|e| format!("библиотека {name} ({e})"))?;
        if class.name != *name { return Err(format!("имя класса не совпадает с путём ({file})")); }
        if class.parent.as_ref() != "java/lang/Object" {
            return Err(format!("неподдерживаемый родитель класса {name} ({})", class.parent));
        }
        if class.interfaces.iter().any(|i| matches!(i.as_ref(), "net/fabricmc/api/ModInitializer"
            | "net/fabricmc/api/DedicatedServerModInitializer" | "net/fabricmc/api/ClientModInitializer"
            | "ru/mcsa/modapi/Mod")) {
            return Err(format!("точка входа мода в библиотеке ({name})"));
        }
        if class.interfaces.iter().any(|i| classes.contains_key(i) && !self.names.contains_key(i)) {
            return Err("внешняя библиотека реализует интерфейс основного мода".into());
        }
        self.indexes.insert(name.clone(), index);
        classes.insert(name.clone(), class);
        Ok(())
    }

    fn add_method(&mut self, key: Member, classes: &mut BTreeMap<Text, Class>) -> Result<()> {
        if !self.methods.insert(key.clone()) { return Ok(()); }
        let method = self.indexes[&key.owner].translate(&key, &mut self.limits.ops)?;
        self.follow(&method, classes, true)?;
        classes.get_mut(&key.owner).expect("индекс создан вместе с классом").methods.push(method);
        Ok(())
    }

    fn finish(mut self, classes: &mut BTreeMap<Text, Class>) -> Result<()> {
        let mut instances = BTreeSet::new();
        while let Some((caller, access)) = self.requests.pop_front() {
            let owner = access.owner();
            if !self.indexes.contains_key(owner) { self.add_class(owner, classes)?; }
            let index = &self.indexes[owner];
            match &access {
                Access::Class(_) | Access::New(_) => index.check_class(&caller.owner)?,
                Access::Field(key, is_static, write) => index.check_field(key, &caller, *is_static, *write)?,
                Access::Call(key, is_static) => index.check_access(key, &caller.owner, *is_static)?,
            }
            // JVMS §5.5. Проверка типа не требует инициализации. Активное
            // обращение может встретиться позже, когда класс уже в индексе.
            if matches!(access, Access::New(_) | Access::Field(_, true, _) | Access::Call(_, true))
                && self.active_classes.insert(owner.clone()) {
                let init = Member { owner: owner.clone(), name: "<clinit>".into(), desc: "()V".into() };
                if index.has_method(&init) { self.add_method(init, classes)?; }
            }
            // Ядро может вызвать слушатель только у созданного объекта.
            // Один лишь вызов статической функции такого объекта не создаёт.
            if matches!(access, Access::New(_)) && instances.insert(owner.clone()) {
                let listeners: Vec<_> = classes[owner].interfaces.iter()
                    .filter_map(|i| crate::api::fabric::listener_method(owner, i)).collect();
                for key in listeners { self.add_method(key, classes)?; }
                crate::api::fabric::validate_listeners(&classes[owner])?;
            }
            if let Access::Call(key, _) = access { self.add_method(key, classes)?; }
        }
        // implements ссылается на тип и без instanceof в инструкциях.
        // Маркеры не имеют родителей или членов, рекурсия не нужна.
        let interfaces: BTreeSet<_> = classes.values().flat_map(|c| &c.interfaces)
            .filter(|name| self.names.contains_key(*name) && !classes.contains_key(*name)).cloned().collect();
        for name in interfaces { self.add_class(&name, classes)?; }
        Ok(())
    }
}
