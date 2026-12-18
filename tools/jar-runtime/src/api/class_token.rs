//! Литералы типов в пределах одного мода. Имя не открывает файл, не
//! загружает класс по строке и не даёт доступа к полям или методам.
//! JLS §15.8.2, https://docs.oracle.com/en/java/javase/25/docs/api/java.base/java/lang/Class.html
use crate::class::Member;
use crate::runtime::{Handle, Program, Run, Value};
use crate::translate::Mode;
use crate::{Kind, Result};

pub(super) fn instance(ty: &str) -> bool {
    matches!(ty, "java/lang/Class" | "java/io/Serializable" | "java/lang/constant/Constable" |
        "java/lang/invoke/TypeDescriptor" | "java/lang/invoke/TypeDescriptor$OfField" |
        "java/lang/reflect/Type" | "java/lang/reflect/AnnotatedElement" | "java/lang/reflect/GenericDeclaration")
}

// Разрешаем только типы, которыми уже оперирует исполнитель. Ссылка
// на неизвестный класс не должна превращаться в фиктивный объект Class.
pub(crate) fn known(program: &Program, name: &str) -> bool {
    if name.starts_with('[') {
        return super::arrays::supported_type(name) || crate::arrays::component(name)
            .is_some_and(|ty| super::guest_component(program,ty));
    }
    if super::guest_component(program,name) || super::string_type(name) || matches!(name,
        "java/lang/Class" | "java/lang/Integer" | "java/lang/Boolean" | "java/lang/Long" |
        "java/lang/Number" | "java/lang/StringBuilder" | "java/util/UUID" |
        "java/util/List" | "java/util/Map" | "java/util/Set" | "java/util/Collection" |
        "java/util/ArrayList" | "java/util/HashMap" | "java/util/HashSet") {
        return true;
    }
    let kind = program.descriptor.info.kind;
    if name.starts_with("org/bukkit/") && kind != Kind::Bukkit { return false; }
    if (name.starts_with("net/fabricmc/") || name.starts_with("net/minecraft/")) && kind != Kind::Fabric {
        return false;
    }
    super::host_interface(name) || matches!(name,
        "net/minecraft/server/MinecraftServer" | "net/minecraft/class_2561" |
        "net/minecraft/class_5250" | "net/minecraft/class_2583" | "net/minecraft/class_124")
}

pub(super) fn resolve(key: &Member, mode: Mode) -> bool {
    mode == Mode::Virtual && key.owner.as_ref() == "java/lang/Class" &&
        matches!((key.name.as_ref(),key.desc.as_ref()),
            ("getName","()Ljava/lang/String;") | ("isArray" | "isRecord","()Z") |
            ("isInstance","(Ljava/lang/Object;)Z") | ("cast","(Ljava/lang/Object;)Ljava/lang/Object;"))
}

pub(super) fn apply(run: &mut Run<'_>, k: &Member, this: &Value, args: &[Value]) -> Result<Value> {
    let Value::Host(Handle::Class(name)) = this else { return Err("ожидается литерал класса".into()) };
    let flag = |ok| Ok(Value::Int(i32::from(ok)));
    match (k.name.as_ref(),args) {
        ("getName",[]) => {
            run.charge(name.len() / 8)?;
            Value::text(name.replace('/', "."))
        }
        ("isArray",[]) => flag(name.starts_with('[')),
        ("isRecord",[]) => flag(run.program.classes.get(name)
            .is_some_and(|c| c.parent.as_ref() == crate::class::record::PARENT)),
        ("isInstance",[v]) => {
            v.check(crate::class::Type::Ref)?;
            flag(super::instance(run,v,name)?)
        }
        ("cast",[v]) => {
            v.check(crate::class::Type::Ref)?;
            if *v == Value::Null || super::instance(run,v,name)? { Ok(v.clone()) }
            else { Err(format!("объект не имеет тип {name}")) }
        }
        _ => Err("неподдерживаемая операция Class".into()),
    }
}
