//! Регистрация по полному имени интерфейса и сигнатуре. Два события
//! с одинаковым числом аргументов не обязательно взаимозаменяемы.
use crate::{Kind, Result, Text};
use crate::class::{Class, Member};
use crate::runtime::{Callback, Handle, Hook, Object, Run, Value};

struct Event {
    owner: &'static str,
    field: &'static str,
    hook: Hook,
    interface: &'static str,
    name: &'static str,
    descriptor: &'static str,
}

include!(concat!(env!("OUT_DIR"), "/fabric_events.rs"));

pub(crate) fn is_callback(interface: &str) -> bool {
    EVENTS.iter().any(|e| e.interface == interface)
}

// Метод именованного слушателя вызывает ядро. Ссылка на него может
// отсутствовать среди инструкций вызывающего мода.
pub(crate) fn listener_method(owner: &Text, interface: &str) -> Option<Member> {
    let event = EVENTS.iter().find(|e| e.interface == interface)?;
    Some(Member { owner: owner.clone(), name: event.name.into(), desc: event.descriptor.into() })
}

// Проверяем обычные классы при переводе, как уже проверяются лямбды.
// Наследование методов произвольных классов здесь пока недоступно.
pub(crate) fn validate_listeners(class: &Class) -> Result<()> {
    for interface in &class.interfaces {
        let Some(key) = listener_method(&class.name, interface) else { continue };
        if !class.methods.iter().any(|m| m.public && !m.static_ && m.key == key) {
            return Err(format!("в классе {} для {} нужен публичный метод экземпляра {}{}",
                class.name, interface, key.name, key.desc));
        }
    }
    Ok(())
}

pub(super) fn hook(owner: &str, name: &str) -> Option<Hook> {
    EVENTS.iter().find(|e| e.owner == owner && e.field == name).map(|e| e.hook)
}

// При возврате из обобщённого метода javac восстанавливает тип через
// checkcast. Разрешены именно типы полей и параметров из contracts/fabric.json.
pub(super) fn instance(run: &Run<'_>, handle: &Handle, ty: &str) -> Result<bool> {
    let expected = match handle {
        Handle::Hook(h) if EVENTS.iter().any(|e| e.hook == *h) => "net/fabricmc/fabric/api/event/Event",
        Handle::Dedicated | Handle::ClientEnvironment => return Ok(environment_type(ty)),
        Handle::Server => "net/minecraft/server/MinecraftServer",
        Handle::Dispatcher => "com/mojang/brigadier/CommandDispatcher",
        Handle::Registry => "net/minecraft/commands/CommandBuildContext",
        Handle::Environment => "net/minecraft/commands/Commands$CommandSelection",
        Handle::Sender => "net/fabricmc/fabric/api/networking/v1/PacketSender",
        Handle::Connection(id) => {
            if *id != run.state.serial || run.input.actor.is_none() {
                return Err("объект события уже недействителен".into());
            }
            "net/minecraft/server/network/ServerGamePacketListenerImpl"
        }
        Handle::World(id) | Handle::Block(id) | Handle::BlockState(id) | Handle::BlockEntity(id)
            if *id != run.state.serial || run.input.block.is_none() =>
                return Err("снимок блока уже недействителен".into()),
        Handle::World(_) => "net/minecraft/world/level/Level",
        Handle::Block(_) => "net/minecraft/core/BlockPos",
        Handle::BlockState(_) => "net/minecraft/world/level/block/state/BlockState",
        Handle::BlockEntity(_) => "net/minecraft/world/level/block/entity/BlockEntity",
        _ => return Err(format!("неподдерживаемая проверка типа {ty}")),
    };
    Ok(ty == expected)
}

pub(super) fn environment_type(ty: &str) -> bool {
    matches!(ty, "net/fabricmc/api/EnvType" | "java/lang/Enum" | "java/lang/Comparable"
        | "java/io/Serializable" | "java/lang/constant/Constable" | "java/lang/Object")
}

pub(super) fn register(run: &mut Run<'_>, hook: Hook, value: &Value) -> Result<()> {
    if run.program.descriptor.info.kind != Kind::Fabric {
        return Err("на события Fabric могут подписываться только моды Fabric".into());
    }
    let event = EVENTS.iter().find(|e| e.hook == hook).ok_or("неизвестное событие Fabric")?;
    let callback = match run.state.get(value)? {
        Object::Lambda { site, .. } if site.interface.as_ref() == event.interface
            && site.name.as_ref() == event.name && site.descriptor.as_ref() == event.descriptor =>
            Callback::function(value),
        Object::Instance { class, .. } if run.program.classes[class].interfaces.iter().any(|i| i.as_ref() == event.interface) => {
            let key = Member { owner: class.clone(), name: event.name.into(), desc: event.descriptor.into() };
            if run.program.method(&key).is_none_or(|m| m.static_ || !m.public) {
                return Err(format!("нет метода {key}"));
            }
            Callback { receiver: value.clone(), method: Some(key) }
        }
        _ => return Err(format!("ожидался {}.{}{}", event.interface, event.name, event.descriptor)),
    };
    run.listen(hook, callback)
}

pub(crate) fn supports_callback(key: &Member) -> bool {
    EVENTS.iter().any(|e| key.owner.as_ref() == e.interface && key.name.as_ref() == e.name
        && key.desc.as_ref() == e.descriptor)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api;
    use crate::class::{Method, Signature};
    use crate::runtime::{Actor, Block, Program, State};

    fn listener(event: &Event) -> Class {
        Class {
            name: "probe/Named".into(), form: crate::class::Form::Concrete, ancestors: vec![], dispatch: Default::default(), parent: "java/lang/Object".into(), public: false,
            interfaces: vec![event.interface.into()], fields: vec![], methods: vec![Method {
                key: Member { owner: "probe/Named".into(), name: event.name.into(), desc: event.descriptor.into() },
                signature: Signature::parse(event.descriptor).unwrap(), public: true, static_: false, event: None,
                locals: 16, stack: 1, ops: vec![],
            }],
        }
    }

    fn program(kind: Kind) -> Program {
        Program {
            descriptor: crate::descriptor::Descriptor {
                observer_classes: vec![], observers: vec![],
                info: crate::Info { kind, name: "probe".into(), version: "1".into() },
                display_name: "Probe".into(), description: None, licenses: Default::default(),
                authors: Default::default(), contributors: Default::default(), custom_keys: Default::default(),
                provides: Default::default(), permissions: Default::default(),
                entries: vec![], commands: vec![],
            },
            classes: Default::default(), bindings: Default::default(),
        }
    }

    fn startup<'a>(program: &'a Program, state: &'a mut State) -> Run<'a> {
        Run {
            program, state, input: Default::default(), output: Default::default(),
            fuel: 50000, enabling: true, completing: false,
        }
    }

    #[test]
    fn environments_are_exact_and_values_are_independent() {
        use crate::translate::Mode;
        let mut program = program(Kind::Fabric);
        let mut state = State::default();
        let key = |name: &str, desc: &str| Member { owner: "net/fabricmc/api/EnvType".into(), name:name.into(), desc:desc.into() };
        let values = key("values", "()[Lnet/fabricmc/api/EnvType;");
        let by_name = key("valueOf", "(Ljava/lang/String;)Lnet/fabricmc/api/EnvType;");
        for method in [&values, &by_name] {
            assert!(api::resolve(method, false, Mode::Virtual).is_none());
            assert!(api::resolve(method, false, Mode::Special).is_none());
            program.bindings.insert(method.clone(), api::resolve(method, false, Mode::Static).unwrap());
        }
        let mut run = startup(&program, &mut state);
        for name in ["client", "Server", " SERVER", "SERVER ", ""] {
            assert!(api::invoke(&mut run, &by_name, None, &[Value::text(name).unwrap()]).is_err());
        }
        assert!(api::invoke(&mut run, &by_name, None, &[Value::Null]).is_err());
        let first = api::invoke(&mut run, &values, None, &[]).unwrap().unwrap();
        let second = api::invoke(&mut run, &values, None, &[]).unwrap().unwrap();
        assert_ne!(first, second);
        use super::super::arrays::array_access;
        let client = Value::Host(Handle::ClientEnvironment);
        let server = Value::Host(Handle::Dedicated);
        array_access(&mut run, &first, 0, Some(server.clone())).unwrap();
        assert!(array_access(&mut run, &first, 0, Some(Value::Host(Handle::Loader))).is_err());
        assert!(array_access(&mut run, &first, 0, Some(Value::text("CLIENT").unwrap())).is_err());
        assert_eq!(array_access(&mut run, &first, 0, None).unwrap(), Some(server));
        assert_eq!(array_access(&mut run, &second, 0, None).unwrap(), Some(client));
        array_access(&mut run, &first, 0, Some(Value::Null)).unwrap();
        for ty in ["[Lnet/fabricmc/api/EnvType;", "[Ljava/lang/Enum;", "[Ljava/lang/Object;"] {
            assert!(api::instance(&run, &first, ty).unwrap());
        }
        assert!(!api::instance(&run, &first, "[Ljava/lang/String;").unwrap());
        for name in ["CLIENT", "SERVER"] {
            let item = api::invoke(&mut run, &by_name, None, &[Value::text(name).unwrap()]).unwrap().unwrap();
            assert_eq!(item, Value::Host(api::constant(&key(name,"Lnet/fabricmc/api/EnvType;")).unwrap()));
            assert_eq!(item.display().unwrap(), name);
        }
    }

    #[test]
    fn concrete_listeners_need_their_exact_public_method() {
        for event in EVENTS {
            let mut class = listener(event);
            validate_listeners(&class).unwrap();
            class.methods[0].public = false;
            assert!(validate_listeners(&class).is_err());
            class.methods[0].public = true;
            class.methods[0].static_ = true;
            assert!(validate_listeners(&class).is_err());
            class.methods[0].static_ = false;
            class.methods[0].key.name = "notTheEvent".into();
            assert!(validate_listeners(&class).is_err());
            class.methods[0].key.name = event.name.into();
            class.methods[0].key.desc = "(Ljava/lang/Object;)V".into();
            assert!(validate_listeners(&class).is_err());
            class.methods.clear();
            assert!(validate_listeners(&class).is_err());
        }
    }

    #[test]
    fn registration_checks_mod_kind_event_and_listener_interface() {
        let key = Member { owner: "net/fabricmc/fabric/api/event/Event".into(),
            name: "register".into(), desc: "(Ljava/lang/Object;)V".into() };
        let event = EVENTS.iter().find(|e| e.hook == Hook::PlayerJoin).unwrap();
        for kind in [Kind::Bukkit, Kind::Fabric] {
            let mut program = program(kind);
            let class = listener(event);
            let mut state = State::default();
            let callback = state.allocate(Object::Instance {
                class: class.name.clone(), fields: Default::default(),
            }).unwrap();
            program.classes.insert(class.name.clone(), class);
            program.bindings.insert(key.clone(), api::resolve(&key, false, crate::translate::Mode::Virtual).unwrap());
            let mut run = startup(&program, &mut state);
            let mut subscribe = |receiver| api::invoke(&mut run, &key, Some(Value::Host(receiver)),
                std::slice::from_ref(&callback));
            assert!(subscribe(Handle::Server).is_err());
            assert!(subscribe(Handle::Hook(Hook::PlayerLeave)).is_err());
            let result = subscribe(Handle::Hook(event.hook));
            if kind == Kind::Fabric { assert_eq!(result, Ok(None)); } else { assert!(result.is_err()); }
        }
    }

    #[test]
    fn shared_actor_handles_cannot_route_fabric_messages_through_bukkit() {
        use crate::translate::Mode;
        for kind in [Kind::Fabric, Kind::Bukkit] {
            for (owner, name) in [
                ("org/bukkit/command/CommandSender", "sendMessage"),
                ("org/bukkit/entity/Player", "sendPlainMessage"),
                ("org/bukkit/conversations/Conversable", "sendRawMessage"),
            ] {
                let key = Member { owner: owner.into(), name: name.into(), desc: "(Ljava/lang/String;)V".into() };
                let mut program = program(kind);
                assert!(api::resolve(&key, false, Mode::Special).is_none());
                program.bindings.insert(key.clone(), api::resolve(&key, false, Mode::Virtual).unwrap());
                let mut state = State::default();
                let mut run = startup(&program, &mut state);
                run.enabling = false;
                run.input.actor = Some(Actor { name: "Проба".into(), kind: crate::ActorKind::Player("id".into()), level: 0 });
                run.input.command = "test".into();
                let serial = run.state.serial;
                let msg = [Value::text("ответ").unwrap()];
                for bad in [Handle::Source(serial), Handle::Actor(serial + 1), Handle::Event(serial)] {
                    assert!(api::invoke(&mut run, &key, Some(Value::Host(bad)), &msg).is_err());
                }
                assert!(run.output.actions.is_empty());
                let result = api::invoke(&mut run, &key, Some(Value::Host(Handle::Actor(serial))), &msg);
                if kind == Kind::Bukkit {
                    assert_eq!(result, Ok(None));
                    assert_eq!(run.output.actions, [crate::Action::Reply("ответ".into())]);
                } else {
                    assert!(result.is_err());
                    assert!(run.output.actions.is_empty());
                }
            }
        }
    }

    #[test]
    fn casts_accept_exact_declared_event_types_and_reject_stale_snapshots() {
        let program = program(Kind::Fabric);
        let mut state = State::default();
        let mut run = startup(&program, &mut state);
        run.input.actor = Some(Actor { name: "Проба".into(), kind: crate::ActorKind::Player("id".into()), level: 0 });
        run.input.block = Some(Block { pos: [1, 2, 3], material: "CHEST".into(), has_entity: true });
        let id = run.state.serial;
        let event_type = "net/fabricmc/fabric/api/event/Event";
        assert!(api::instance(&run, &Value::Host(Handle::Dedicated), "net/fabricmc/api/EnvType").unwrap());
        assert!(api::instance(&run, &Value::Host(Handle::Hook(Hook::Join)), event_type).is_err());
        for event in EVENTS {
            let field = Value::Host(Handle::Hook(event.hook));
            assert_eq!(api::instance(&run, &field, event_type), Ok(true));
            assert_eq!(api::instance(&run, &field, event.interface), Ok(false));
            let args = match event.hook {
                Hook::Commands => vec![Handle::Dispatcher, Handle::Registry, Handle::Environment],
                Hook::Connect => vec![Handle::Connection(id), Handle::Sender, Handle::Server],
                Hook::Disconnect => vec![Handle::Connection(id), Handle::Server],
                Hook::PlayerJoin | Hook::PlayerLeave => vec![Handle::Actor(id)],
                Hook::BeforeBreak | Hook::AfterBreak | Hook::BreakCancelled =>
                    vec![Handle::World(id), Handle::Actor(id), Handle::Block(id),
                         Handle::BlockState(id), Handle::BlockEntity(id)],
                _ => vec![Handle::Server],
            };
            let types = event.descriptor[1..].split_once(')').unwrap().0;
            assert_eq!(types.matches(';').count(), args.len());
            for (handle, descriptor) in args.into_iter().zip(types.split_terminator(';')) {
                let ty = descriptor.strip_prefix('L').unwrap();
                let value = Value::Host(handle);
                assert_eq!(api::instance(&run, &value, ty), Ok(true), "{ty}");
                if !matches!(value, Value::Host(Handle::Actor(_))) {
                    assert_eq!(api::instance(&run, &value, "probe/Unknown"), Ok(false));
                }
            }
        }
        run.state.serial += 1;
        for handle in [Handle::World(id), Handle::Block(id), Handle::BlockState(id),
                       Handle::BlockEntity(id), Handle::Connection(id)] {
            assert!(api::instance(&run, &Value::Host(handle), event_type).is_err());
        }
    }
}
