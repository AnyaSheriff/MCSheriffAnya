//! Публичные методы Java SE 25, преобразование битов и проверка конечности.
//! https://docs.oracle.com/en/java/javase/25/docs/api/java.base/java/lang/Float.html
//! https://docs.oracle.com/en/java/javase/25/docs/api/java.base/java/lang/Double.html
use crate::Result;
use crate::class::Member;
use crate::runtime::Value;
use crate::translate::Mode;

const FLOAT: &str = "java/lang/Float";
const DOUBLE: &str = "java/lang/Double";

pub(super) fn resolve(k: &Member, mode: Mode) -> bool {
    mode == Mode::Static && matches!((k.owner.as_ref(), k.name.as_ref(), k.desc.as_ref()),
        (FLOAT, "floatToIntBits", "(F)I") | (FLOAT, "intBitsToFloat", "(I)F") |
        (DOUBLE, "doubleToLongBits", "(D)J") | (DOUBLE, "longBitsToDouble", "(J)D") |
        (FLOAT, "isFinite" | "isNaN" | "isInfinite", "(F)Z") |
        (DOUBLE, "isFinite" | "isNaN" | "isInfinite", "(D)Z"))
}

pub(super) fn apply(k: &Member, args: &[Value]) -> Result<Value> {
    use Value::{Float, Double, Int, Long};
    let flag = |x: bool| Int(i32::from(x));
    Ok(match (k.owner.as_ref(),k.name.as_ref(),args) {
        (FLOAT, "intBitsToFloat", [Int(i)]) => Float(*i as u32),
        (DOUBLE, "longBitsToDouble", [Long(i)]) => Double(*i as u64),
        (FLOAT, "floatToIntBits", [Float(bits)]) =>
            Int(if f32::from_bits(*bits).is_nan() { 0x7fc0_0000 } else { *bits as i32 }),
        (DOUBLE, "doubleToLongBits", [Double(bits)]) =>
            Long(if f64::from_bits(*bits).is_nan() { 0x7ff8_0000_0000_0000 } else { *bits as i64 }),
        (FLOAT, "isFinite", [Float(bits)]) => flag(f32::from_bits(*bits).is_finite()),
        (FLOAT, "isInfinite", [Float(bits)]) => flag(f32::from_bits(*bits).is_infinite()),
        (FLOAT, "isNaN", [Float(bits)]) => flag(f32::from_bits(*bits).is_nan()),
        (DOUBLE, "isFinite", [Double(bits)]) => flag(f64::from_bits(*bits).is_finite()),
        (DOUBLE, "isInfinite", [Double(bits)]) => flag(f64::from_bits(*bits).is_infinite()),
        (DOUBLE, "isNaN", [Double(bits)]) => flag(f64::from_bits(*bits).is_nan()),
        _ => return Err(format!("неверные аргументы {k}")),
    })
}
