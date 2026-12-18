//! Один экземпляр на JAR. События получают снимок участника и возвращают
//! действия только после успешного вызова. Никаких ссылок на мир у гостя нет.
use std::collections::BTreeMap;
use std::sync::Arc;

pub(crate) mod bukkit;
pub(crate) mod startup;
mod completion;
pub(crate) mod tasks;

use crate::class::{Class, EventHandler, Literal, Member, Method, Priority, Type};
use crate::descriptor::{self, Descriptor, Init};
use crate::translate::{Lambda, Mode, Op};
use crate::{Command, Info, Kind, Result, Text, api, archive, class, resource};

pub(crate) const MAX_VALUES: usize = 4096;
const MAX_OBJECTS: usize = 1024;
pub(crate) const MAX_STRING: usize = 4096;
pub(crate) const MAX_CALLBACKS: usize = 128;
pub(crate) const MAX_DEPTH: usize = 32;

#[derive(Debug, Clone)]
pub struct Actor {
    pub name: String,
    pub uuid: Option<String>,
    pub level: u8,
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
    PlayerJoin, PlayerLeave,
}

/// Фазы одного такта. Планировщик выполняет задачи после входящих
/// действий игроков, события Fabric окружают всю работу такта.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TickPart { Start, Tasks, End }

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Handle {
    Logger, ServerLogger, NamedLogger(Text), Slf4jLogger(Text), Print, ErrorPrint,
    Server, Manager, Scheduler, Context, Loader, Dedicated, Description,
    Actor(u64), Event(u64), Source(u64), Connection(u64),
    Block(u64), Material(Text), World(u64), BlockState(u64), BlockEntity(u64),
    Command(Text), Hook(Hook), Task(tasks::TaskHandle), Dispatcher, Registry, Environment, Sender,
    FabricInfo(api::fabric_metadata::View),
    GameText(Text), Uuid(Text),
    BoxedInt(i32), BoxedLong(i64), BoxedBool(bool),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Value { Null, Int(i32), Long(i64), Str(Text), Ref(usize), Host(Handle) }

impl Value {
    pub fn literal(lit: &Literal) -> Result<Self> {
        Ok(match lit {
            Literal::Integer(n) => Self::Int(*n),
            Literal::Long(n) => Self::Long(*n),
            Literal::String(s) if s.len() <= MAX_STRING => Self::Str(s.clone()),
            Literal::String(_) => return Err("слишком длинная строка".into()),
        })
    }

    pub fn check(&self, ty: Type) -> Result<()> {
        if matches!((self,ty), (Self::Int(_),Type::Int) | (Self::Long(_),Type::Long)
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
            Self::Int(n)|Self::Host(Handle::BoxedInt(n)) => Ok(n.to_string()),
            Self::Long(n)|Self::Host(Handle::BoxedLong(n)) => Ok(n.to_string()),
            Self::Host(Handle::BoxedBool(b)) => Ok(b.to_string()),
            Self::Null => Ok("null".into()),
            Self::Str(s)|Self::Host(Handle::Uuid(s)|Handle::GameText(s)|Handle::Material(s)) => Ok(s.to_string()),
            _ => Err("неподдерживаемое преобразование объекта в строку".into()),
        }
    }
}

pub(crate) enum Object {
    Instance { class: Text, fields: BTreeMap<Member,Value> },
    Lambda { site: Lambda, captured: Vec<Value> },
    Array(Vec<Value>),
    StringArray(Vec<Value>),
    Collection(api::collections::Collection),
    Iterator { source: Value, revision: u64, index: usize },
    Buffer(String),
    Literal { name: Text, executor: Value },
}

impl Object {
    fn size(&self) -> usize {
        match self {
            Self::Instance { fields,.. } => fields.len(),
            Self::Lambda { captured,.. } => captured.len(),
            Self::Array(a)|Self::StringArray(a) => a.len(),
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
    pub enabled: bool,
    stopping: bool,
    disabled: bool,
    stopped: bool,
    open_tick: Option<u64>,
    pub initialization: BTreeMap<Text, Initialization>,
    statics: BTreeMap<Member,Value>,
    pub roots: Vec<Value>,
    listeners: Vec<Listener>,
    pub commands: Vec<Command>,
    pub executors: BTreeMap<String, Callback>,
    pub completers: BTreeMap<String, Callback>,
    pub tasks: tasks::Tasks,
    pub fabric_mods: Arc<[crate::FabricMod]>,
    pub serial: u64,
    pub tick: u64,
    pub online: i32,
    objects: Vec<Option<Object>>,
    free: Vec<usize>,
    values: usize,
}

impl State {
    fn check_capacity(&self, size: usize) -> Result<()> {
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

    pub fn allocate(&mut self, obj: Object) -> Result<Value> {
        let size = obj.size();
        self.check_capacity(size)?;
        let index = if let Some(index) = self.free.pop() {
            self.objects[index] = Some(obj);
            index
        } else {
            if self.objects.len() >= MAX_OBJECTS { return Err("лимит объектов JAR".into()); }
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
                Some(Object::Instance { fields, .. }) => for v in fields.values() { mark(v, &mut pending); },
                Some(Object::Array(a)|Object::StringArray(a)|Object::Lambda { captured:a, .. }) => for v in a { mark(v, &mut pending); },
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
    Ok(Program::read(kind, bytes)?.descriptor.info)
}

impl Program {
    fn read(kind: Kind, bytes: &[u8]) -> Result<Self> {
        let mut jar = archive(bytes)?;
        let descriptor = descriptor::read(&mut jar, kind)?;
        let paths: Vec<_> = jar.file_names().filter(|s| s.ends_with(".class"))
            .take(crate::MAX_CLASSES + 1).map(|s| {
                if s.len() > 512 { return Err("слишком длинный путь класса"); }
                Ok(s.to_owned())
            }).collect::<std::result::Result<_, _>>()?;
        if paths.is_empty() || paths.len() > crate::MAX_CLASSES { return Err("ожидается 1–128 классов".into()); }
        let mut classes = BTreeMap::new();
        let mut left = crate::MAX_CODE;
        let mut ops = 65536;
        for path in paths {
            if path.starts_with('/') || path.contains("..") || path.contains('\\')
                || path.chars().any(char::is_control)
                || ["META-INF/","java/","javax/","jdk/","sun/","net/minecraft/","net/fabricmc/","org/bukkit/",
                    "org/slf4j/","ru/mcsa/modapi/","com/mojang/"].iter().any(|prefix| path.starts_with(prefix)) {
                return Err("переопределение API или недопустимое имя класса".into());
            }
            let bytes = resource(&mut jar,&path,left.min(crate::MAX_CLASS))?;
            left -= bytes.len();
            let class = class::parse(&bytes, &mut ops).map_err(|e| format!("{path} ({e})"))?;
            if !matches!(class.parent.as_ref(), "java/lang/Object" | JAVA_PLUGIN) {
                return Err(format!("неподдерживаемый родитель {}", class.parent));
            }
            if path.strip_suffix(".class") != Some(class.name.as_ref()) || classes.insert(class.name.clone(),class).is_some() {
                return Err(format!("имя класса не совпадает с путём или повторяется ({path})"));
            }
        }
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
            api::fabric::validate_listeners(class)?;
            for method in &class.methods {
                for op in &method.ops {
                    match op {
                        Op::Call(call) => self.link_call(call, &mut bindings)?,
                        Op::Lambda(lambda) => self.link_call(&lambda.target, &mut bindings)?,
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
        let key = &call.member;
        if key.name.as_ref() == "<clinit>" { return Err("прямой вызов инициализатора класса".into()); }
        if let Some(method) = self.method(key) {
            if method.static_ != (call.mode == Mode::Static) { return Err(format!("неверный вызов {key}")); }
        } else {
            let function = api::resolve(key, self.plugin_class(&key.owner), call.mode)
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

impl Plugin {
    pub fn load(kind: Kind, bytes: &[u8], tick: u64, online: i32) -> Result<(Self,Output)> {
        Self::load_with_mods(kind, bytes, tick, online, &[])
    }

    pub fn load_with_mods(kind: Kind, bytes: &[u8], tick: u64, online: i32, peers: &[crate::FabricMod]) -> Result<(Self,Output)> {
        let mut plugin = Self::translate(kind, bytes, tick, online, peers)?;
        let output = plugin.run(Input::default(), |run| run.enable())?;
        Ok((plugin,output))
    }

    fn translate(kind: Kind, bytes: &[u8], tick: u64, online: i32, peers: &[crate::FabricMod]) -> Result<Self> {
        let program = Program::read(kind, bytes)?;
        let mut state = State { commands: program.descriptor.commands.clone(), tick, online, ..State::default() };
        // Во время инициализации мод уже видит себя. В случае ошибки список
        // у остальных экземпляров не изменится.
        if let Some(current) = crate::FabricMod::from_descriptor(&program.descriptor) {
            let mut mods: Vec<_> = peers.iter().filter(|m| m.id() != current.id()).cloned().collect();
            mods.push(current);
            state.fabric_mods = mods.into();
        }
        Ok(Self { program, state })
    }

    pub fn info(&self) -> &Info { &self.program.descriptor.info }
    pub fn fabric_mod(&self) -> Option<crate::FabricMod> {
        self.state.fabric_mods.iter().find(|m| m.id() == self.info().name).cloned()
    }
    pub fn update_mods(&mut self, mods: Arc<[crate::FabricMod]>) {
        if self.info().kind == Kind::Fabric { self.state.fabric_mods = mods; }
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
        self.state.listeners.iter().any(|l| matches!(l.hook, Hook::TickStart|Hook::TickEnd))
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
        if budget.messages > 64 { return Err("слишком много сообщений за вызов".into()); }
        Ok(run.output)
    }

    /// При остановке сервера игроки ещё подключены. При ручной выгрузке
    /// тот же порядок событий относится только к этому экземпляру.
    pub fn begin_stopping(&mut self) -> Result<Output> {
        self.run(Input::default(), |run| run.begin_stopping())
    }

    pub fn before_save(&mut self) -> Result<Output> {
        self.run(Input::default(), |run| run.before_save())
    }

    pub fn watches_stopped(&self) -> bool {
        self.state.listeners.iter().any(|l| l.hook == Hook::Stopped)
    }

    pub fn stop(&mut self) -> Result<Output> {
        self.run(Input::default(), |run| {
            run.before_save()?;
            if !run.state.stopped {
                run.state.stopped = true;
                run.fire(Hook::Stopped)?;
            }
            Ok(())
        })
    }

    pub fn tick_part(&mut self, now: u64, part: TickPart) -> Result<Output> {
        if !self.wants_tick_part(now, part) {
            return Ok(Output { success: true, ..Output::default() });
        }
        self.state.tick = now;
        self.run(Input::default(), |run| match part {
            TickPart::Start => {
                run.state.open_tick = Some(now);
                run.fire(Hook::TickStart)
            }
            TickPart::Tasks => run.run_tasks(now),
            TickPart::End => {
                run.state.open_tick = None;
                run.fire(Hook::TickEnd)
            }
        })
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
        if self.output.actions.len() >= 64 { return Err("слишком много сообщений за вызов".into()); }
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
        self.initialize_entries(|_| true)?;
        self.fire(Hook::Commands)?;
        self.fire(Hook::Starting)?;
        self.fire(Hook::Start)?;
        self.fire(Hook::Started)?;
        self.enabling = false;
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
            name: "Probe".into(), public: true, parent: "java/lang/Object".into(), interfaces: vec![],
            fields: vec![Field { key: field, static_: true, ty: Type::Ref, initial: None }],
            methods: vec![Method {
                key: key("Probe", "<clinit>", "()V"), signature: Signature::parse("()V").unwrap(),
                public: false, static_: true, event: None, locals: 0, stack: 2, ops,
            }],
        };
        let descriptor = Descriptor {
            info: Info { name: "probe".into(), version: "1".into(), kind: Kind::Bukkit },
            display_name: "Probe".into(), description: None, permissions: Default::default(),
            entries: vec![], commands: vec![],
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
