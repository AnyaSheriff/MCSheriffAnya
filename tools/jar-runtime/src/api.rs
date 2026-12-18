//! Узкий интерфейс ядра. Список поддерживаемых сигнатур в bind.
//! Нет JNI, доступа к диску, сети, процессам, рефлексии и чужим объектам.
mod bind;
mod boxing;
pub(crate) mod collections;
pub(crate) mod fabric;
pub(crate) mod fabric_metadata;
mod strings;
pub(crate) use bind::{Builtin, constant, resolve};

use crate::class::Member;
use crate::runtime::{Action, Callback, Handle, Hook, JAVA_PLUGIN, MAX_STRING, ON_COMMAND, Object, Run, Value};
use crate::{Command, Result};

fn current(run: &Run<'_>, value: &Value) -> Result<()> {
    match value {
        Value::Host(Handle::Event(id)|Handle::Actor(id)|Handle::Source(id)|Handle::Connection(id))
            if *id == run.state.serial && run.input.actor.is_some() => Ok(()),
        _ => Err("объект события уже недействителен".into()),
    }
}

fn player(run: &Run<'_>) -> bool {
    run.input.actor.as_ref().is_some_and(|p| p.uuid.is_some())
}

// TabExecutor объединяет исполнителя команды и обработчик подсказок.
// Прямое объявление интерфейса в классе может быть всего одно.
fn implements(interface: &str, ty: &str) -> bool {
    interface == ty || (interface == "org/bukkit/command/TabExecutor"
        && matches!(ty, "org/bukkit/command/CommandExecutor" | "org/bukkit/command/TabCompleter"))
}

fn string_type(ty: &str) -> bool {
    matches!(ty, "java/lang/Object" | "java/lang/String" | "java/lang/CharSequence" |
        "java/lang/Comparable" | "java/io/Serializable" | "java/lang/constant/Constable" |
        "java/lang/constant/ConstantDesc")
}

// JLS §4.10.3. Массив String[] приводится к T[] для каждого супертипа T строки.
fn string_array_type(ty: &str) -> bool {
    matches!(ty, "java/lang/Object" | "java/lang/Cloneable" | "java/io/Serializable")
        || ty.strip_prefix("[L").and_then(|s| s.strip_suffix(';')).is_some_and(string_type)
}

pub(crate) fn instance(run: &Run<'_>, v: &Value, ty: &str) -> Result<bool> {
    if *v == Value::Null { return Ok(false); }
    if ty == "java/lang/Object" { return Ok(true); }
    Ok(match v {
        Value::Str(_) => string_type(ty),
        Value::Host(Handle::Logger | Handle::ServerLogger | Handle::NamedLogger(_)) => ty == "java/util/logging/Logger",
        Value::Host(Handle::Slf4jLogger(_)) => ty == "org/slf4j/Logger",
        Value::Host(Handle::Uuid(_)) => matches!(ty, "java/util/UUID"|"java/lang/Comparable"|"java/io/Serializable"),
        Value::Host(Handle::Loader) => ty == "net/fabricmc/loader/api/FabricLoader",
        Value::Host(Handle::FabricInfo(view)) => view.instance(ty),
        Value::Host(Handle::Scheduler) => ty == "org/bukkit/scheduler/BukkitScheduler",
        Value::Host(Handle::Task(_)) => ty == "org/bukkit/scheduler/BukkitTask",
        Value::Host(Handle::Description) => ty == "org/bukkit/plugin/PluginDescriptionFile",
        Value::Host(Handle::Command(_)) => matches!(ty, "org/bukkit/command/Command"|"org/bukkit/command/PluginCommand"),
        Value::Host(h @ (Handle::BoxedInt(_)|Handle::BoxedLong(_)|Handle::BoxedBool(_))) => boxing::instance(h, ty),
        Value::Host(Handle::Actor(_)) => {
            current(run,v)?;
            match ty {
                "org/bukkit/entity/Player"|"net/minecraft/server/network/ServerPlayerEntity"|
                "net/minecraft/server/level/ServerPlayer"|"net/minecraft/world/entity/player/Player" => player(run),
                "org/bukkit/command/CommandSender" => true,
                "org/bukkit/command/ConsoleCommandSender" => !player(run),
                "org/bukkit/permissions/Permissible"|"org/bukkit/permissions/ServerOperator" => true,
                "org/bukkit/OfflinePlayer"|"org/bukkit/entity/Entity" => player(run),
                _ => return Err(format!("неподдерживаемая проверка типа {ty}")),
            }
        }
        Value::Host(Handle::Source(_)) => matches!(ty, "net/minecraft/server/command/ServerCommandSource"|
            "net/minecraft/commands/CommandSourceStack"),
        Value::Host(h) if run.program.descriptor.info.kind == crate::Kind::Fabric =>
            fabric::instance(run, h, ty)?,
        Value::Ref(_) => match run.state.get(v)? {
            Object::Instance { class, .. } => {
                let c = &run.program.classes[class];
                class.as_ref() == ty || c.parent.as_ref() == ty || c.interfaces.iter().any(|i| implements(i, ty))
                    || (c.parent.as_ref() == JAVA_PLUGIN && (implements("org/bukkit/command/TabExecutor", ty)
                        || matches!(ty, "org/bukkit/plugin/Plugin" | "org/bukkit/plugin/PluginBase")))
            }
            Object::Lambda { site, .. } => implements(&site.interface, ty),
            Object::Buffer(_) => matches!(ty, "java/lang/StringBuilder"|"java/lang/Appendable"|"java/lang/CharSequence"|
                "java/lang/Comparable"|"java/io/Serializable"),
            Object::Literal { .. } => matches!(ty, "com/mojang/brigadier/builder/LiteralArgumentBuilder"|"com/mojang/brigadier/builder/ArgumentBuilder"),
            Object::Array(_) => matches!(ty, "[Ljava/lang/Object;"|"java/lang/Cloneable"|"java/io/Serializable"),
            Object::StringArray(_) => string_array_type(ty),
            Object::Collection(c) => c.instance(ty),
            Object::Iterator { .. } => ty == "java/util/Iterator",
        }
        _ => return Err(format!("неподдерживаемая проверка типа {ty}")),
    })
}

fn lambda(run: &Run<'_>, v: &Value, n: usize) -> Result<Callback> {
    match run.state.get(v)? {
        Object::Lambda { site,.. } if site.params == n => Ok(Callback::function(v)),
        _ => Err(format!("ожидается обработчик с {n} аргументами")),
    }
}

fn listen(run: &mut Run<'_>, listener: &Value) -> Result<()> {
    let Object::Instance { class,.. } = run.state.get(listener)? else { return Err("нужен Listener".into()) };
    let def = &run.program.classes[class];
    if !def.interfaces.iter().any(|i| i.as_ref() == "org/bukkit/event/Listener") {
        return Err("класс не реализует Listener".into());
    }
    for method in &def.methods {
        let Some(handler) = method.event else { continue };
        if method.static_ { return Err("статический EventHandler не поддержан".into()); }
        let hook = match method.key.desc.as_ref() {
            "(Lorg/bukkit/event/player/PlayerJoinEvent;)V" => Hook::Join,
            "(Lorg/bukkit/event/player/PlayerQuitEvent;)V" => Hook::Quit,
            "(Lorg/bukkit/event/player/AsyncPlayerChatEvent;)V" => Hook::Chat,
            "(Lorg/bukkit/event/block/BlockBreakEvent;)V" => Hook::Break,
            _ => return Err(format!("неподдерживаемое событие {}",method.key)),
        };
        run.listen_event(hook,Callback { receiver: listener.clone(),method: Some(method.key.clone()) }, handler)?;
    }
    Ok(())
}

fn send(run: &mut Run<'_>, recipient: &Value, s: &str) -> Result<()> {
    current(run,recipient)?;
    let actor = run.input.actor.as_ref().ok_or("нет отправителя")?;
    let text = s.to_string();
    if !run.input.command.is_empty() { run.emit(Action::Reply(text)) }
    else if let Some(uuid) = &actor.uuid { run.emit(Action::Message { uuid: uuid.clone(), text }) }
    else { Err("нет игрока для сообщения".into()) }
}

pub(crate) fn stringify(run: &mut Run<'_>, v: &Value, kind: u8) -> Result<String> {
    match kind {
        b'Z' => Ok((v.int()? != 0).to_string()),
        b'C' => char::from_u32(u32::from(v.int()? as u16)).map(|c| c.to_string()).ok_or_else(|| "непарный суррогат".into()),
        b'L' | b'[' if matches!(v, Value::Ref(_)) => collections::render(run.state, v, &mut run.fuel),
        _ => v.display(),
    }
}

pub(crate) fn invoke(run: &mut Run<'_>, k: &Member, receiver: Option<Value>, a: &[Value]) -> Result<Option<Value>> {
    use Builtin::*;
    let builtin = *run.program.bindings.get(k).ok_or("вызов не разрешён")?;
    let this = receiver.unwrap_or(Value::Null);
    let id = run.state.serial;
    let void = Ok(None);
    let host = |h| Ok(Some(Value::Host(h)));
    let text = |s: &str| Value::text(s).map(Some);
    let bool_value = |value| Ok(Some(Value::Int(i32::from(value))));
    let first_text = |run: &mut Run<'_>, value: &Value| {
        // append(String) и println(String) не вызывают toString у других объектов.
        if k.desc.starts_with("(Ljava/lang/String;") && !matches!(value, Value::Str(_) | Value::Null) {
            return Err("ожидается строка или null".into());
        }
        stringify(run, value, k.desc.as_bytes()[1])
    };
    let actor = || run.input.actor.as_ref().ok_or_else(|| "нет отправителя".to_string());
    let command = || match &this {
        Value::Host(Handle::Command(name)) => Ok(name.as_ref()),
        _ => Err("ожидается команда".to_string()),
    };
    match builtin {
        Constructor => void,
        Require if a[0] == Value::Null => Err("requireNonNull получил null".into()),
        Require => Ok(Some(a[0].clone())),
        Text => {
            let value = first_text(run, &a[0])?;
            run.charge(value.len() / 8)?;
            text(&value)
        }
        Boxing => Ok(Some(boxing::apply(k, &this, a)?)),
        FabricInfo => fabric_metadata::apply(run, k, &this, a),
        Collection if this == Value::Null => Ok(Some(collections::factory(run, k, a)?)),
        Collection if matches!(k.name.as_ref(), "iterator" | "hasNext" | "next") =>
            collections::iterate(run, k, &this, a),
        Collection if matches!(&this, Value::Host(Handle::FabricInfo(_))) => fabric_metadata::apply(run, k, &this, a),
        Collection => {
            let Object::Collection(c) = run.state.get(&this)? else { return Err("ожидается коллекция".into()) };
            run.charge(c.cost(k, a))?;
            run.state.collection(&this, k, a)
        }
        StringOp => {
            run.charge(strings::cost(run.state, k, &this, a)?)?;
            Ok(Some(strings::apply(run.state, k, &this, a)?))
        }
        Buffer => {
            let Object::Buffer(buffer) = run.state.get(&this)? else { return Err("ожидается StringBuilder".into()) };
            if k.desc.as_ref() == "(I)V" {
                // Начальная ёмкость не задаёт длину и не требует немедленного выделения памяти.
                if a[0].int()? < 0 { return Err("отрицательная ёмкость StringBuilder".into()); }
                return void;
            }
            // В отличие от append(String), конструктор не принимает null.
            if k.name.as_ref() == "<init>" && matches!(a, [Value::Null]) {
                return Err("конструктор StringBuilder не принимает null".into());
            }
            if k.name.as_ref() == "toString" {
                let value = Value::text(buffer.as_str())?;
                run.charge(buffer.len() / 8)?;
                return Ok(Some(value));
            }
            if let [value, rest @ ..] = a {
                let (suffix, scan) = if k.desc.starts_with("(Ljava/lang/CharSequence;") {
                    strings::append_sequence(run.state, value, rest)?
                } else { (first_text(run, value)?, 0) };
                run.charge(scan + suffix.len() / 8)?;
                let Object::Buffer(s) = run.state.get_mut(&this)? else { return Err("ожидается StringBuilder".into()) };
                if s.len() + suffix.len() > MAX_STRING { return Err("слишком длинная строка".into()); }
                s.push_str(&suffix);
            }
            if k.name.as_ref() == "<init>" { void } else { Ok(Some(this)) }
        }
        // Общее назначение вывода не означает, что ссылки на журналы равны.
        // Копируем только ссылку на имя, без бессрочного реестра имён.
        Logger => match (k.owner.as_ref(), a) {
            ("java/util/logging/Logger", [Value::Str(name)]) => host(Handle::NamedLogger(name.clone())),
            ("org/slf4j/LoggerFactory", [Value::Str(name)]) => host(Handle::Slf4jLogger(name.clone())),
            ("org/bukkit/Bukkit" | "org/bukkit/Server", []) => host(Handle::ServerLogger),
            (_, []) => host(Handle::Logger),
            _ => Err("getLogger ожидает имя журнала, получен null или неверный тип".into()),
        },
        Log|Print => {
            let mut s = a.first().map(|v| first_text(run, v)).transpose()?.unwrap_or_default();
            if let Some(value) = a.get(1) && let Some(at) = s.find("{}") {
                let replacement = stringify(run, value, b'L')?;
                if s.len() - 2 + replacement.len() > MAX_STRING { return Err("слишком длинное сообщение JAR".into()); }
                s.replace_range(at..at + 2, &replacement);
            }
            run.emit(Action::Log(s))?;
            void
        }
        PluginName => text(&run.program.descriptor.display_name),
        Description => host(Handle::Description),
        Enabled => bool_value(run.state.enabled),
        DescriptionField => {
            if this != Value::Host(Handle::Description) { return Err("нет описания плагина".into()); }
            let d = &run.program.descriptor;
            match k.name.as_ref() {
                "getName" => text(&d.display_name),
                "getVersion" => text(&d.info.version),
                "getFullName" => text(&format!("{} v{}", d.display_name, d.info.version)),
                "getMain" => text(&d.entries[0].0.replace('/', ".")),
                "getDescription" => d.description.as_deref().map_or(Ok(Some(Value::Null)), text),
                _ => Err("неизвестное поле описания".into()),
            }
        }
        PluginOwner => Ok(Some(run.state.roots.first().cloned().ok_or("нет владельца")?)),
        Server => host(Handle::Server),
        PlayerServer => { current(run, &this)?; host(Handle::Server) }
        Manager => host(Handle::Manager),
        Scheduler => host(Handle::Scheduler),
        Events => { listen(run,&a[0])?; void }
        GetCommand => {
            let name = a[0].string()?.to_ascii_lowercase();
            match run.state.commands.iter().find(|c| c.name == name) {
                Some(c) => host(Handle::Command(c.primary.as_str().into())),
                None => Ok(Some(Value::Null)),
            }
        }
        CommandName => text(command()?),
        CommandField|CommandAllowed => {
            let name = command()?;
            let spec = run.state.commands.iter().find(|c| c.primary == name).ok_or("нет описания команды")?;
            match k.name.as_ref() {
                "getDescription" => text(&spec.description),
                "getUsage" => text(&spec.usage),
                "getPermission" => spec.permission.as_deref().map_or(Ok(Some(Value::Null)), text),
                "testPermissionSilent" => {
                    current(run, &a[0])?;
                    bool_value(spec.allows(actor()?.level))
                }
                _ => Err("неизвестное поле команды".into()),
            }
        }
        TabCompleter => {
            if a.is_empty() { return Ok(Some(run.tab_completer(command()?))); }
            run.set_tab_completer(command()?, &a[0])?;
            void
        }
        Executor => {
            if !run.enabling { return Err("setExecutor доступен при включении".into()); }
            if a[0] == Value::Null {
                // После onEnable для команды без своего исполнителя включится
                // onCommand главного класса плагина.
                run.state.executors.remove(command()?);
                return void;
            }
            let cb = match run.state.get(&a[0])? {
                Object::Instance { class,.. } => {
                    let key = Member { owner: class.clone(), name: "onCommand".into(), desc: ON_COMMAND.into() };
                    if run.program.method(&key).is_none() { return Err("нет onCommand".into()); }
                    Callback { receiver: a[0].clone(), method: Some(key) }
                }
                _ => lambda(run,&a[0],4)?,
            };
            run.state.executors.insert(command()?.to_string(),cb);
            void
        }
        Name => { current(run,&this)?; text(&actor()?.name) }
        Op => {
            current(run,&this)?;
            let level = actor()?.level;
            bool_value(match a.first() {
                Some(name) => run.program.descriptor.permissions.has(name.string()?, level),
                None => level >= 4,
            })
        }
        UserId|SdkUuid => {
            current(run,&this)?;
            let s = actor()?.uuid.as_deref().ok_or("нет UUID игрока")?;
            if matches!(builtin,UserId) { host(Handle::Uuid(s.into())) } else { text(s) }
        }
        Send => { send(run,&this,a[0].string()?)?; void }
        EventPlayer|Player => { current(run,&this)?; host(Handle::Actor(id)) }
        EventBlock => {
            current(run,&this)?;
            if run.input.block.is_none() { return Err("нет снимка блока".into()); }
            host(Handle::Block(id))
        }
        Coordinate(_) | Material => {
            if this != Value::Host(Handle::Block(id)) { return Err("снимок блока уже недействителен".into()); }
            let block = run.input.block.as_ref().ok_or("нет снимка блока")?;
            if let Coordinate(axis) = builtin { Ok(Some(Value::Int(block.pos[axis]))) }
            else { host(Handle::Material(block.material.as_str().into())) }
        }
        MaterialName => {
            let Value::Host(Handle::Material(name)) = this else { return Err("ожидается материал".into()) };
            text(&name)
        }
        Broadcast => {
            run.emit(Action::Broadcast(a[0].string()?.to_string()))?;
            if k.desc.ends_with('I') { Ok(Some(Value::Int(run.state.online))) } else { void }
        }
        Later|CancelTask|CancelTasks|CancelTaskId|SdkEvery if run.completing =>
            Err("подсказки не могут изменять очередь задач".into()),
        Later|CancelTasks => {
            if this != Value::Host(Handle::Scheduler) || run.state.roots.first() != a.first() {
                return Err("задачей может управлять только её плагин".into());
            }
            if matches!(builtin, CancelTasks) {
                run.state.tasks.cancel_all();
                return void;
            }
            if !run.state.enabled { return Err("для постановки задачи плагин должен быть включён".into()); }
            let delay = a.get(2).map(Value::long).transpose()?.unwrap_or(1);
            let period = a.get(3).map(Value::long).transpose()?;
            let cb = lambda(run,&a[1],0)?;
            host(Handle::Task(run.state.tasks.schedule(run.state.tick,cb,delay,period)?))
        }
        CancelTask => {
            let Value::Host(Handle::Task(task)) = this else { return Err("ожидается задача".into()) };
            run.state.tasks.cancel(task.id());
            void
        }
        TaskInfo => {
            let Value::Host(Handle::Task(task)) = this else { return Err("ожидается задача".into()) };
            match k.name.as_ref() {
                "getTaskId" => Ok(Some(Value::Int(task.id()))),
                "isCancelled" => bool_value(task.is_cancelled()),
                _ => bool_value(true),
            }
        }
        CancelTaskId|TaskQueue => {
            if this != Value::Host(Handle::Scheduler) { return Err("ожидается планировщик".into()); }
            let id = a[0].int()?;
            if matches!(builtin, TaskQueue) {
                return bool_value(if k.name.as_ref() == "isQueued" { run.state.tasks.is_queued(id) }
                    else { run.state.tasks.is_running(id) });
            }
            run.state.tasks.cancel(id);
            void
        }
        ChatMessage => { current(run,&this)?; text(run.output.replacement.as_ref().unwrap_or(&run.input.message)) }
        ChatSet => {
            current(run,&this)?;
            run.output.replacement = Some(a[0].string()?.to_string());
            void
        }
        Cancel => {
            current(run,&this)?;
            run.output.cancelled = a.is_empty() || a[0].int()? != 0;
            void
        }
        Cancelled => { current(run,&this)?; bool_value(run.output.cancelled) }
        Loader => host(Handle::Loader),
        Environment => host(Handle::Dedicated),
        Development => bool_value(false),
        Listen => {
            let Value::Host(Handle::Hook(hook)) = this else { return Err("неизвестное событие Fabric".into()) };
            fabric::register(run, hook, &a[0])?;
            void
        }
        CommandLiteral => {
            let name = a[0].string()?.into();
            Ok(Some(run.state.allocate(Object::Literal { name, executor: Value::Null })?))
        }
        Execute => {
            let Object::Literal { executor,.. } = run.state.get_mut(&this)? else { return Err("ожидается буквальная команда".into()) };
            *executor = a[0].clone();
            Ok(Some(this))
        }
        Dispatch => {
            let Object::Literal { name,executor } = run.state.get(&a[0])? else { return Err("неизвестное дерево команд".into()) };
            let mut command = Command::new(name)?;
            command.literal = true;
            run.register(command, lambda(run,executor,1)?)?;
            Ok(Some(a[0].clone()))
        }
        Source => { current(run,&this)?; host(Handle::Source(id)) }
        GameText => host(Handle::GameText(a[0].string()?.into())),
        SendText => {
            let Value::Host(Handle::GameText(s)) = &a[0] else { return Err("ожидается текст".into()) };
            if a.len() > 1 && a[1].int()? != 0 { return Err("вывод в action bar пока не поддержан".into()); }
            send(run,&this,s)?;
            void
        }
        SdkListen(hook) => {
            let n = usize::from(!matches!(hook,Hook::Start|Hook::Stop));
            run.listen(hook,lambda(run,&a[0],n)?)?;
            void
        }
        SdkCommand => {
            let mut cmd = Command::new(a[0].string()?)?;
            let level = a[1].int()?;
            if !(0..=4).contains(&level) { return Err("уровень должен быть 0–4".into()); }
            cmd.level = level as u8;
            run.register(cmd,lambda(run,&a[2],1)?)?;
            void
        }
        SdkEvery => {
            let period = i64::from(a[0].int()?);
            let cb = lambda(run,&a[1],0)?;
            run.state.tasks.schedule(run.state.tick,cb,period,Some(period))?;
            void
        }
        SdkReply|SdkSend => { send(run,&a[0],a[1].string()?)?; void }
        SdkArg => {
            current(run,&this)?;
            text(run.input.args.get(a[0].int()? as usize).map_or("",String::as_str))
        }
        SdkLabel => { current(run,&this)?; text(&run.input.command) }
    }
}

#[cfg(test)]
mod string_type_tests {
    use super::{string_array_type, string_type};

    #[test]
    fn string_arrays_accept_every_string_supertype_as_a_component() {
        for ty in ["java/lang/String", "java/lang/Object", "java/lang/CharSequence", "java/lang/Comparable",
            "java/io/Serializable", "java/lang/constant/Constable", "java/lang/constant/ConstantDesc"] {
            assert!(string_type(ty));
            assert!(string_array_type(&format!("[L{ty};")));
        }
        for ty in ["java/lang/Object", "java/lang/Cloneable", "java/io/Serializable"] {
            assert!(string_array_type(ty));
        }
        for ty in ["[Ljava/lang/Integer;", "[Ljava/lang/Cloneable;", "[[Ljava/lang/String;", "[I",
            "java/lang/constant/ConstantDesc", "java/lang/String"] {
            assert!(!string_array_type(ty));
        }
    }
}
