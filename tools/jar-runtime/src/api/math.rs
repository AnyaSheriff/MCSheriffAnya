//! Целочисленные перегрузки java.lang.Math из Java SE 25 (contracts/java.json).
use crate::Result;
use crate::class::Member;
use crate::runtime::Value;
use crate::translate::Mode;

const MATH: &str = "java/lang/Math";

pub(super) fn resolve(k: &Member, mode: Mode) -> bool {
    mode == Mode::Static && k.owner.as_ref() == MATH && matches!((k.name.as_ref(), k.desc.as_ref()),
        ("abs" | "absExact" | "incrementExact" | "decrementExact" | "negateExact", "(I)I" | "(J)J") |
        ("min" | "max" | "addExact" | "subtractExact" | "divideExact" |
            "floorDivExact" | "ceilDivExact", "(II)I" | "(JJ)J") |
        ("multiplyExact" | "floorDiv" | "ceilDiv", "(II)I" | "(JJ)J" | "(JI)J") |
        ("floorMod" | "ceilMod", "(II)I" | "(JJ)J" | "(JI)I") |
        ("clamp", "(JII)I" | "(JJJ)J") |
        ("toIntExact", "(J)I") |
        ("multiplyFull", "(II)J") |
        ("multiplyHigh" | "unsignedMultiplyHigh", "(JJ)J")
    )
}

// У частного, округлённого к нулю, остаток имеет знак делимого.
// При сдвиге частного на единицу сохраняем x = q * y + r.
fn division(name: &str, x: i128, y: i128) -> Result<i128> {
    if y == 0 { return Err("деление на ноль в Math".into()); }
    let q = x / y;
    let r = x % y;
    let same_sign = (x < 0) == (y < 0);
    let down = r != 0 && !same_sign;
    let up = r != 0 && same_sign;
    Ok(match name {
        "divideExact" => q,
        "floorDiv" | "floorDivExact" => q - i128::from(down),
        "ceilDiv" | "ceilDivExact" => q + i128::from(up),
        "floorMod" => if down { r + y } else { r },
        "ceilMod" => if up { r - y } else { r },
        _ => return Err("неизвестная операция деления Math".into()),
    })
}

pub(super) fn apply(k: &Member, args: &[Value]) -> Result<Value> {
    use Value::{Int, Long};
    // В i128 помещаются и произведение двух long, и MIN_VALUE / -1.
    // Сужаем только готовый результат согласно сигнатуре метода.
    let (x, y, z): (i128, i128, i128) = match (k.desc.as_ref(), args) {
        ("(I)I", [Int(x)]) => ((*x).into(), 0, 0),
        ("(J)J" | "(J)I", [Long(x)]) => ((*x).into(), 0, 0),
        ("(II)I" | "(II)J", [Int(x), Int(y)]) => ((*x).into(), (*y).into(), 0),
        ("(JI)J" | "(JI)I", [Long(x), Int(y)]) => ((*x).into(), (*y).into(), 0),
        ("(JJ)J", [Long(x), Long(y)]) => ((*x).into(), (*y).into(), 0),
        ("(JII)I", [Long(x), Int(y), Int(z)]) => ((*x).into(), (*y).into(), (*z).into()),
        ("(JJJ)J", [Long(x), Long(y), Long(z)]) => ((*x).into(), (*y).into(), (*z).into()),
        _ => return Err("неверные аргументы Math".into()),
    };
    let name = k.name.as_ref();
    let result = match name {
        "abs" | "absExact" => x.abs(),
        "min" => x.min(y),
        "max" => x.max(y),
        "clamp" if y > z => return Err("нижняя граница Math.clamp больше верхней".into()),
        "clamp" => x.clamp(y, z),
        "addExact" => x + y,
        "subtractExact" => x - y,
        "incrementExact" => x + 1,
        "decrementExact" => x - 1,
        "negateExact" => -x,
        "toIntExact" => x,
        "multiplyExact" | "multiplyFull" => x * y,
        "multiplyHigh" => (x * y) >> 64,
        "unsignedMultiplyHigh" => ((u128::from(x as u64) * u128::from(y as u64)) >> 64) as i128,
        "divideExact" | "floorDiv" | "ceilDiv" | "floorDivExact" | "ceilDivExact" |
        "floorMod" | "ceilMod" => division(name, x, y)?,
        _ => return Err("неизвестная операция Math".into()),
    };
    let overflow = |_| format!("переполнение Math.{name}");
    match (k.desc.ends_with('I'), name.ends_with("Exact")) {
        (true, true) => i32::try_from(result).map(Int).map_err(overflow),
        (false, true) => i64::try_from(result).map(Long).map_err(overflow),
        (true, false) => Ok(Int(result as i32)),
        (false, false) => Ok(Long(result as i64)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::class::{Signature, Type};
    use Value::{Int, Long};

    fn key(name: &str, desc: &str) -> Member {
        Member { owner: MATH.into(), name: name.into(), desc: desc.into() }
    }

    fn call(name: &str, desc: &str, args: &[Value]) -> Result<Value> {
        let k = key(name, desc);
        assert!(resolve(&k, Mode::Static), "{k}");
        apply(&k, args)
    }

    #[test]
    fn only_declared_integer_overloads_bind_with_their_result_width() {
        let data: serde_json::Value = serde_json::from_str(include_str!("../../contracts/java.json")).unwrap();
        let rows = data["methods"].as_array().unwrap();
        assert!(rows.iter().any(|r| r["owner"] == MATH));
        for row in rows.iter().filter(|r| r["owner"] == MATH) {
            let k = key(row["name"].as_str().unwrap(), row["descriptor"].as_str().unwrap());
            assert!(matches!(crate::api::resolve(&k, false, Mode::Static), Some(crate::api::Builtin::Math)), "{k}");
            assert!(crate::api::resolve(&k, true, Mode::Static).is_none());
            assert!(!resolve(&k, Mode::Special) && !resolve(&k, Mode::Virtual));
            let sig = Signature::parse(&k.desc).unwrap();
            let args: Vec<_> = sig.args.iter().map(|arg| match arg {
                Type::Int => Int(2),
                Type::Long => Long(2),
                _ => panic!("{k}"),
            }).collect();
            apply(&k, &args).unwrap().check(sig.result).unwrap();
        }
        for (name, desc) in [
            ("abs", "(D)D"), ("max", "(FF)F"), ("clamp", "(III)I"),
            ("ceilDiv", "(JI)I"), ("floorMod", "(JI)J"), ("floorDivExact", "(JI)J"),
        ] {
            assert!(crate::api::resolve(&key(name, desc), false, Mode::Static).is_none());
        }
        assert!(call("floorMod", "(JI)I", &[Long(3), Long(2)]).is_err());
    }

    #[test]
    fn quotients_and_remainders_round_together_for_every_sign_pair() {
        for (x, y, down, floor_rem, up, ceil_rem) in [
            (7, 3, 2, 1, 3, -2), (-7, 3, -3, 2, -2, -1),
            (7, -3, -3, -2, -2, 1), (-7, -3, 2, -1, 3, 2),
            (6, -3, -2, 0, -2, 0), (0, 3, 0, 0, 0, 0),
        ] {
            let args = [Int(x), Int(y)];
            assert_eq!(call("divideExact", "(II)I", &args), Ok(Int(x / y)));
            for name in ["floorDiv", "floorDivExact"] {
                assert_eq!(call(name, "(II)I", &args), Ok(Int(down)));
            }
            for name in ["ceilDiv", "ceilDivExact"] {
                assert_eq!(call(name, "(II)I", &args), Ok(Int(up)));
            }
            assert_eq!(call("floorMod", "(II)I", &args), Ok(Int(floor_rem)));
            assert_eq!(call("ceilMod", "(II)I", &args), Ok(Int(ceil_rem)));
        }
        assert_eq!(call("floorMod", "(JI)I", &[Long(1), Int(i32::MIN)]), Ok(Int(-i32::MAX)));
        assert_eq!(call("ceilMod", "(JI)I", &[Long(-1), Int(i32::MIN)]), Ok(Int(i32::MAX)));
        assert_eq!(call("floorDiv", "(JI)J", &[Long(i64::MAX), Int(-2)]), Ok(Long(-(1 << 62))));
        assert_eq!(call("ceilDiv", "(JI)J", &[Long(i64::MAX), Int(2)]), Ok(Long(1 << 62)));
    }

    #[test]
    fn division_by_zero_and_exact_overflows_are_controlled_errors() {
        for name in ["floorDiv", "ceilDiv", "floorMod", "ceilMod", "divideExact", "floorDivExact", "ceilDivExact"] {
            assert!(call(name, "(II)I", &[Int(1), Int(0)]).is_err());
            assert!(call(name, "(JJ)J", &[Long(1), Long(0)]).is_err());
            let i = call(name, "(II)I", &[Int(i32::MIN), Int(-1)]);
            let j = call(name, "(JJ)J", &[Long(i64::MIN), Long(-1)]);
            if name.ends_with("Exact") {
                assert!(i.is_err() && j.is_err());
            } else if name.ends_with("Mod") {
                assert_eq!(i, Ok(Int(0)));
                assert_eq!(j, Ok(Long(0)));
                assert_eq!(call(name, "(JI)I", &[Long(i64::MIN), Int(-1)]), Ok(Int(0)));
            } else {
                assert_eq!(i, Ok(Int(i32::MIN)));
                assert_eq!(j, Ok(Long(i64::MIN)));
                assert_eq!(call(name, "(JI)J", &[Long(i64::MIN), Int(-1)]), Ok(Long(i64::MIN)));
            }
        }
        assert_eq!(call("abs", "(I)I", &[Int(i32::MIN)]), Ok(Int(i32::MIN)));
        assert_eq!(call("abs", "(J)J", &[Long(i64::MIN)]), Ok(Long(i64::MIN)));
        for name in ["absExact", "decrementExact", "negateExact"] {
            assert!(call(name, "(I)I", &[Int(i32::MIN)]).is_err());
            assert!(call(name, "(J)J", &[Long(i64::MIN)]).is_err());
        }
        assert!(call("incrementExact", "(I)I", &[Int(i32::MAX)]).is_err());
        assert!(call("addExact", "(JJ)J", &[Long(i64::MAX), Long(1)]).is_err());
        assert!(call("subtractExact", "(II)I", &[Int(i32::MIN), Int(1)]).is_err());
        assert!(call("toIntExact", "(J)I", &[Long(1 << 31)]).is_err());
    }

    #[test]
    fn clamp_compares_before_narrowing_and_accepts_equal_bounds() {
        assert_eq!(call("clamp", "(JII)I", &[Long(i64::MAX), Int(-5), Int(4)]), Ok(Int(4)));
        assert_eq!(call("clamp", "(JII)I", &[Long(i64::MIN), Int(-5), Int(4)]), Ok(Int(-5)));
        assert_eq!(call("clamp", "(JJJ)J", &[Long(7), Long(3), Long(3)]), Ok(Long(3)));
        assert!(call("clamp", "(JJJ)J", &[Long(1), Long(3), Long(2)]).is_err());
    }

    #[test]
    fn products_keep_the_requested_bits_or_report_overflow() {
        assert!(call("multiplyExact", "(II)I", &[Int(i32::MIN), Int(-1)]).is_err());
        assert!(call("multiplyExact", "(JI)J", &[Long(i64::MAX), Int(2)]).is_err());
        assert!(call("multiplyExact", "(JJ)J", &[Long(i64::MIN), Long(i64::MIN)]).is_err());
        assert_eq!(call("multiplyFull", "(II)J", &[Int(i32::MIN), Int(i32::MIN)]), Ok(Long(1 << 62)));
        assert_eq!(call("multiplyHigh", "(JJ)J", &[Long(-1), Long(2)]), Ok(Long(-1)));
        assert_eq!(call("unsignedMultiplyHigh", "(JJ)J", &[Long(-1), Long(2)]), Ok(Long(1)));
        assert_eq!(call("unsignedMultiplyHigh", "(JJ)J", &[Long(-1), Long(-1)]), Ok(Long(-2)));
    }
}
