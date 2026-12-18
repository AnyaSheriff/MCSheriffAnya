//! Неизменяемые обёртки Java SE 25. Вызовы через Number допускают
//! только Integer и Long. Описания методов в contracts/java.json.
use crate::Result;
use crate::class::Member;
use crate::runtime::{Handle, Value};
use crate::translate::Mode;

const INTEGER: &str = "java/lang/Integer";
const LONG: &str = "java/lang/Long";
const BOOLEAN: &str = "java/lang/Boolean";
const NUMBER: &str = "java/lang/Number";

pub(super) fn resolve(k: &Member, mode: Mode) -> bool {
    matches!((mode, k.owner.as_ref(), k.name.as_ref(), k.desc.as_ref()),
        (Mode::Static, INTEGER, "valueOf", "(I)Ljava/lang/Integer;") |
        (Mode::Static, LONG, "valueOf", "(J)Ljava/lang/Long;") |
        (Mode::Static, BOOLEAN, "valueOf", "(Z)Ljava/lang/Boolean;") |
        (Mode::Virtual, INTEGER | LONG | NUMBER, "intValue", "()I") |
        (Mode::Virtual, INTEGER | LONG | NUMBER, "longValue", "()J") |
        (Mode::Virtual, BOOLEAN, "booleanValue", "()Z") |
        (Mode::Virtual, INTEGER | LONG | BOOLEAN, "equals", "(Ljava/lang/Object;)Z") |
        (Mode::Virtual, INTEGER | LONG | BOOLEAN, "hashCode", "()I") |
        (Mode::Virtual, INTEGER | LONG | BOOLEAN, "toString", "()Ljava/lang/String;")
    )
}

pub(super) fn instance(handle: &Handle, ty: &str) -> bool {
    if matches!(ty, "java/lang/Comparable" | "java/io/Serializable" | "java/lang/constant/Constable") {
        return matches!(handle, Handle::BoxedInt(_) | Handle::BoxedLong(_) | Handle::BoxedBool(_));
    }
    matches!((handle, ty),
        (Handle::BoxedInt(_) | Handle::BoxedLong(_), NUMBER | "java/lang/constant/ConstantDesc") |
        (Handle::BoxedInt(_), INTEGER | "java/lang/Object") |
        (Handle::BoxedLong(_), LONG | "java/lang/Object") |
        (Handle::BoxedBool(_), BOOLEAN | "java/lang/Object")
    )
}

pub(super) fn apply(k: &Member, this: &Value, args: &[Value]) -> Result<Value> {
    use Handle::{BoxedBool, BoxedInt, BoxedLong};
    use Value::{Host, Int, Long};

    let owner = k.owner.as_ref();
    let name = k.name.as_ref();
    if name == "valueOf" {
        return Ok(Host(match (owner, args) {
            (INTEGER, [Int(i)]) => BoxedInt(*i),
            (LONG, [Long(i)]) => BoxedLong(*i),
            (BOOLEAN, [Int(i)]) => BoxedBool(*i != 0),
            _ => return Err("неверный аргумент valueOf".into()),
        }));
    }
    let Host(handle) = this else { return Err("ожидается объект числа или логического значения".into()) };
    if !instance(handle, owner) { return Err(format!("ожидается объект {owner}")); }
    match (handle, name, args) {
        (_, "equals", [other]) => Ok(Int(i32::from(this == other))),
        (BoxedInt(i), "intValue" | "hashCode", []) => Ok(Int(*i)),
        (BoxedInt(i), "longValue", []) => Ok(Long(i64::from(*i))),
        (BoxedLong(i), "longValue", []) => Ok(Long(*i)),
        (BoxedLong(i), "intValue", []) => Ok(Int(*i as i32)),
        (BoxedLong(i), "hashCode", []) => Ok(Int((*i as i32) ^ ((*i >> 32) as i32))),
        (BoxedBool(b), "booleanValue", []) => Ok(Int(i32::from(*b))),
        (BoxedBool(b), "hashCode", []) => Ok(Int(if *b { 1231 } else { 1237 })),
        (BoxedInt(i), "toString", []) => Value::text(i.to_string()),
        (BoxedLong(i), "toString", []) => Value::text(i.to_string()),
        (BoxedBool(b), "toString", []) => Value::text(b.to_string()),
        _ => Err("неподдерживаемая операция с обёрткой Java".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use Handle::{BoxedBool, BoxedInt, BoxedLong};
    use Value::{Host, Int, Long, Null};

    fn key(owner: &str, name: &str, desc: &str) -> Member {
        Member { owner: owner.into(), name: name.into(), desc: desc.into() }
    }

    fn call(owner: &str, name: &str, desc: &str, this: &Value, args: &[Value]) -> Result<Value> {
        let k = key(owner, name, desc);
        let mode = if name == "valueOf" { Mode::Static } else { Mode::Virtual };
        assert!(resolve(&k, mode), "{k}");
        assert!(!super::super::strings::resolve(&k, mode), "{k}");
        assert!(!resolve(&k, Mode::Special), "{k}");
        apply(&k, this, args)
    }

    #[test]
    fn integer_and_long_unbox_only_through_their_own_class_or_number() {
        let i = call(INTEGER, "valueOf", "(I)Ljava/lang/Integer;", &Null, &[Int(-7)]).unwrap();
        let n = 0x1234_5678_ffff_fff9i64;
        let l = call(LONG, "valueOf", "(J)Ljava/lang/Long;", &Null, &[Long(n)]).unwrap();
        assert_eq!(i, Host(BoxedInt(-7)));
        assert_eq!(l, Host(BoxedLong(n)));
        for owner in [INTEGER, NUMBER] {
            assert_eq!(call(owner, "intValue", "()I", &i, &[]), Ok(Int(-7)));
            assert_eq!(call(owner, "longValue", "()J", &i, &[]), Ok(Long(-7)));
        }
        for owner in [LONG, NUMBER] {
            assert_eq!(call(owner, "intValue", "()I", &l, &[]), Ok(Int(-7)));
            assert_eq!(call(owner, "longValue", "()J", &l, &[]), Ok(Long(n)));
        }
        assert!(call(INTEGER, "intValue", "()I", &l, &[]).is_err());
        assert!(call(LONG, "longValue", "()J", &i, &[]).is_err());
        assert!(call(LONG, "valueOf", "(J)Ljava/lang/Long;", &Null, &[Int(1)]).is_err());
    }

    #[test]
    fn equals_checks_type_and_value_and_hashes_match_the_wrapper() {
        for (owner, value, hash, text) in [
            (INTEGER, Host(BoxedInt(-1)), -1, "-1"),
            (LONG, Host(BoxedLong(-1)), 0, "-1"),
            (LONG, Host(BoxedLong(i64::MIN)), i32::MIN, "-9223372036854775808"),
            (LONG, Host(BoxedLong(0x0000_0002_0000_0003)), 1, "8589934595"),
            (BOOLEAN, Host(BoxedBool(true)), 1231, "true"),
            (BOOLEAN, Host(BoxedBool(false)), 1237, "false"),
        ] {
            let equals = |other| call(owner, "equals", "(Ljava/lang/Object;)Z", &value, &[other]);
            assert_eq!(equals(value.clone()), Ok(Int(1)));
            assert_eq!(equals(Null), Ok(Int(0)));
            assert_eq!(equals(Host(BoxedInt(0))), Ok(Int(0)));
            assert_eq!(call(owner, "hashCode", "()I", &value, &[]), Ok(Int(hash)));
            assert_eq!(call(owner, "toString", "()Ljava/lang/String;", &value, &[]), Value::text(text));
        }
        assert_eq!(call(INTEGER, "equals", "(Ljava/lang/Object;)Z",
            &Host(BoxedInt(-1)), &[Host(BoxedLong(-1))]), Ok(Int(0)));
    }

    #[test]
    fn only_numeric_wrappers_in_this_subset_are_constant_descriptors() {
        for value in [BoxedInt(1), BoxedLong(1), BoxedBool(true)] {
            assert!(instance(&value, "java/lang/constant/Constable"));
            assert_eq!(instance(&value, "java/lang/constant/ConstantDesc"), !matches!(value, BoxedBool(_)));
        }
        assert!(!instance(&Handle::Server, "java/lang/constant/ConstantDesc"));
    }

    #[test]
    fn boolean_is_not_a_number_and_foreign_handles_are_rejected() {
        for x in [0, 1] {
            let b = call(BOOLEAN, "valueOf", "(Z)Ljava/lang/Boolean;", &Null, &[Int(x)]).unwrap();
            assert_eq!(call(BOOLEAN, "booleanValue", "()Z", &b, &[]), Ok(Int(x)));
            assert!(call(NUMBER, "intValue", "()I", &b, &[]).is_err());
        }
        for v in [Null, Int(0), Host(Handle::Server), Value::Ref(0)] {
            assert!(call(NUMBER, "longValue", "()J", &v, &[]).is_err());
        }
        assert!(!instance(&BoxedBool(false), NUMBER));
        assert!(!instance(&BoxedInt(1), BOOLEAN));
        assert!(!instance(&Handle::Server, INTEGER));
        assert!(!resolve(&key(NUMBER, "hashCode", "()I"), Mode::Virtual));
        assert!(!resolve(&key(BOOLEAN, "intValue", "()I"), Mode::Virtual));
        assert!(!resolve(&key(INTEGER, "valueOf", "(J)Ljava/lang/Integer;"), Mode::Static));
    }
}
