//! Отдельные библиотеки в mods/. Сами ничего не запускают. Каждый мод получает
//! только явно указанные в depends классы и собственное состояние этих классов.
//! Формат описания https://wiki.fabricmc.net/documentation:fabric_mod_json_spec
mod dispatch;
use std::collections::{BTreeMap, BTreeSet, VecDeque};

use crate::class::{Class, Form, LibraryClass, Literal, Member, Method};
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
        let mut jar = crate::root_archive(&bytes, crate::Kind::Fabric)?;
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
            active_classes: BTreeSet::new(), requests: VecDeque::new(), main_virtual: BTreeSet::new(),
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
    Call(Member, Mode),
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
    main_virtual: BTreeSet<Member>,
}

impl Work<'_> {
    // Только статически видимые ссылки. Ни один вызов на стороне библиотеки
    // не должен давать доступ к закрытым полям кода, который её подключил.
    fn follow(&mut self, method: &Method, classes: &BTreeMap<Text, Class>, external: bool) -> Result<()> {
        for op in &method.ops {
            let access = match op {
                Op::New(name) => Access::New(name.clone()),
                Op::Const(Literal::Class(name)) | Op::GuestArrayNew(name) |
                Op::Cast(name) | Op::InstanceOf(name) => Access::Class(name.clone()),
                Op::Field { key, static_, write } => Access::Field(key.clone(), *static_, *write),
                Op::Call(call) | Op::DelegateRecord(call) => Access::Call(call.member.clone(), call.mode),
                Op::Lambda(lambda) => Access::Call(lambda.target.member.clone(), lambda.target.mode),
                _ => continue,
            };
            // Массив не объявляет отдельный class-файл. Проверяем права
            // на тип элемента, не запуская его статический инициализатор.
            let element = crate::arrays::component(access.owner());
            let owner = element.unwrap_or(access.owner());
            if let Some((name,_)) = self.names.get_key_value(owner) {
                let required = if element.is_some() { Access::Class(name.clone()) } else { access };
                self.requests.push_back((method.key.clone(), required));
            } else if external && classes.contains_key(owner) {
                return Err("внешняя библиотека ссылается на классы основного мода".into());
            } else if !external && let Access::Call(key, Mode::Virtual) = access
                && classes.get(&key.owner).is_some_and(|c| !c.interfaces.is_empty()) {
                self.main_virtual.insert(key);
            }
        }
        Ok(())
    }

    // Список родителей нужен для выбора наиболее конкретной реализации
    // и порядка инициализации (§5.5). Явный стек ограничен MAX_CLASSES.
    // Библиотека с циклом не может исчерпать стек процесса.
    fn hierarchy(&mut self, root: &Text, classes: &mut BTreeMap<Text, Class>) -> Result<()> {
        let mut path = vec![(root.clone(),0)];
        while let Some((owner, next)) = path.last_mut() {
            if let Some(name) = classes[owner].interfaces.get(*next).cloned() {
                *next += 1;
                if !self.names.contains_key(&name) {
                    if matches!(classes[owner].form,Form::Interface { .. })
                        && !matches!(name.as_ref(), "java/io/Serializable" | "java/lang/Cloneable") {
                        return Err(format!("неподдерживаемый родитель интерфейса {owner} ({name})"));
                    }
                    continue;
                }
                if path.iter().any(|(n,_)| n == &name) {
                    return Err(format!("цикл наследования интерфейсов ({name})"));
                }
                if !self.indexes.contains_key(&name) {
                    self.read_class(&name, classes)?;
                    path.push((name,0));
                }
                continue;
            }
            let mut seen = BTreeSet::new();
            let mut ancestors = Vec::new();
            for name in &classes[owner].interfaces {
                if let Some(parent) = classes.get(name) {
                    if !matches!(parent.form,Form::Interface { .. }) {
                        return Err(format!("{name} не является интерфейсом"));
                    }
                    parent.check_class(owner)?;
                    for item in &parent.ancestors {
                        if seen.insert(item.clone()) { ancestors.push(item.clone()); }
                    }
                }
                if seen.insert(name.clone()) { ancestors.push(name.clone()); }
            }
            if ancestors.len() > 128 { return Err(format!("слишком много предков класса {owner}")); }
            classes.get_mut(owner).expect("класс в обходе").ancestors = ancestors;
            path.pop();
        }
        Ok(())
    }

    fn add_class(&mut self, name: &Text, classes: &mut BTreeMap<Text, Class>) -> Result<()> {
        self.read_class(name, classes)?;
        self.hierarchy(name, classes)
    }

    fn read_class(&mut self, name: &Text, classes: &mut BTreeMap<Text, Class>) -> Result<()> {
        if classes.len() >= MAX_CLASSES { return Err("больше 128 классов вместе с библиотеками".into()); }
        let file = format!("{name}.class");
        let bytes = resource(&mut self.archives[self.names[name]], &file, self.limits.code_left.min(MAX_CLASS))?;
        self.limits.code_left -= bytes.len();
        let (class, index) = LibraryClass::parse(&bytes).map_err(|e| format!("библиотека {name} ({e})"))?;
        if class.name != *name { return Err(format!("имя класса не совпадает с путём ({file})")); }
        if !matches!(class.parent.as_ref(), "java/lang/Object" | crate::class::record::PARENT) {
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

    fn activate(&mut self, owner: &Text, classes: &mut BTreeMap<Text, Class>) -> Result<()> {
        if !self.active_classes.insert(owner.clone()) { return Ok(()); }
        let init = Member { owner: owner.clone(), name: "<clinit>".into(), desc: "()V".into() };
        if self.indexes[owner].has_method(&init) { self.add_method(init, classes)?; }
        Ok(())
    }

    // Внешний интерфейс с реализацией метода может содержать обязательный
    // <clinit>. Его связи проверяем заранее, а само тело запускает исполнитель.
    fn defaults(&mut self, owner: &Text, classes: &mut BTreeMap<Text, Class>) -> Result<()> {
        if matches!(classes[owner].form,Form::Interface { .. }) { return Ok(()); }
        for name in classes[owner].ancestors.clone() {
            if self.indexes.contains_key(&name)
                && classes[&name].form == (Form::Interface { has_default:true }) {
                self.activate(&name,classes)?;
            }
        }
        Ok(())
    }

    fn finish(mut self, classes: &mut BTreeMap<Text, Class>) -> Result<()> {
        let mut calls = dispatch::Calls::default();
        let mut instances = BTreeSet::new();
        // В основном моде переводим все методы. В библиотеке класс,
        // упомянутый только в имени типа, ещё не требует инициализации.
        for owner in classes.keys().cloned().collect::<Vec<_>>() {
            self.hierarchy(&owner, classes)?;
            self.defaults(&owner, classes)?;
            if classes[&owner].form == Form::Concrete { instances.insert(owner); }
        }
        // invokevirtual может указывать на класс мода, хотя тело
        // метода объявлено в интерфейсе одной из его библиотек.
        for key in std::mem::take(&mut self.main_virtual) {
            self.bind_main(&key,&mut calls,classes)?;
        }
        while let Some((caller, access)) = self.requests.pop_front() {
            let owner = access.owner();
            if !self.indexes.contains_key(owner) { self.add_class(owner, classes)?; }
            let index = &self.indexes[owner];
            match &access {
                Access::Class(_) => index.check_class(&caller.owner)?,
                Access::New(_) => index.check_new(&caller.owner)?,
                Access::Field(key, is_static, write) => index.check_field(key, &caller, *is_static, *write)?,
                Access::Call(key, mode) => {
                    if *mode != Mode::Static && self.bind_instance(&caller,key,*mode,&mut calls,&instances,classes)? {
                        continue;
                    }
                    self.indexes[owner].check_access(key, &caller.owner, *mode == Mode::Static)?;
                }
            }
            // JVMS §5.5. Проверка типа не требует инициализации. Активное
            // обращение может встретиться позже, когда класс уже в индексе.
            if matches!(access, Access::New(_) | Access::Field(_, true, _) | Access::Call(_, Mode::Static))
                && !self.active_classes.contains(owner) {
                self.activate(owner, classes)?;
                self.defaults(owner, classes)?;
            }
            // Ядро может вызвать слушатель только у созданного объекта.
            // Один лишь вызов статической функции такого объекта не создаёт.
            if matches!(access, Access::New(_)) && instances.insert(owner.clone()) {
                self.bind_receiver(owner, &mut calls, classes)?;
                let listeners: Vec<_> = classes[owner].interfaces.iter()
                    .filter_map(|i| crate::api::fabric::listener_method(owner, i)).collect();
                for key in listeners { self.add_method(key, classes)?; }
                crate::api::fabric::validate_listeners(&classes[owner])?;
            }
            if let Access::Call(key, _) = access { self.add_method(key, classes)?; }
        }
        calls.finish(classes)?;
        Ok(())
    }
}
