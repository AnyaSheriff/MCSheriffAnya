//! Один экземпляр на JAR. События получают снимок участника и возвращают
//! действия только после успешного вызова. Никаких ссылок на мир у гостя нет.
use std::collections::BTreeMap;
use std::sync::Arc;

pub(crate) mod bukkit;
pub(crate) mod startup;
mod completion;
pub use completion::valid_arguments as valid_completion_parts;
pub(crate) mod tasks;

use crate::class::{Class, EventHandler, Literal, Member, Method, Priority, Type};
use crate::descriptor::{Descriptor, Init};
use crate::translate::{Lambda, Mode, Op};
use crate::{Command, Info, Kind, Result, Text, api, loader};

pub(crate) const MAX_VALUES: usize = 4096;
const MAX_OBJECTS: usize = 1024;
pub(crate) const MAX_STRING: usize = 4096;
pub(crate) const MAX_CALLBACKS: usize = 128;
pub(crate) const MAX_ACTIONS: usize = 64;
pub(crate) const MAX_DEPTH: usize = 32;

/// Вид исполнителя не зависит от того, чьи права использует команда.
/// У консоли и командного блока нет UUID, но их интерфейсы различаются.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ActorKind {
    Player(String),
    Console,
    CommandBlock,
}

#[derive(Debug, Clone)]
pub struct Actor {
    pub name: String,
    pub kind: ActorKind,
    pub level: u8,
}

impl Actor {
    pub(crate) fn uuid(&self) -> Option<&str> {
        match &self.kind {
            ActorKind::Player(id) => Some(id),
            ActorKind::Console | ActorKind::CommandBlock => None,
        }
    }
}

/// Снимок перед разрушением. Сам мир и содержимое контейнера сюда не попадают.
#[derive(Debug, Clone)]
pub struct Block {
    pub pos: [i32; 3],
    pub material: String,
    pub has_entity: bool,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Action {
    Log(String),
    Broadcast(String),
    Message { uuid: String, text: String },
    Reply(String),
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Output {
    pub actions: Vec<Action>,
    pub cancelled: bool,
    pub replacement: Option<String>,
    pub success: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Hook {
    Start, Stop, Join, Quit, Chat, Break, BeforeBreak, AfterBreak, BreakCancelled,
    Starting, Started, Stopping, Stopped, TickStart, TickEnd, Connect, Disconnect, Commands,
    PlayerJoin, PlayerLeave, TickHead, TickReturn,
}

/// Фазы одного такта. Планировщик выполняет задачи после входящих
/// действий игроков, события Fabric окружают всю работу такта.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TickPart { Start, Tasks, End }

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Handle {
    Logger, ServerLogger, NamedLogger(Text), Slf4jLogger(Text), Print, ErrorPrint,
    Server, Manager, Scheduler, Context, Loader, Dedicated, ClientEnvironment, Description,
    Actor(u64), Event(u64), Source(u64), Connection(u64),
    Block(u64), Material(Text), World(u64), BlockState(u64), BlockEntity(u64),
    Command(Text), Hook(Hook), Task(tasks::TaskHandle), Dispatcher, Registry, Environment, Sender,
    FabricInfo(api::fabric_metadata::View),
    Style(std::sync::Arc<api::style::Style>), Gray, Uuid(Text),
    Class(Text), BoxedInt(i32), BoxedLong(i64), BoxedBool(bool),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Value { Null, Int(i32), Long(i64), Float(u32), Double(u64), Str(Text), Ref(usize), Host(Handle) }

impl Value {
    pub fn literal(lit: &Literal) -> Result<Self> {
        Ok(match lit {
            Literal::Class(s) => Self::Host(Handle::Class(s.clone())),
            Literal::Integer(n) => Self::Int(*n),
            Literal::Long(n) => Self::Long(*n),
            Literal::Float(n) => Self::Float(*n),
            Literal::Double(n) => Self::Double(*n),
            Literal::String(s) if s.len() <= MAX_STRING => Self::Str(s.clone()),
            Literal::String(_) => return Err("слишком длинная строка".into()),
        })
    }

    pub fn wide(&self) -> bool { matches!(self, Self::Long(_) | Self::Double(_)) }

    pub fn check(&self, ty: Type) -> Result<()> {
        if matches!((self,ty), (Self::Int(_),Type::Int) | (Self::Long(_),Type::Long)
            | (Self::Float(_),Type::Float) | (Self::Double(_), Type::Double)
            | (Self::Null|Self::Str(_)|Self::Ref(_)|Self::Host(_),Type::Ref)) {
            Ok(())
        } else { Err("тип значения не соответствует сигнатуре".into()) }
    }

    pub fn int(&self) -> Result<i32> {
        if let Value::Int(i) = self { Ok(*i) } else { Err("ожидается int".into()) }
    }
    pub fn long(&self) -> Result<i64> {
        if let Value::Long(i) = self { Ok(*i) } else { Err("ожидается long".into()) }
    }
    pub fn string(&self) -> Result<&str> {
        if let Value::Str(s) = self { Ok(s) } else { Err("ожидается строка".into()) }
    }
    pub fn text(s: impl Into<Text>) -> Result<Self> {
        let s = s.into();
        if s.len() > MAX_STRING { return Err("слишком длинная строка".into()); }
        Ok(Self::Str(s))
    }
    pub fn display(&self) -> Result<String> {
        match self {
            Self::Host(Handle::Dedicated) => Ok("SERVER".into()),
            Self::Host(Handle::ClientEnvironment) => Ok("CLIENT".into()),
            Self::Int(n)|Self::Host(Handle::BoxedInt(n)) => Ok(n.to_string()),
            Self::Long(n)|Self::Host(Handle::BoxedLong(n)) => Ok(n.to_string()),
            Self::Host(Handle::BoxedBool(b)) => Ok(b.to_string()),
            Self::Null => Ok("null".into()),
            Self::Str(s)|Self::Host(Handle::Uuid(s)|Handle::Material(s)) => Ok(s.to_string()),
            Self::Host(Handle::Style(s)) => Ok(s.display().into()),
            Self::Host(Handle::Gray) => Ok("§7".into()),
            _ => Err("неподдерживаемое преобразование объекта в строку".into()),
        }
    }
}

pub(crate) enum Object {
    Instance { class: Text, fields: BTreeMap<Member,Value> },
    // До возврата из конструктора к компонентам нет доступа извне.
    PendingRecord { class: Text, fields: BTreeMap<Member,Value>, started: bool },
    Lambda { site: Lambda, captured: Vec<Value> },
    Array(Vec<Value>),
    StringArray(Vec<Value>),
    GuestArray { element: Text, items: Vec<Value> },
    PrimitiveArray(crate::arrays::PrimitiveArray),
    Collection(api::collections::Collection),
    Iterator { source: Value, revision: u64, index: usize },
    Buffer(String),
    Io(api::io::Resource),
    GameText { text: Text, style: Option<std::sync::Arc<api::style::Style>> },
    Literal { name: Text, executor: Value },
}

impl Object {
    fn size(&self) -> usize {
        match self {
            Self::Instance { fields,.. } | Self::PendingRecord { fields,.. } => fields.len(),
            Self::Lambda { captured,.. } => captured.len(),
            Self::Array(a)|Self::StringArray(a)|Self::GuestArray { items:a, .. } => a.len(),
            Self::PrimitiveArray(a) => a.data.len(),
            Self::Collection(c) => c.slots(),
            _ => 1,
        }
    }
}

#[derive(Clone)]
pub(crate) struct Callback {
    pub receiver: Value,
    pub method: Option<Member>,
}

impl Callback {
    pub fn function(value: &Value) -> Self {
        Self { receiver: value.clone(), method: None }
    }
}

struct Listener {
    hook: Hook,
    callback: Callback,
    handler: EventHandler,
}

// Один вызов может продолжиться после обработчиков других плагинов.
// Повторное получение управления не пополняет бюджет и не меняет снимок.
#[derive(Default)]
struct Budget {
    serial: Option<u64>,
    fuel: usize,
    messages: usize,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Initialization { Running, Ready, Failed }

#[derive(Default)]
pub(crate) struct State {
    pub io: Option<Arc<dyn crate::GuestIo>>,
    pub enabled: bool,
    stopping: bool,
    disabled: bool,
    stopped: bool,
    open_tick: Option<u64>,
    pending_tick: Option<(u64, Hook, Budget)>,
    pub initialization: BTreeMap<Text, Initialization>,
    statics: BTreeMap<Member,Value>,
    pub roots: Vec<Value>,
    listeners: Vec<Listener>,
    pub commands: Vec<Command>,
    pub executors: BTreeMap<String, Callback>,
    pub completers: BTreeMap<String, Callback>,
    pub tasks: tasks::Tasks,
    pub fabric_mods: Arc<[crate::FabricMod]>,
    libraries: Arc<[crate::FabricMod]>,
    pub serial: u64,
    pub tick: u64,
    pub online: i32,
    objects: Vec<Option<Object>>,
    free: Vec<usize>,
    values: usize,
}

impl State {
    pub(crate) fn check_capacity(&self, size: usize) -> Result<()> {
        if size > MAX_VALUES - self.values { return Err("лимит полей и элементов массивов JAR".into()); }
        Ok(())
    }

    pub fn install_statics(&mut self, fields: BTreeMap<Member, Value>) -> Result<()> {
        self.check_capacity(fields.len())?;
        if fields.keys().any(|k| self.statics.contains_key(k)) {
            return Err("повторная установка статических полей".into());
        }
        self.values += fields.len();
        self.statics.extend(fields);
        Ok(())
    }

    pub fn static_field(&mut self, key: &Member) -> Option<&mut Value> {
        self.statics.get_mut(key)
    }

    pub fn discard_statics(&mut self, class: &Class) {
        for field in &class.fields {
            if field.static_ && self.statics.remove(&field.key).is_some() { self.values -= 1; }
        }
    }

    pub(crate) fn check_allocation(&self, size: usize) -> Result<()> {
        self.check_capacity(size)?;
        if self.free.is_empty() && self.objects.len() >= MAX_OBJECTS { return Err("лимит объектов JAR".into()); }
        Ok(())
    }

    pub fn allocate(&mut self, obj: Object) -> Result<Value> {
        let size = obj.size();
        self.check_allocation(size)?;
        let index = if let Some(index) = self.free.pop() {
            self.objects[index] = Some(obj);
            index
        } else {
            self.objects.push(Some(obj));
            self.objects.len() - 1
        };
        self.values += size;
        Ok(Value::Ref(index))
    }

    pub fn get(&self, v: &Value) -> Result<&Object> {
        let Value::Ref(index) = v else { return Err("ожидается ссылка на объект".into()) };
        self.objects.get(*index).and_then(Option::as_ref).ok_or_else(|| "недействительный объект".into())
    }

    pub fn get_mut(&mut self, v: &Value) -> Result<&mut Object> {
        let Value::Ref(index) = v else { return Err("ожидается ссылка на объект".into()) };
        self.objects.get_mut(*index).and_then(Option::as_mut).ok_or_else(|| "недействительный объект".into())
    }

    pub fn collection(&mut self, this: &Value, key: &Member, args: &[Value]) -> Result<Option<Value>> {
        let free = MAX_VALUES - self.values;
        let Object::Collection(c) = self.get_mut(this)? else { return Err("ожидается коллекция".into()) };
        let before = c.slots();
        let result = c.apply(key, args, free)?;
        let after = c.slots();
        self.values = self.values - before + after;
        Ok(result)
    }

    // Метки вместо подсчёта ссылок. Цикл вида plugin -> lambda -> plugin
    // не удерживает временные аргументы между командами.
    fn collect(&mut self) {
        let mut alive = vec![false; self.objects.len()];
        let mut pending = Vec::new();
        let mark = |v: &Value, work: &mut Vec<usize>| if let Value::Ref(i) = v { work.push(*i) };
        for v in self.roots.iter().chain(self.statics.values()) { mark(v, &mut pending); }
        for c in self.executors.values().chain(self.completers.values())
            .chain(self.listeners.iter().map(|l| &l.callback)).chain(self.tasks.callbacks()) {
            mark(&c.receiver, &mut pending);
        }
        while let Some(i) = pending.pop() {
            if alive[i] { continue; }
            alive[i] = true;
            match &self.objects[i] {
                Some(Object::Instance { fields, .. } | Object::PendingRecord { fields, .. }) => for v in fields.values() { mark(v, &mut pending); },
                Some(Object::Array(a)|Object::StringArray(a)|Object::GuestArray { items:a, .. }
                    |Object::Lambda { captured:a, .. }) => for v in a { mark(v, &mut pending); },
                Some(Object::Collection(c)) => for v in c.values() { mark(v, &mut pending); },
                Some(Object::Iterator { source, .. }) => mark(source, &mut pending),
                Some(Object::Literal { executor, .. }) => mark(executor, &mut pending),
                _ => (),
            }
        }
        for (i, slot) in self.objects.iter_mut().enumerate() {
            if !alive[i] && let Some(obj) = slot.take() {
                self.values -= obj.size();
                self.free.push(i);
            }
        }
        debug_assert_eq!(self.values, self.statics.len() + self.objects.iter().flatten().map(Object::size).sum::<usize>());
    }
}

pub(crate) const JAVA_PLUGIN: &str = "org/bukkit/plugin/java/JavaPlugin";

pub(crate) struct Program {
    pub descriptor: Descriptor,
    pub classes: BTreeMap<Text, Class>,
    pub bindings: BTreeMap<Member,api::Builtin>,
}

impl Init {
    fn method(self) -> (&'static str, &'static str) {
        match self {
            Init::Main => ("net/fabricmc/api/ModInitializer", "onInitialize"),
            Init::Server => ("net/fabricmc/api/DedicatedServerModInitializer", "onInitializeServer"),
            Init::Mod => ("ru/mcsa/modapi/Mod", "initialize"),
            Init::Plugin => (JAVA_PLUGIN, "onEnable"),
        }
    }

    fn descriptor(self) -> &'static str {
        if matches!(self, Init::Mod) { "(Lru/mcsa/modapi/Context;)V" } else { "()V" }
    }
}

/// Проверяет перевод и связи без создания объектов и вызовов расширения.
/// Конфликты команд и логику обработчиков проверяет только реальная загрузка.
pub fn check(kind: Kind, bytes: &[u8]) -> Result<Info> {
    Ok(Program::read(kind, bytes, &crate::Libraries::default())?.descriptor.info)
}

impl Program {
    fn read(kind: Kind, bytes: &[u8], libraries: &crate::Libraries) -> Result<Self> {
        let (descriptor, classes) = loader::read(kind, bytes, loader::Mode::Translate, libraries)?;
        let mut program = Self { descriptor, classes, bindings: BTreeMap::new() };
        program.bindings = program.link()?;
        Ok(program)
    }

    pub fn method(&self, key: &Member) -> Option<&Method> {
        self.classes.get(&key.owner)?.methods.iter().find(|m| m.key == *key)
    }

    pub fn plugin_class(&self, owner: &str) -> bool {
        self.classes.get(owner).is_some_and(|c| c.parent.as_ref() == JAVA_PLUGIN)
    }

    fn link(&self) -> Result<BTreeMap<Member,api::Builtin>> {
        let mut bindings = BTreeMap::new();
        for (owner, init) in &self.descriptor.entries {
            let c = self.classes.get(owner.as_str()).ok_or_else(|| format!("нет главного класса {owner}"))?;
            if !c.public { return Err(format!("главный класс {owner} должен быть публичным")); }
            let (interface, method) = init.method();
            let plugin = matches!(init, Init::Plugin);
            if (plugin && c.parent.as_ref() != JAVA_PLUGIN)
                || (!plugin && !c.interfaces.iter().any(|i| i.as_ref() == interface)) {
                return Err(format!("{owner} не реализует {interface}"));
            }
            for (name, desc, optional) in [("<init>", "()V", false), (method, init.descriptor(), plugin)] {
                let key = Member { owner: c.name.clone(), name: name.into(), desc: desc.into() };
                match self.method(&key) {
                    Some(m) if m.public && !m.static_ => (),
                    None if optional => (),
                    _ => return Err(format!("нужен публичный метод экземпляра {key}")),
                }
            }
        }
        for class in self.classes.values() {
            class.check_interfaces(&self.classes)?;
            for method in &class.methods {
                for op in &method.ops {
                    // JVMS §5.4.4. Массив не делает скрытый класс доступным
                    // из чужого пакета. То же правило действует для clone.
                    let owner = match op {
                        Op::Call(call) | Op::DelegateRecord(call) => Some(&call.member.owner),
                        Op::Lambda(site) => Some(&site.target.member.owner),
                        Op::Field { key, .. } => Some(&key.owner),
                        Op::Const(Literal::Class(name)) | Op::New(name) | Op::GuestArrayNew(name)
                            | Op::Cast(name) | Op::InstanceOf(name) => Some(name),
                        _ => None,
                    };
                    if let Some(name) = owner {
                        let target = crate::arrays::component(name).unwrap_or(name);
                        if let Some(ty) = self.classes.get(target) { ty.check_class(&class.name)?; }
                        if name.starts_with('[') && !api::known_class(self,name) {
                            return Err(format!("неподдерживаемый тип массива {name}"));
                        }
                    }
                    match op {
                        Op::Call(call) | Op::DelegateRecord(call) => self.link_call(call, &mut bindings)?,
                        Op::Lambda(lambda) => self.link_call(&lambda.target, &mut bindings)?,
                        Op::Const(Literal::Class(name)) if !api::known_class(self, name) =>
                            return Err(format!("неподдерживаемый литерал класса {name}")),
                        Op::GuestArrayNew(name) if !api::guest_component(self,name) =>
                            return Err(format!("неподдерживаемый массив {name}")),
                        Op::New(name) if self.classes.get(name).is_some_and(|c| c.form != crate::class::Form::Concrete) =>
                            return Err(format!("нельзя создать экземпляр интерфейса или абстрактного класса {name}")),
                        Op::New(name) if !self.classes.contains_key(name) && name.as_ref() != "java/lang/StringBuilder"
                            && api::collections::Collection::new(name).is_none() =>
                            return Err(format!("нет конструктора класса {name}")),
                        Op::Field { key, static_, write } => {
                            let own = self.classes.get(&key.owner).is_some_and(|c| c.fields.iter().any(|f| f.key == *key && f.static_ == *static_));
                            if !own && (*write || !static_ || api::constant(key).is_none()) {
                                return Err(format!("поле не поддерживается ({key})"));
                            }
                        }
                        _ => (),
                    }
                }
            }
        }
        Ok(bindings)
    }

    fn link_call(&self, call: &crate::translate::Call, bindings: &mut BTreeMap<Member,api::Builtin>) -> Result<()> {
        let key = call.target();
        if key.name.as_ref() == "<clinit>" { return Err("прямой вызов инициализатора класса".into()); }
        if call.mode == Mode::Virtual && self.classes.get(&key.owner)
            .is_some_and(|c| c.dispatch.contains_key(key)) {
            return Ok(());
        }
        if let Some(method) = self.method(key) {
            if method.static_ != (call.mode == Mode::Static) { return Err(format!("неверный вызов {key}")); }
        } else {
            if call.special.is_some() { return Err(format!("нет реализации метода интерфейса {key}")); }
            let function = api::resolve(key, self.plugin_class(&key.owner), call.mode)
                .or_else(|| api::guest_clone(self, key, call.mode))
                .ok_or_else(|| format!("нет поддержки метода {key}"))?;
            bindings.insert(key.clone(),function);
        }
        Ok(())
    }
}

#[derive(Default, Clone)]
pub(crate) struct Input {
    pub actor: Option<Actor>,
    pub block: Option<Block>,
    pub command: String,
    pub args: Vec<String>,
    pub message: String,
}

pub(crate) struct Run<'a> {
    pub program: &'a Program,
    pub state: &'a mut State,
    pub input: Input,
    pub output: Output,
    pub fuel: usize,
    pub enabling: bool,
    pub completing: bool,
}

pub struct Plugin {
    program: Program,
    state: State,
}

// В лимит getAllMods входит и сам мод. При замене старый контейнер
// с тем же id уступает ему место. Во входном списке все id должны быть разными.
fn check_fabric_peers(peers: &[crate::FabricMod], current: &crate::FabricMod) -> Result<()> {
    let limit = api::collections::LIMIT;
    if peers.len() > limit || (peers.len() == limit && !peers.iter().any(|m| m.id() == current.id())) {
        return Err(format!("в списке Fabric больше {limit} модов"));
    }
    let mut owners = BTreeMap::new();
    for peer in peers {
        for id in peer.ids() {
            if let Some(owner) = owners.insert(id, peer.id()) {
                return Err(format!("повтор id Fabric ({id}) у модов {owner} и {}", peer.id()));
            }
        }
    }
    // При замене можно оставить себе псевдонимы прежней версии.
    // Занимать чужой основной id или псевдоним нельзя.
    for id in current.ids() {
        if let Some(&owner) = owners.get(id) && owner != current.id() {
            return Err(format!("id Fabric ({id}) уже занят модом {owner}"));
        }
    }
    Ok(())
}

fn initial_fabric_mods(current: crate::FabricMod, peers: &[crate::FabricMod],
                       libraries: &[crate::FabricMod]) -> Result<Arc<[crate::FabricMod]>> {
    if libraries.iter().any(|lib| lib.id() == current.id()) {
        return Err(format!("id {} уже занят библиотекой Fabric", current.id()));
    }
    let mut mods: Vec<_> = peers.iter().chain(libraries).cloned().collect();
    check_fabric_peers(&mods, &current)?;
    // При перезагрузке хост ставит мод после остальных модов. Библиотеки
    // должны оставаться последними, как при запуске и в update_mods.
    mods.retain(|m| m.id() != current.id());
    mods.insert(mods.len() - libraries.len(), current);
    Ok(mods.into())
}

impl Plugin {
    pub fn load(kind: Kind, bytes: &[u8], tick: u64, online: i32) -> Result<(Self,Output)> {
        Self::load_with_mods(kind, bytes, tick, online, &[])
    }

    pub fn load_with_mods(kind: Kind, bytes: &[u8], tick: u64, online: i32, peers: &[crate::FabricMod]) -> Result<(Self,Output)> {
        Self::load_with_libraries(kind, bytes, tick, online, peers, &crate::Libraries::default())
    }

    pub fn load_with_libraries(kind: Kind, bytes: &[u8], tick: u64, online: i32,
                               peers: &[crate::FabricMod], libraries: &crate::Libraries) -> Result<(Self,Output)> {
        Self::load_with_io(kind, bytes, tick, online, peers, libraries, None)
    }

    /// Разрешения одного экземпляра задаёт хост до первого вызова кода гостя.
    /// При отсутствии обработчика операции с файлами и сетью запрещены.
    pub fn load_with_io(kind: Kind, bytes: &[u8], tick: u64, online: i32,
                        peers: &[crate::FabricMod], libraries: &crate::Libraries,
                        io: Option<Arc<dyn crate::GuestIo>>) -> Result<(Self,Output)> {
        let mut plugin = Self::translate(kind, bytes, tick, online, peers, libraries)?;
        plugin.state.io = io;
        let output = plugin.run(Input::default(), |run| run.enable())?;
        Ok((plugin,output))
    }

    fn translate(kind: Kind, bytes: &[u8], tick: u64, online: i32,
                 peers: &[crate::FabricMod], libraries: &crate::Libraries) -> Result<Self> {
        let program = Program::read(kind, bytes, libraries)?;
        let mut state = State { commands: program.descriptor.commands.clone(), tick, online, ..State::default() };
        // Во время инициализации мод уже видит себя. В случае ошибки список
        // у остальных экземпляров не изменится.
        if let Some(current) = crate::FabricMod::from_descriptor(&program.descriptor) {
            state.libraries = libraries.containers().cloned().collect();
            state.fabric_mods = initial_fabric_mods(current, peers, &state.libraries)?;
        }
        Ok(Self { program, state })
    }

    pub fn info(&self) -> &Info { &self.program.descriptor.info }
    pub fn fabric_mod(&self) -> Option<crate::FabricMod> {
        self.state.fabric_mods.iter().find(|m| m.id() == self.info().name).cloned()
    }
    /// Новый снимок должен сохранить исходный контейнер этого экземпляра.
    /// При отказе прежний снимок остаётся доступен без изменений.
    pub fn update_mods(&mut self, mods: Arc<[crate::FabricMod]>) -> Result<()> {
        if self.info().kind != Kind::Fabric { return Ok(()); }
        let current = self.fabric_mod().ok_or("нет описания мода Fabric")?;
        let mods = if self.state.libraries.is_empty() { mods } else {
            mods.iter().chain(self.state.libraries.iter()).cloned().collect()
        };
        check_fabric_peers(&mods, &current)?;
        if !mods.contains(&current) { return Err("нет текущего мода в списке".into()); }
        self.state.fabric_mods = mods;
        Ok(())
    }
    pub fn commands(&self) -> &[Command] { &self.state.commands }
    pub fn snapshot(&mut self, now: u64, online: i32) {
        self.state.tick = now;
        self.state.online = online;
    }
    pub fn wants_tick(&self, now: u64) -> bool {
        !self.state.stopping && (self.state.tasks.wants_tick(now) || self.watches_ticks())
    }

    pub fn watches_ticks(&self) -> bool {
        self.state.listeners.iter().any(|l| matches!(l.hook,
            Hook::TickHead | Hook::TickStart | Hook::TickEnd | Hook::TickReturn))
    }

    pub fn wants_tick_part(&self, now: u64, part: TickPart) -> bool {
        !self.state.stopping && match part {
            TickPart::Start => self.state.open_tick != Some(now) && self.watches_ticks(),
            TickPart::Tasks => self.state.tasks.wants_tick(now),
            TickPart::End => self.state.open_tick == Some(now),
        }
    }

    fn run(&mut self, input: Input, f: impl FnOnce(&mut Run<'_>) -> Result<()>) -> Result<Output> {
        self.run_part(input, &mut Budget::default(), f)
    }

    fn run_part(&mut self, input: Input, budget: &mut Budget,
                f: impl FnOnce(&mut Run<'_>) -> Result<()>) -> Result<Output> {
        if let Some(serial) = budget.serial {
            if self.state.serial != serial { return Err("событие уже завершено".into()); }
        } else {
            self.state.serial = self.state.serial.wrapping_add(1);
            budget.serial = Some(self.state.serial);
            budget.fuel = 50000;
        }
        let mut run = Run {
            program: &self.program, state: &mut self.state, input,
            output: Output { success: true, ..Output::default() },
            fuel: budget.fuel, enabling: false, completing: false,
        };
        // Стек гостя уже освобождён и при ошибке. Собираем временные
        // объекты до возврата ошибки, иначе они займут лимит следующего вызова.
        let result = f(&mut run);
        run.state.collect();
        budget.fuel = run.fuel;
        result?;
        budget.messages += run.output.actions.len();
        if budget.messages > MAX_ACTIONS { return Err("слишком много сообщений за вызов".into()); }
        Ok(run.output)
    }

    // При перезагрузке посреди такта закрываем его у старого экземпляра.
    // У нового экземпляра нет соответствующего START, поэтому END он пропустит.
    fn shutdown_part(&mut self, f: impl FnOnce(&mut Run<'_>) -> Result<()>) -> Result<Output> {
        let mut actions = Vec::new();
        if self.has_pending_tick_part() { actions = self.finish_tick_part()?.actions; }
        if let Some(now) = self.state.open_tick {
            actions.extend(self.tick_part(now, TickPart::End)?.actions);
        }
        let mut out = self.run(Input::default(), f)?;
        actions.append(&mut out.actions);
        out.actions = actions;
        Ok(out)
    }

    /// При остановке сервера игроки ещё подключены. При ручной выгрузке
    /// тот же порядок событий относится только к этому экземпляру.
    pub fn begin_stopping(&mut self) -> Result<Output> {
        self.shutdown_part(|run| run.begin_stopping())
    }

    pub fn before_save(&mut self) -> Result<Output> {
        self.shutdown_part(|run| run.before_save())
    }

    pub fn watches_stopped(&self) -> bool {
        self.state.listeners.iter().any(|l| l.hook == Hook::Stopped)
    }

    pub fn stop(&mut self) -> Result<Output> {
        self.shutdown_part(|run| {
            run.before_save()?;
            if !run.state.stopped {
                run.state.stopped = true;
                run.fire(Hook::Stopped)?;
            }
            Ok(())
        })
    }

    pub fn tick_part(&mut self, now: u64, part: TickPart) -> Result<Output> {
        let mut out = self.begin_tick_part(now, part)?;
        if self.has_pending_tick_part() {
            out.actions.extend(self.finish_tick_part()?.actions);
        }
        Ok(out)
    }

    /// Хозяин сначала вызывает HEAD у всех модов, затем START у всех.
    /// В конце такта аналогично разделяем END и RETURN. Бюджет общий для пары.
    pub fn begin_tick_part(&mut self, now: u64, part: TickPart) -> Result<Output> {
        if self.has_pending_tick_part() { return Err("не завершён этап такта".into()); }
        if !self.wants_tick_part(now, part) {
            return Ok(Output { success: true, ..Output::default() });
        }
        self.state.tick = now;
        let (first, second) = match part {
            TickPart::Start => {
                self.state.open_tick = Some(now);
                (Hook::TickHead, Hook::TickStart)
            }
            TickPart::Tasks => return self.run(Input::default(), |run| run.run_tasks(now)),
            TickPart::End => {
                self.state.open_tick = None;
                (Hook::TickEnd, Hook::TickReturn)
            }
        };
        let mut budget = Budget::default();
        let out = if self.state.listeners.iter().any(|l| l.hook == first) {
            self.run_part(Input::default(), &mut budget, |run| run.fire(first))?
        } else {
            Output { success: true, ..Output::default() }
        };
        if self.state.listeners.iter().any(|l| l.hook == second) {
            self.state.pending_tick = Some((now, second, budget));
        }
        Ok(out)
    }

    pub fn has_pending_tick_part(&self) -> bool { self.state.pending_tick.is_some() }

    pub fn finish_tick_part(&mut self) -> Result<Output> {
        let (now, hook, mut budget) = self.state.pending_tick.take().ok_or("нет начатого этапа такта")?;
        self.state.tick = now;
        self.run_part(Input::default(), &mut budget, |run| run.fire(hook))
    }

    pub fn tick(&mut self, now: u64) -> Result<Output> {
        let mut out = self.tick_part(now, TickPart::Start)?;
        out.actions.extend(self.tick_part(now, TickPart::Tasks)?.actions);
        out.actions.extend(self.tick_part(now, TickPart::End)?.actions);
        Ok(out)
    }

    pub fn join(&mut self, actor: Actor) -> Result<Output> {
        self.run(Input { actor: Some(actor), ..Input::default() }, |run| {
            run.fire(Hook::Connect)?;
            run.fire(Hook::PlayerJoin)?;
            run.fire(Hook::Join)
        })
    }

    pub fn quit(&mut self, actor: Actor) -> Result<Output> {
        self.run(Input { actor: Some(actor), ..Input::default() }, |run| {
            run.fire(Hook::Disconnect)?;
            run.fire(Hook::PlayerLeave)?;
            run.fire(Hook::Quit)
        })
    }

    pub fn chat(&mut self, actor: Actor, message: &str) -> Result<Output> {
        self.run(Input { actor: Some(actor), message: message.to_string(), ..Input::default() }, |run| run.fire(Hook::Chat))
    }

    fn break_hook(&self, cancelled: bool) -> Hook {
        if cancelled { Hook::BreakCancelled }
        else if self.info().kind == Kind::Bukkit { Hook::Break }
        else { Hook::BeforeBreak }
    }

    pub fn observes_break(&self, cancelled: bool) -> bool {
        let hook = self.break_hook(cancelled);
        self.state.listeners.iter().any(|l| l.hook == hook)
    }

    pub fn block_break(&mut self, actor: Actor, block: Block, cancelled: bool) -> Result<Output> {
        let hook = self.break_hook(cancelled);
        let input = Input { actor: Some(actor), block: Some(block), ..Input::default() };
        self.run(input, |run| run.fire(hook))
    }

    pub fn observes_after_break(&self) -> bool {
        self.state.listeners.iter().any(|l| l.hook == Hook::AfterBreak)
    }

    // AFTER привязан к фактическому изменению мира. Разрешение в BEFORE
    // само по себе ещё не означает, что игроку удалось добыть блок.
    pub fn after_break(&mut self, actor: Actor, original: Block) -> Result<Output> {
        let input = Input { actor: Some(actor), block: Some(original), ..Input::default() };
        self.run(input, |run| run.fire(Hook::AfterBreak))
    }

    pub fn command(&mut self, actor: Actor, label: &str, args: &[String]) -> Result<Output> {
        if args.len() > 256 || args.iter().any(|s| s.len() > MAX_STRING) {
            return Ok(Output { actions: vec![Action::Reply("Слишком длинные аргументы команды".into())], ..Output::default() });
        }
        let spec = self.state.commands.iter().find(|c| c.name.eq_ignore_ascii_case(label))
            .ok_or("команда не зарегистрирована")?.clone();
        if !spec.allows(actor.level) {
            return Ok(Output { actions: vec![Action::Reply("На это у тебя нет прав".into())], ..Output::default() });
        }
        // Bukkit передаёт в onCommand тот же label, что и в onTabComplete.
        // Моды Fabric и команды SDK по-прежнему видят имя из реестра.
        let name = if self.info().kind == Kind::Bukkit { label } else { spec.name.as_str() };
        if spec.literal && !args.is_empty() {
            return Ok(Output { actions: vec![Action::Reply(format!("/{name} не принимает аргументов"))], ..Output::default() });
        }
        let input = Input { actor: Some(actor), command: name.to_string(), args: args.to_vec(), ..Input::default() };
        self.run(input, |run| run.dispatch_command(&spec))
    }
}

pub(crate) const ON_COMMAND: &str = "(Lorg/bukkit/command/CommandSender;Lorg/bukkit/command/Command;Ljava/lang/String;[Ljava/lang/String;)Z";

impl Run<'_> {
    pub fn charge(&mut self, cost: usize) -> Result<()> {
        self.fuel = self.fuel.checked_sub(cost).ok_or("превышен лимит операций JAR")?;
        Ok(())
    }

    pub fn emit(&mut self, a: Action) -> Result<()> {
        if self.completing { return Err("подсказки не могут отправлять сообщения".into()); }
        if self.output.actions.len() >= MAX_ACTIONS { return Err("слишком много сообщений за вызов".into()); }
        let text = match &a {
            Action::Log(s) | Action::Broadcast(s) | Action::Reply(s) | Action::Message { text: s, .. } => s,
        };
        if text.len() > MAX_STRING { return Err("слишком длинное сообщение JAR".into()); }
        self.charge(text.len() / 8)?;
        self.output.actions.push(a);
        Ok(())
    }

    pub fn listen(&mut self, hook: Hook, cb: Callback) -> Result<()> {
        self.listen_event(hook, cb, EventHandler::default())
    }

    pub fn listen_event(&mut self, hook: Hook, callback: Callback, handler: EventHandler) -> Result<()> {
        if !self.enabling || self.state.listeners.len() >= MAX_CALLBACKS {
            return Err("регистрация слушателей разрешена только при запуске, максимум 128".into());
        }
        let index = self.state.listeners.partition_point(|l| l.handler.priority <= handler.priority);
        self.state.listeners.insert(index, Listener { hook, callback, handler });
        Ok(())
    }

    pub fn register(&mut self, spec: Command, cb: Callback) -> Result<()> {
        if !self.enabling || self.state.commands.len() >= 64 || self.state.commands.iter().any(|c| c.name == spec.name) {
            return Err(format!("повтор, поздняя регистрация или лимит команд ({})", spec.name));
        }
        self.state.executors.insert(spec.name.clone(),cb);
        self.state.commands.push(spec);
        Ok(())
    }

    fn enable(&mut self) -> Result<()> {
        self.enabling = true;
        self.initialize_observers()?;
        self.initialize_entries(|_| true)?;
        self.fire(Hook::Commands)?;
        self.fire(Hook::Starting)?;
        self.fire(Hook::Start)?;
        self.fire(Hook::Started)?;
        self.enabling = false;
        Ok(())
    }

    fn initialize_observers(&mut self) -> Result<()> {
        let mut receivers = BTreeMap::new();
        for (method, head) in &self.program.descriptor.observers {
            let receiver = match receivers.entry(method.owner.clone()) {
                std::collections::btree_map::Entry::Occupied(entry) => entry.into_mut(),
                std::collections::btree_map::Entry::Vacant(entry) => {
                    let this = self.new_object(&method.owner, 0)?;
                    self.named(&method.owner, "<init>", "()V", vec![this.clone()])?;
                    entry.insert(this)
                }
            };
            let hook = if *head { Hook::TickHead } else { Hook::TickReturn };
            self.listen(hook, Callback { receiver: receiver.clone(), method: Some(method.clone()) })?;
        }
        Ok(())
    }

    fn initialize_entries(&mut self, selected: impl Fn(Init) -> bool) -> Result<()> {
        for (owner, init) in &self.program.descriptor.entries {
            if !selected(*init) { continue; }
            let c = &self.program.classes[owner.as_str()];
            let (_, method) = init.method();
            let this = self.new_object(&c.name,0)?;
            self.state.roots.push(this.clone());
            self.named(owner, "<init>", "()V", vec![this.clone()])?;
            if matches!(init, Init::Plugin) {
                self.optional(owner, "onLoad", this.clone())?;
                self.state.enabled = true;
                self.optional(owner, method, this.clone())?;
                let key = Member { owner: c.name.clone(), name: "onCommand".into(), desc: ON_COMMAND.into() };
                for spec in &self.state.commands {
                    if !self.state.executors.contains_key(&spec.primary) {
                        if self.program.method(&key).is_none() {
                            return Err(format!("нет обработчика команды {}",spec.primary));
                        }
                        self.state.executors.insert(spec.primary.clone(),Callback { receiver: this.clone(), method: Some(key.clone()) });
                    }
                }
            } else {
                let mut args = vec![this];
                if matches!(init, Init::Mod) { args.push(Value::Host(Handle::Context)); }
                self.named(owner, method, init.descriptor(), args)?;
            }
        }
        Ok(())
    }

    fn begin_stopping(&mut self) -> Result<()> {
        if self.state.stopping { return Ok(()); }
        self.state.stopping = true;
        self.state.pending_tick = None;
        self.state.open_tick = None;
        self.fire(Hook::Stopping)
    }

    fn before_save(&mut self) -> Result<()> {
        self.begin_stopping()?;
        if self.state.disabled { return Ok(()); }
        self.state.disabled = true;
        self.state.tasks.cancel_all();
        self.fire(Hook::Stop)?;
        if self.program.descriptor.info.kind == Kind::Bukkit {
            self.state.enabled = false;
            let owner = &self.program.descriptor.entries[0].0;
            self.optional(owner, "onDisable", self.state.roots[0].clone())?;
        }
        Ok(())
    }

    fn optional(&mut self, owner: &str, method: &str, receiver: Value) -> Result<()> {
        let key = Member { owner: owner.into(), name: method.into(), desc: "()V".into() };
        if self.program.method(&key).is_some() { self.named(owner, method, "()V", vec![receiver])?; }
        Ok(())
    }

    fn fire(&mut self, hook: Hook) -> Result<()> {
        let handlers: Vec<_> = self.state.listeners.iter().filter(|l| l.hook == hook)
            .map(|l| (l.callback.clone(), l.handler)).collect();
        for (cb, handler) in handlers {
            if self.output.cancelled && handler.ignore_cancelled { continue; }
            self.fire_listener(hook, &cb)?;
            if hook == Hook::BeforeBreak && self.output.cancelled { break; }
        }
        Ok(())
    }

    fn fire_listener(&mut self, hook: Hook, cb: &Callback) -> Result<()> {
        use Handle::*;
        let id = self.state.serial;
        if matches!(hook, self::Hook::TickHead | self::Hook::TickReturn) {
            // Проверка при загрузке запрещает читать аргумент CallbackInfo.
            self.callback(cb, vec![Value::Null])?;
            return Ok(());
        }
        if matches!(hook, self::Hook::BeforeBreak | self::Hook::AfterBreak | self::Hook::BreakCancelled) {
            let block = self.input.block.as_ref().ok_or("нет снимка блока")?;
            let mut args = vec![Value::Host(World(id)), Value::Host(Actor(id)), Value::Host(Block(id)),
                Value::Host(BlockState(id))];
            args.push(if block.has_entity { Value::Host(BlockEntity(id)) } else { Value::Null });
            let result = self.callback(cb, args)?;
            if hook == self::Hook::BeforeBreak && result.ok_or("нет ответа на разрушение блока")?.int()? == 0 {
                self.output.cancelled = true;
            }
            return Ok(());
        }
        let handles = match hook {
            self::Hook::Start|self::Hook::Stop => vec![],
            self::Hook::Join|self::Hook::Quit if cb.method.is_none() => vec![Actor(id)],
            self::Hook::Join|self::Hook::Quit|self::Hook::Chat|self::Hook::Break => vec![Event(id)],
            self::Hook::Commands => vec![Dispatcher,Registry,Environment],
            self::Hook::Connect => vec![Connection(id), Sender, Server],
            self::Hook::Disconnect => vec![Connection(id), Server],
            self::Hook::PlayerJoin|self::Hook::PlayerLeave => vec![Actor(id)],
            _ => vec![Server],
        };
        self.callback(cb, handles.into_iter().map(Value::Host).collect())?;
        Ok(())
    }

    fn dispatch_command(&mut self, spec: &Command) -> Result<()> {
        let cb = self.state.executors.get(&spec.primary).ok_or("не найден обработчик команды")?.clone();
        let id = self.state.serial;
        let bukkit = self.program.descriptor.info.kind == Kind::Bukkit;
        let args = if bukkit {
            self.bukkit_arguments(spec)?
        } else { vec![Value::Host(Handle::Event(id))] };
        let result = self.callback(&cb,args)?;
        if let Some(value) = result { self.output.success = value.int()? != 0; }
        if bukkit && !self.output.success && !spec.usage.is_empty() {
            self.emit(Action::Reply(spec.usage.replace("<command>", &self.input.command)))?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::class::{Field, Signature};
    use crate::translate::{Call, Math};

    fn key(owner: &str, name: &str, desc: &str) -> Member {
        Member { owner: owner.into(), name: name.into(), desc: desc.into() }
    }

    // Внутренние операции проверяем без архива. Инициализатор обращается
    // к своему же классу и оставляет ссылку в статическом поле.
    fn probe(fail: bool) -> Plugin {
        let field = key("Probe", "kept", "Ljava/lang/StringBuilder;");
        let builder = "java/lang/StringBuilder";
        let constructor = Call::new(key(builder, "<init>", "()V"), Mode::Special).unwrap();
        let mut ops = vec![
            Op::New(builder.into()), Op::Duplicate { slots: 1, under: 0 }, Op::Call(Box::new(constructor)),
            Op::Field { key: field.clone(), write: true, static_: true },
        ];
        if fail {
            ops.extend([Op::Const(Literal::Integer(1)), Op::Const(Literal::Integer(0)),
                Op::Math(Math::Div), Op::Drop]);
        }
        ops.push(Op::Return(Type::Void));
        let class = Class {
            name: "Probe".into(), form: crate::class::Form::Concrete, ancestors: vec![], dispatch: Default::default(), public: true, parent: "java/lang/Object".into(), interfaces: vec![],
            fields: vec![Field { key: field, static_: true, ty: Type::Ref, initial: None }],
            methods: vec![Method {
                key: key("Probe", "<clinit>", "()V"), signature: Signature::parse("()V").unwrap(),
                public: false, static_: true, event: None, locals: 0, stack: 2, ops,
            }],
        };
        let descriptor = Descriptor {
            info: Info { name: "probe".into(), version: "1".into(), kind: Kind::Bukkit },
            display_name: "Probe".into(), description: None, licenses: Default::default(),
            authors: Default::default(), contributors: Default::default(), custom_keys: Default::default(),
            provides: Default::default(), permissions: Default::default(),
            entries: vec![], commands: vec![], observer_classes: vec![], observers: vec![],
        };
        let mut program = Program {
            descriptor, classes: BTreeMap::from([(class.name.clone(), class)]), bindings: BTreeMap::new(),
        };
        program.bindings = program.link().unwrap();
        Plugin { program, state: State::default() }
    }

    fn instantiate(plugin: &mut Plugin) -> Result<Output> {
        plugin.run(Input::default(), |run| {
            run.new_object(&"Probe".into(), 0)?;
            Ok(())
        })
    }

    #[test]
    fn observer_owners_keep_distinct_receivers_and_share_fuel() {
        let mut p = probe(false);
        p.program.descriptor.info.kind = Kind::Fabric;
        let desc = "(Lorg/spongepowered/asm/mixin/injection/callback/CallbackInfo;)V";
        for owner in ["Zulu", "Alpha"] {
            let mut class = probe(false).program.classes.remove("Probe").unwrap();
            class.name = owner.into();
            class.fields.clear();
            class.methods.clear();
            for (name, signature) in [("<init>", "()V"), ("head", desc), ("tail", desc)] {
                let method = key(owner, name, signature);
                if signature == desc { p.program.descriptor.observers.push((method.clone(), name == "head")); }
                class.methods.push(Method {
                    key: method, signature: Signature::parse(signature).unwrap(), public: false,
                    static_: false, event: None, locals: 2, stack: 0, ops: vec![Op::Return(Type::Void)],
                });
            }
            p.program.classes.insert(class.name.clone(), class);
        }
        p.run(Input::default(), |run| run.enable()).unwrap();
        let listeners = &p.state.listeners;
        assert_eq!(listeners.len(), 4);
        assert_eq!(listeners[0].callback.receiver, listeners[1].callback.receiver);
        assert_eq!(listeners[2].callback.receiver, listeners[3].callback.receiver);
        assert_ne!(listeners[0].callback.receiver, listeners[2].callback.receiver);
        let first = listeners[0].callback.clone();
        p.run(Input::default(), |run| {
            let before = run.fuel;
            run.fire_listener(Hook::TickHead, &first)?;
            let cost = before - run.fuel;
            assert!(cost > 0);
            run.fuel = cost;
            assert!(run.fire(Hook::TickHead).is_err());
            run.fuel = cost * 2;
            run.fire(Hook::TickHead)?;
            assert_eq!(run.fuel, 0);
            Ok(())
        }).unwrap();
    }

    #[test]
    fn tick_observers_share_receiver_and_close_the_old_instance_once() {
        let mut p = probe(false);
        p.program.descriptor.info.kind = Kind::Fabric;
        let trace = key("Probe", "trace", "I");
        let class = p.program.classes.get_mut("Probe").unwrap();
        class.fields = vec![Field { key: trace.clone(), static_: true, ty: Type::Int, initial: None }];
        class.methods = vec![Method {
            key: key("Probe", "<init>", "()V"), signature: Signature::parse("()V").unwrap(),
            public: true, static_: false, event: None, locals: 1, stack: 0, ops: vec![Op::Return(Type::Void)],
        }];
        let observer = "(Lorg/spongepowered/asm/mixin/injection/callback/CallbackInfo;)V";
        let server = "(Lnet/minecraft/server/MinecraftServer;)V";
        for (name, desc, digit) in [("head", observer, 1), ("start", server, 2), ("end", server, 3), ("ret", observer, 4)] {
            let method = key("Probe", name, desc);
            if desc == observer { p.program.descriptor.observers.push((method.clone(), digit == 1)); }
            class.methods.push(Method {
                key: method, signature: Signature::parse(desc).unwrap(), public: false, static_: false,
                event: None, locals: 2, stack: 2, ops: vec![
                    Op::Field { key: trace.clone(), write: false, static_: true },
                    Op::Const(Literal::Integer(10)), Op::Math(Math::Mul),
                    Op::Const(Literal::Integer(digit)), Op::Math(Math::Add),
                    Op::Field { key: trace.clone(), write: true, static_: true }, Op::Return(Type::Void),
                ],
            });
        }
        p.run(Input::default(), |run| run.enable()).unwrap();
        assert!(p.watches_ticks());
        assert!(!p.wants_tick_part(1, TickPart::End));
        let receiver = p.state.listeners[0].callback.receiver.clone();
        assert_eq!(receiver, p.state.listeners[1].callback.receiver);
        p.run(Input::default(), |run| {
            run.enabling = true;
            for (hook, name) in [(Hook::TickStart, "start"), (Hook::TickEnd, "end")] {
                run.listen(hook, Callback { receiver: receiver.clone(), method: Some(key("Probe", name, server)) })?;
            }
            Ok(())
        }).unwrap();
        p.begin_tick_part(1, TickPart::Start).unwrap();
        assert_eq!(p.state.statics[&trace], Value::Int(1));
        p.finish_tick_part().unwrap();
        p.tick_part(1, TickPart::Start).unwrap();
        assert_eq!(p.state.statics[&trace], Value::Int(12));
        p.begin_tick_part(1, TickPart::End).unwrap();
        assert_eq!(p.state.statics[&trace], Value::Int(123));
        p.finish_tick_part().unwrap();
        p.tick_part(1, TickPart::End).unwrap();
        assert_eq!(p.state.statics[&trace], Value::Int(1234));
        p.tick_part(2, TickPart::Start).unwrap();
        p.begin_stopping().unwrap();
        p.stop().unwrap();
        p.tick_part(2, TickPart::End).unwrap();
        assert_eq!(p.state.statics[&trace], Value::Int(12_341_234));
    }

    #[test]
    fn fabric_alias_collisions_reject_the_whole_snapshot_before_activation() {
        let mut d = probe(false).program.descriptor;
        d.info.kind = Kind::Fabric;
        let mut make = |name: &str, aliases: &[&str]| {
            d.info.name = name.to_owned();
            d.provides = aliases.iter().copied().map(Text::from).collect();
            crate::FabricMod::from_descriptor(&d).unwrap()
        };
        let old = make("probe", &["former", "retained"]);
        let peer = make("other", &["claimed"]);
        let before: Arc<[_]> = Arc::from([old.clone(), peer.clone()]);
        let mut plugin = probe(false);
        plugin.program.descriptor.info.kind = Kind::Fabric;
        plugin.state.fabric_mods = before.clone();
        for candidate in [make("claimed", &[]), make("third", &["other"]), make("third", &["claimed"])] {
            assert!(initial_fabric_mods(candidate.clone(), &before, &[]).is_err());
            for peers in [[candidate.clone(), old.clone(), peer.clone()], [peer.clone(), old.clone(), candidate]] {
                assert!(plugin.update_mods(peers.into()).is_err());
                assert!(Arc::ptr_eq(&plugin.state.fabric_mods, &before));
            }
        }
        for alias in ["other", "claimed"] {
            assert!(initial_fabric_mods(make("probe", &[alias]), &before, &[]).is_err());
        }
        let fresh = make("probe", &["retained", "added"]);
        let after = initial_fabric_mods(fresh.clone(), &before, &[]).unwrap();
        assert_eq!(after.as_ref(), [peer, fresh]);
        assert!(initial_fabric_mods(make("former", &[]), &before, &[]).is_err());
        assert!(initial_fabric_mods(make("former", &[]), &after, &[]).is_ok());
        assert_eq!(plugin.fabric_mod(), Some(old));
    }

    #[test]
    fn reload_publishes_the_same_library_order_to_the_initializer() {
        let mut d = probe(false).program.descriptor;
        d.info.kind = Kind::Fabric;
        let mut make = |name: &str| {
            d.info.name = name.to_owned();
            crate::FabricMod::from_descriptor(&d).unwrap()
        };
        let app = make("app");
        let lib = make("lib");
        let libs = std::slice::from_ref(&lib);
        let cold = initial_fabric_mods(app.clone(), &[], libs).unwrap();
        let reload = initial_fabric_mods(app.clone(), std::slice::from_ref(&app), libs).unwrap();
        assert_eq!(cold.as_ref(), [app, lib.clone()]);
        assert_eq!(reload, cold);
        assert!(initial_fabric_mods(lib.clone(), &[], libs).is_err());
    }

    #[test]
    fn fabric_peer_limit_counts_self_once_even_during_replacement() {
        let mut d = probe(false).program.descriptor;
        d.info.kind = Kind::Fabric;
        let own = crate::FabricMod::from_descriptor(&d).unwrap();
        let old = crate::FabricMod::from_descriptor(&d).unwrap();
        let limit = api::collections::LIMIT;
        let mut peers: Vec<_> = (0..limit).map(|i| {
            d.info.name = format!("peer{i}");
            crate::FabricMod::from_descriptor(&d).unwrap()
        }).collect();
        let duplicate = [peers[0].clone(), peers[0].clone()];
        assert!(initial_fabric_mods(own.clone(), &duplicate, &[]).is_err());
        assert!(initial_fabric_mods(own.clone(), &peers, &[]).is_err());
        let extra = peers.pop().unwrap();
        let first = initial_fabric_mods(own.clone(), &peers, &[]).unwrap();
        assert_eq!(first.len(), limit);
        peers.push(old);
        let replacement = initial_fabric_mods(own.clone(), &peers, &[]).unwrap();
        assert_eq!(replacement, first);
        peers.push(extra.clone());
        assert!(initial_fabric_mods(own, &peers, &[]).is_err());

        let mut plugin = probe(false);
        plugin.program.descriptor.info.kind = Kind::Fabric;
        plugin.state.fabric_mods = first;
        plugin.update_mods(replacement.clone()).unwrap();
        let duplicate = [replacement[0].clone(), replacement[0].clone(), plugin.fabric_mod().unwrap()];
        assert!(plugin.update_mods(duplicate.into()).is_err());
        assert!(Arc::ptr_eq(&plugin.state.fabric_mods, &replacement));
        let mut too_many = replacement.to_vec();
        too_many.push(extra);
        assert!(plugin.update_mods(too_many.into()).is_err());
        assert!(Arc::ptr_eq(&plugin.state.fabric_mods, &replacement));
    }

    #[test]
    fn bukkit_message_batches_check_sender_type_and_preserve_earlier_actions_on_error() {
        let mut plugin = probe(false);
        let batch = |owner| key(owner, "sendMessage", "([Ljava/lang/String;)V");
        let sender = batch("org/bukkit/command/CommandSender");
        let console = batch("org/bukkit/command/ConsoleCommandSender");
        let player = batch("org/bukkit/entity/Player");
        for k in [&sender, &console, &player] {
            plugin.program.bindings.insert(k.clone(), api::resolve(k, false, Mode::Virtual).unwrap());
        }
        let actor = Actor { name: "Player1".into(), kind: ActorKind::Player("example".into()), level: 0 };
        let out = plugin.run(Input { actor: Some(actor), ..Input::default() }, |run| {
            let id = run.state.serial;
            let target = Value::Host(Handle::Actor(id));
            let empty = run.state.allocate(Object::StringArray(vec![]))?;
            for other in [Handle::Actor(id - 1), Handle::Event(id), Handle::Source(id)] {
                assert!(api::invoke(run, &sender, Some(Value::Host(other)), std::slice::from_ref(&empty)).is_err());
            }
            assert!(api::invoke(run, &console, Some(target.clone()), std::slice::from_ref(&empty)).is_err());
            api::invoke(run, &player, Some(target.clone()), &[empty])?;
            let untyped = run.state.allocate(Object::Array(vec![Value::text("fake")?]))?;
            let invalid = run.state.allocate(Object::StringArray(vec![Value::text("first")?, Value::Null]))?;
            for bad in [Value::Null, untyped, invalid] {
                assert!(api::invoke(run, &sender, Some(target.clone()), &[bad]).is_err());
            }
            assert!(run.output.actions.is_empty());
            run.emit(Action::Log("ok".into()))?;
            let full = run.state.allocate(Object::StringArray(vec![Value::text("x")?; MAX_ACTIONS]))?;
            assert!(api::invoke(run, &sender, Some(target.clone()), &[full]).is_err());
            let pair = run.state.allocate(Object::StringArray(vec![Value::text("abcdefgh")?, Value::text("12345678")?]))?;
            // Две ссылки и только одна строка помещаются в остаток бюджета.
            run.fuel = 3;
            assert!(api::invoke(run, &sender, Some(target.clone()), std::slice::from_ref(&pair)).is_err());
            assert_eq!(run.output.actions, [Action::Log("ok".into())]);
            run.fuel = 4;
            api::invoke(run, &player, Some(target), &[pair])?;
            assert_eq!(run.fuel, 0);
            Ok(())
        }).unwrap();
        assert_eq!(out.actions, [
            Action::Log("ok".into()),
            Action::Message { uuid: "example".into(), text: "abcdefgh".into() },
            Action::Message { uuid: "example".into(), text: "12345678".into() },
        ]);
    }

    #[test]
    fn bukkit_alias_lists_and_executor_use_only_registered_primary_commands() {
        let mut plugin = probe(false);
        let class = plugin.program.classes.get_mut("Probe").unwrap();
        class.parent = JAVA_PLUGIN.into();
        class.methods.push(Method {
            key: key("Probe", "onCommand", ON_COMMAND), signature: Signature::parse(ON_COMMAND).unwrap(),
            public: true, static_: false, event: None, locals: 5, stack: 1,
            ops: vec![Op::Const(Literal::Integer(1)), Op::Return(Type::Int)],
        });
        let root = Command::new("root").unwrap();
        let mut zulu = root.clone();
        zulu.name = "zulu".into();
        let mut alpha = root.clone();
        alpha.name = "alpha".into();
        plugin.state.commands = vec![root, zulu, alpha, Command::new("other").unwrap()];
        let aliases = key("org/bukkit/command/Command", "getAliases", "()Ljava/util/List;");
        let get = key("org/bukkit/command/PluginCommand", "getExecutor", "()Lorg/bukkit/command/CommandExecutor;");
        let set = key("org/bukkit/command/PluginCommand", "setExecutor", "(Lorg/bukkit/command/CommandExecutor;)V");
        for k in [&aliases, &get, &set] {
            plugin.program.bindings.insert(k.clone(), api::resolve(k, false, Mode::Virtual).unwrap());
        }
        plugin.run(Input::default(), |run| {
            let cmd = Some(Value::Host(Handle::Command("root".into())));
            assert!(api::invoke(run, &get, cmd.clone(), &[]).is_err());
            let owner = run.state.allocate(Object::Instance { class: "Probe".into(), fields: BTreeMap::new() })?;
            run.state.roots.push(owner.clone());
            assert_eq!(api::invoke(run, &get, cmd.clone(), &[])?, Some(owner.clone()));
            for k in [&aliases, &get] {
                for bad in [Handle::Logger, Handle::Command("unknown".into()), Handle::Command("zulu".into())] {
                    assert!(api::invoke(run, k, Some(Value::Host(bad)), &[]).is_err());
                }
            }
            let list = api::invoke(run, &aliases, cmd.clone(), &[])?.unwrap();
            let Object::Collection(c) = run.state.get(&list)? else { panic!() };
            assert_eq!(c.list().unwrap(), [Value::text("zulu")?, Value::text("alpha")?]);
            let clear = key("java/util/List", "clear", "()V");
            assert!(run.state.collection(&list, &clear, &[]).is_err());
            assert!(api::invoke(run, &set, cmd.clone(), &[Value::Null]).is_err());
            run.enabling = true;
            let custom = run.state.allocate(Object::Instance { class: "Probe".into(), fields: BTreeMap::new() })?;
            api::invoke(run, &set, cmd.clone(), std::slice::from_ref(&custom))?;
            assert!(api::invoke(run, &set, cmd.clone(), &[list]).is_err());
            assert_eq!(api::invoke(run, &get, cmd.clone(), &[])?, Some(custom));
            api::invoke(run, &set, cmd.clone(), &[Value::Null])?;
            assert_eq!(api::invoke(run, &get, cmd, &[])?, Some(owner));
            Ok(())
        }).unwrap();
    }

    #[test]
    fn logger_identity_uses_name_and_api_and_keeps_system_streams_separate() {
        let mut plugin = probe(false);
        let jul = key("java/util/logging/Logger", "getLogger", "(Ljava/lang/String;)Ljava/util/logging/Logger;");
        let slf = key("org/slf4j/LoggerFactory", "getLogger", "(Ljava/lang/String;)Lorg/slf4j/Logger;");
        let global = |owner| key(owner, "getLogger", "()Ljava/util/logging/Logger;");
        let bukkit = global("org/bukkit/Bukkit");
        let server = global("org/bukkit/Server");
        let owner = global(JAVA_PLUGIN);
        for (k, mode) in [(&jul, Mode::Static), (&slf, Mode::Static), (&bukkit, Mode::Static),
            (&server, Mode::Virtual), (&owner, Mode::Virtual)] {
            plugin.program.bindings.insert(k.clone(), api::resolve(k, false, mode).unwrap());
        }
        plugin.run(Input::default(), |run| {
            let mut named = |k: &Member, name: &str| {
                api::invoke(run, k, None, &[Value::text(name).unwrap()]).unwrap().unwrap()
            };
            let first = named(&jul, "alpha");
            assert_eq!(first, named(&jul, "alpha"));
            let second = named(&jul, "beta");
            let other = named(&slf, "alpha");
            assert_eq!(other, named(&slf, "alpha"));
            assert!(api::invoke(run, &jul, None, &[Value::Null]).is_err());
            assert!(api::instance(run, &first, "java/util/logging/Logger")?);
            assert!(!api::instance(run, &other, "java/util/logging/Logger")?);
            let root = api::invoke(run, &bukkit, None, &[])?.unwrap();
            assert_eq!(api::invoke(run, &server, Some(Value::Host(Handle::Server)), &[])?, Some(root.clone()));
            let receiver = run.new_object(&"Probe".into(), 0)?;
            let local = api::invoke(run, &owner, Some(receiver), &[])?.unwrap();
            let stream = |field| Value::Host(api::constant(&key("java/lang/System", field, "Ljava/io/PrintStream;")).unwrap());
            let distinct = [first, second, other, root, local, stream("out"), stream("err")];
            for (i, value) in distinct.iter().enumerate() {
                assert!(!distinct[..i].contains(value));
            }
            Ok(())
        }).unwrap();
    }

    #[test]
    fn class_literals_never_run_initializers_or_enable_reflection() {
        let mut plugin = probe(true);
        assert!(api::known_class(&plugin.program,"Probe"));
        assert!(api::known_class(&plugin.program,"[LProbe;"));
        for name in ["missing/Class", "[Lmissing/Class;", "[[I", "java/lang/Runtime"] {
            assert!(!api::known_class(&plugin.program, name));
            let ops = &mut plugin.program.classes.get_mut("Probe").unwrap().methods[0].ops;
            ops.push(Op::Const(Literal::Class(name.into())));
            assert!(plugin.program.link().is_err());
            plugin.program.classes.get_mut("Probe").unwrap().methods[0].ops.pop();
        }
        let class = "java/lang/Class";
        for (name, desc, mode) in [
            ("forName","(Ljava/lang/String;)Ljava/lang/Class;", Mode::Static),
            ("getClassLoader","()Ljava/lang/ClassLoader;", Mode::Virtual),
            ("newInstance","()Ljava/lang/Object;", Mode::Virtual),
            ("getName","()Ljava/lang/Object;", Mode::Virtual),
            ("cast","(Ljava/lang/Object;)Ljava/lang/Object;", Mode::Static),
        ] { assert!(api::resolve(&key(class,name,desc), false, mode).is_none()); }
        let get = key(class, "getName", "()Ljava/lang/String;");
        let cast = key(class, "cast", "(Ljava/lang/Object;)Ljava/lang/Object;");
        let is = key(class, "isInstance", "(Ljava/lang/Object;)Z");
        for k in [&get,&cast,&is] {
            plugin.program.bindings.insert(k.clone(), api::resolve(k, false, Mode::Virtual).unwrap());
        }
        plugin.run(Input::default(), |run| {
            let token = Value::literal(&Literal::Class("Probe".into()))?;
            assert!(api::instance(run, &token, class)?);
            assert!(api::instance(run, &token, "java/io/Serializable")?);
            assert!(!api::instance(run, &token, "Probe")?);
            assert_eq!(api::invoke(run,&get,Some(token.clone()),&[])?, Some(Value::text("Probe")?));
            assert_eq!(api::invoke(run,&cast,Some(token.clone()),&[Value::Null])?, Some(Value::Null));
            let value = Value::text("Probe")?;
            assert_eq!(api::invoke(run,&is,Some(token.clone()),std::slice::from_ref(&value))?, Some(Value::Int(0)));
            assert!(api::invoke(run,&cast,Some(token),std::slice::from_ref(&value)).is_err());
            assert!(api::invoke(run,&get,Some(value),&[]).is_err());
            Ok(())
        }).unwrap();
        assert!(plugin.state.initialization.is_empty());
    }

    #[test]
    fn inherited_default_checks_the_named_interface_not_the_hidden_body_owner() {
        let mut p = probe(false).program;
        let hidden = "other/Hidden";
        let visible = "other/Visible";
        let key_of = |owner: &str| key(owner, "offset", "()I");
        for (name, public) in [(hidden, false), (visible, true)] {
            let methods = if public { Vec::new() } else {
                vec![Method {
                    key: key_of(name), signature: Signature::parse("()I").unwrap(),
                    public: true, static_: false, event: None, locals: 1, stack: 1,
                    ops: vec![Op::Const(Literal::Integer(53)), Op::Return(Type::Int)],
                }]
            };
            let parents: Vec<Text> = if public { vec![hidden.into()] } else { Vec::new() };
            p.classes.insert(name.into(), Class {
                name: name.into(), form: crate::class::Form::Interface { has_default: !public },
                ancestors: parents.clone(), dispatch: Default::default(), public,
                parent: "java/lang/Object".into(), fields: Vec::new(), methods, interfaces: parents,
            });
        }
        let app = p.classes.get_mut("Probe").unwrap();
        app.interfaces.push(visible.into());
        app.ancestors.extend([Text::from(hidden), Text::from(visible)]);
        for name in [visible, hidden] {
            let mut call = Call::new(key_of(name), Mode::Special).unwrap();
            if name == visible { call.special = Some(key_of(hidden).into()); }
            p.classes.get_mut("Probe").unwrap().methods[0].ops.push(Op::Call(Box::new(call)));
            if name == visible { p.link().unwrap(); }
            else { assert!(p.link().unwrap_err().contains("недоступен")); }
            p.classes.get_mut("Probe").unwrap().methods[0].ops.pop();
        }
    }

    #[test]
    fn guest_array_components_obey_package_access_for_each_instruction() {
        let mut p = probe(false).program;
        let name: Text = "other/Hidden".into();
        let hidden = Class {
            name: name.clone(), form: crate::class::Form::Concrete, ancestors: vec![], dispatch: Default::default(), public: false, parent: "java/lang/Object".into(),
            fields: vec![], methods: vec![], interfaces: vec![],
        };
        p.classes.insert(name.clone(),hidden);
        let desc: Text = "[Lother/Hidden;".into();
        let clone = Call::new(key(&desc, "clone", "()Ljava/lang/Object;"), Mode::Virtual).unwrap();
        for op in [
            Op::Call(Box::new(clone)), Op::Const(Literal::Class(name.clone())),
            Op::Const(Literal::Class(desc.clone())), Op::GuestArrayNew(name.clone()),
            Op::Cast(desc.clone()), Op::InstanceOf(desc.clone()), Op::New(name.clone()),
        ] {
            p.classes.get_mut("Probe").unwrap().methods[0].ops.push(op);
            assert!(p.link().unwrap_err().contains("недоступен"));
            p.classes.get_mut(&name).unwrap().public = true;
            p.link().unwrap();
            p.classes.get_mut(&name).unwrap().public = false;
            p.classes.get_mut("Probe").unwrap().methods[0].ops.pop();
        }
        let missing: Text = "[Lmissing/Type;".into();
        for op in [Op::Cast(missing.clone()), Op::InstanceOf(missing)] {
            p.classes.get_mut("Probe").unwrap().methods[0].ops.push(op);
            assert!(p.link().unwrap_err().contains("тип массива"));
            p.classes.get_mut("Probe").unwrap().methods[0].ops.pop();
        }
    }

    #[test]
    fn typed_reference_arrays_resolve_components_and_check_each_store() {
        let mut plugin = probe(false);
        let last = |name: &str| Op::GuestArrayNew(name.into());
        let clone = |name: &str, mode| {
            let k = key(&format!("[L{name};"), "clone", "()Ljava/lang/Object;");
            Op::Call(Box::new(Call::new(k, mode).unwrap()))
        };
        let p = &mut plugin.program;
        for (op, valid) in [
            (last("missing/Thing"), false), (last("Probe"), true),
            (clone("missing/Thing",Mode::Virtual), false), (clone("Probe",Mode::Static), false),
            (clone("Probe",Mode::Virtual), true),
        ] {
            p.classes.get_mut("Probe").unwrap().methods[0].ops.push(op);
            assert_eq!(p.link().is_ok(), valid);
            p.classes.get_mut("Probe").unwrap().methods[0].ops.pop();
        }
        let copy = key("java/lang/System", "arraycopy", "(Ljava/lang/Object;ILjava/lang/Object;II)V");
        let clone = key("[LProbe;", "clone", "()Ljava/lang/Object;");
        p.bindings.insert(copy.clone(), api::resolve(&copy, false, Mode::Static).unwrap());
        p.bindings.insert(clone.clone(), api::guest_clone(p, &clone, Mode::Virtual).unwrap());
        plugin.run(Input::default(), |run| {
            use Value::{Null, Int};
            let dest = run.state.allocate(Object::GuestArray {
                element: "Probe".into(), items: vec![Null;3],
            })?;
            let item = run.new_object(&"Probe".into(),0)?;
            let wrong = run.state.allocate(Object::Buffer("мимо".into()))?;
            for ty in ["[LProbe;", "[Ljava/lang/Object;", "java/lang/Cloneable", "java/io/Serializable"] {
                assert!(api::instance(run, &dest, ty)?);
            }
            for ty in ["[Lunknown;", "[Ljava/lang/String;", "Probe", "[I"] {
                assert!(!api::instance(run, &dest, ty)?);
            }
            for bad in [wrong.clone(), dest.clone(), Int(1), Value::text("строка")?] {
                assert!(api::array_access(run,&dest,0,Some(bad)).is_err());
            }
            let source = run.state.allocate(Object::Array(vec![item.clone(), wrong, item.clone()]))?;
            // System.arraycopy сохраняет префикс до первого несовместимого элемента.
            assert!(api::invoke(run, &copy, None, &[source, Int(0), dest.clone(), Int(0), Int(3)]).is_err());
            assert_eq!(api::array_access(run,&dest,0,None)?, Some(item.clone()));
            for at in [1,2] { assert_eq!(api::array_access(run,&dest,at,None)?, Some(Null)); }
            let cloned = api::invoke(run, &clone, Some(dest.clone()), &[])?.unwrap();
            api::array_access(run,&dest,0,Some(Null))?;
            assert_eq!(api::array_access(run,&cloned,0,None)?, Some(item));
            run.state.roots.push(cloned);
            Ok(())
        }).unwrap();
        plugin.run(Input::default(), |run| {
            let array = run.state.roots.pop().unwrap();
            let item = api::array_access(run,&array,0,None)?.unwrap();
            assert!(api::instance(run, &item, "Probe")?);
            Ok(())
        }).unwrap();
        // В Probe остаётся только статический StringBuilder и слот его поля.
        assert_eq!(plugin.state.values, 2);
    }

    #[test]
    fn keeping_only_an_iterator_retains_its_collection_and_elements() {
        let mut plugin = probe(false);
        let start = key("java/util/List", "iterator", "()Ljava/util/Iterator;");
        let next = key("java/util/Iterator", "next", "()Ljava/lang/Object;");
        for k in [&start, &next] {
            plugin.program.bindings.insert(k.clone(), api::resolve(k, false, Mode::Virtual).unwrap());
        }
        plugin.run(Input::default(), |run| {
            let owner = "java/util/ArrayList";
            let source = run.state.allocate(Object::Collection(api::collections::Collection::new(owner).unwrap()))?;
            run.state.collection(&source, &key(owner, "<init>", "()V"), &[])?;
            let item = run.state.allocate(Object::Buffer("элемент".into()))?;
            run.state.collection(&source, &key(owner, "add", "(Ljava/lang/Object;)Z"), &[item])?;
            let it = api::invoke(run, &start, Some(source), &[])?.unwrap();
            run.state.roots.push(it);
            Ok(())
        }).unwrap();
        assert_eq!(plugin.state.values, 3);
        plugin.run(Input::default(), |run| {
            let it = run.state.roots.pop().unwrap();
            let item = api::invoke(run, &next, Some(it), &[])?.unwrap();
            assert!(matches!(run.state.get(&item)?, Object::Buffer(s) if s == "элемент"));
            Ok(())
        }).unwrap();
        assert_eq!(plugin.state.values, 0);
    }

    #[test]
    fn static_fields_and_heap_objects_share_one_limit() {
        let mut state = State::default();
        for index in 0..MAX_VALUES / 128 {
            let owner = format!("C{index}");
            let fields = (0..128).map(|i| (key(&owner, &format!("v{i}"), "I"), Value::Int(0))).collect();
            state.install_statics(fields).unwrap();
        }
        state.collect();
        assert_eq!(state.values, MAX_VALUES);
        assert!(state.allocate(Object::Buffer(String::new())).is_err());
        let extra = key("Extra", "n", "I");
        assert!(state.install_statics(BTreeMap::from([(extra.clone(), Value::Int(0))])).is_err());
        assert!(!state.statics.contains_key(&extra));
        assert_eq!(state.values, state.statics.len());
    }

    #[test]
    fn failed_calls_collect_temporaries_and_keep_successful_static_roots() {
        let mut plugin = probe(false);
        instantiate(&mut plugin).unwrap();
        let kept = plugin.state.statics.values().next().unwrap().clone();
        assert_eq!(plugin.state.initialization["Probe"], Initialization::Ready);
        for _ in 0..=MAX_OBJECTS {
            let error = plugin.run(Input::default(), |run| {
                run.state.allocate(Object::Buffer(String::new()))?;
                Err("ошибка обработчика".into())
            }).unwrap_err();
            assert_eq!(error, "ошибка обработчика");
            assert_eq!(plugin.state.values, 2);
            assert!(matches!(plugin.state.get(&kept), Ok(Object::Buffer(_))));
        }
        instantiate(&mut plugin).unwrap();
        assert_eq!(plugin.state.statics.values().next(), Some(&kept));
        assert_eq!(plugin.state.values, 2);
    }

    #[test]
    fn failed_initializer_drops_private_roots_and_cannot_run_again() {
        let mut plugin = probe(true);
        assert_eq!(instantiate(&mut plugin).unwrap_err(), "деление на нуль");
        assert_eq!(plugin.state.initialization["Probe"], Initialization::Failed);
        assert!(plugin.state.statics.is_empty());
        assert_eq!(plugin.state.values, 0);
        assert_eq!(plugin.state.free.len(), 1);
        assert!(instantiate(&mut plugin).unwrap_err().contains("ранее"));
        assert_eq!(plugin.state.values, 0);
        let direct = Call::new(key("Probe", "<clinit>", "()V"), Mode::Static).unwrap();
        assert!(plugin.program.link_call(&direct, &mut BTreeMap::new()).is_err());
    }

    #[test]
    fn interleaved_events_keep_their_budget_and_expire_between_calls() {
        let mut plugin = probe(false);
        let mut budget = Budget::default();
        plugin.run_part(Input::default(), &mut budget, |run| run.charge(49999)).unwrap();
        let first = plugin.state.serial;
        plugin.run_part(Input::default(), &mut budget, |run| run.charge(1)).unwrap();
        assert_eq!(first, plugin.state.serial);
        assert!(plugin.run_part(Input::default(), &mut budget, |run| run.charge(1)).is_err());
        let mut next = Budget::default();
        plugin.run_part(Input::default(), &mut next, |run| {
            for _ in 0..64 { run.emit(Action::Log(String::new()))?; }
            Ok(())
        }).unwrap();
        assert!(plugin.run_part(Input::default(), &mut next,
            |run| run.emit(Action::Log(String::new()))).is_err());
        assert!(plugin.run_part(Input::default(), &mut budget, |_| Ok(())).is_err());
        assert!(plugin.run(Input::default(), |run| run.charge(50000)).is_ok());
    }

    #[test]
    fn statics_cost_fuel_even_without_a_class_initializer() {
        let mut plugin = probe(false);
        plugin.program.classes.get_mut("Probe").unwrap().methods.clear();
        let result = plugin.run(Input::default(), |run| {
            run.fuel = 0;
            run.new_object(&"Probe".into(), 0)?;
            Ok(())
        });
        assert!(result.is_err());
        assert!(plugin.state.statics.is_empty());
        assert_eq!(plugin.state.values, 0);
    }
}
