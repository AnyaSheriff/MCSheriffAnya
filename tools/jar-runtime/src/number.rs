//! Операции над числами по JVMS 25 §2.8, §2.11.4, §6.5.
//! https://docs.oracle.com/javase/specs/jvms/se25/html/jvms-2.html#jvms-2.8
//! В куче и на стеке храним биты, в том числе знак нуля. Сравнение
//! выполняется над значениями. Для NaN результат задаёт сама инструкция.
use crate::Result;
use crate::class::Type;
use crate::runtime::Value;

#[derive(Clone, Copy, Debug)]
pub(crate) enum Arithmetic { Add, Sub, Mul, Div, Rem }

#[derive(Clone, Copy, Debug)]
pub(crate) enum Operation {
    Convert(Type,Type),
    Binary(Type,Arithmetic),
    Negate(Type),
    Compare(Type,i32),
}

impl Operation {
    pub fn decode(code: u8) -> Result<Self> {
        use Arithmetic::*;
        use Type::{Double as D, Float as F, Int as I, Long as J};
        Ok(match code {
            0x62 => Self::Binary(F,Add), 0x63 => Self::Binary(D,Add),
            0x66 => Self::Binary(F,Sub), 0x67 => Self::Binary(D,Sub),
            0x6a => Self::Binary(F,Mul), 0x6b => Self::Binary(D,Mul),
            0x6e => Self::Binary(F,Div), 0x6f => Self::Binary(D,Div),
            0x72 => Self::Binary(F,Rem), 0x73 => Self::Binary(D,Rem),
            0x76 => Self::Negate(F), 0x77 => Self::Negate(D),
            0x85 => Self::Convert(I,J), 0x86 => Self::Convert(I,F), 0x87 => Self::Convert(I,D),
            0x88 => Self::Convert(J,I), 0x89 => Self::Convert(J,F), 0x8a => Self::Convert(J,D),
            0x8b => Self::Convert(F,I), 0x8c => Self::Convert(F,J), 0x8d => Self::Convert(F,D),
            0x8e => Self::Convert(D,I), 0x8f => Self::Convert(D,J), 0x90 => Self::Convert(D,F),
            0x95 => Self::Compare(F,-1), 0x96 => Self::Compare(F,1),
            0x97 => Self::Compare(D,-1), 0x98 => Self::Compare(D,1),
            _ => return Err(format!("неизвестная числовая операция 0x{code:02x}")),
        })
    }

    pub fn slots(self) -> (usize,usize) {
        match self {
            Self::Convert(from,to) => (from.width(), to.width()),
            Self::Binary(ty,_) => (2 * ty.width(), ty.width()),
            Self::Negate(ty) => (ty.width(),ty.width()),
            Self::Compare(ty,_) => (2 * ty.width(),1),
        }
    }

    pub fn apply(self, stack: &mut Vec<Value>) -> Result<()> {
        let mut take = || stack.pop().ok_or("пустой стек числовой операции");
        let b = take()?;
        let out = match self {
            Self::Convert(from,to) => {
                b.check(from)?;
                convert(b,to)?
            }
            Self::Negate(ty) => match (ty,b) {
                (Type::Float,Value::Float(bits)) => Value::Float(bits ^ (1 << 31)),
                (Type::Double,Value::Double(bits)) => Value::Double(bits ^ (1 << 63)),
                _ => return Err("неверный тип при смене знака".into()),
            },
            Self::Compare(ty,nan) => {
                let a = take()?;
                let order = match (ty,a,b) {
                    (Type::Float,Value::Float(x),Value::Float(y)) =>
                        f32::from_bits(x).partial_cmp(&f32::from_bits(y)),
                    (Type::Double,Value::Double(x),Value::Double(y)) =>
                        f64::from_bits(x).partial_cmp(&f64::from_bits(y)),
                    _ => return Err("неверный тип при сравнении чисел".into()),
                };
                Value::Int(order.map_or(nan, |o| o as i32))
            }
            Self::Binary(ty,op) => match (ty,take()?,b) {
                // Не расширяем f32 до f64. Каждый шаг округляется отдельно.
                (Type::Float,Value::Float(x),Value::Float(y)) =>
                    Value::Float(calculate(op,f32::from_bits(x),f32::from_bits(y)).to_bits()),
                (Type::Double,Value::Double(x),Value::Double(y)) =>
                    Value::Double(calculate(op,f64::from_bits(x),f64::from_bits(y)).to_bits()),
                _ => return Err("неверный тип вещественной операции".into()),
            },
        };
        stack.push(out);
        Ok(())
    }
}

fn calculate<T>(op: Arithmetic, a: T, b: T) -> T
where T: std::ops::Add<Output=T> + std::ops::Sub<Output=T> + std::ops::Mul<Output=T>
    + std::ops::Div<Output=T> + std::ops::Rem<Output=T>
{
    use Arithmetic::*;
    match op { Add => a+b, Sub => a-b, Mul => a*b, Div => a/b, Rem => a%b }
}

// Приведение к целому отбрасывает дробную часть, для NaN даёт 0,
// при выходе за диапазон берёт ближайшую границу (JVMS §6.5, d2i/f2l).
fn convert(value: Value, to: Type) -> Result<Value> {
    use Value::*;
    Ok(match (value,to) {
        (Int(x),Type::Long) => Long(i64::from(x)),
        (Int(x),Type::Float) => Float((x as f32).to_bits()),
        (Int(x),Type::Double) => Double(f64::from(x).to_bits()),
        (Long(x),Type::Int) => Int(x as i32),
        (Long(x),Type::Float) => Float((x as f32).to_bits()),
        (Long(x),Type::Double) => Double((x as f64).to_bits()),
        (Float(x),Type::Int) => Int(f32::from_bits(x) as i32),
        (Float(x),Type::Long) => Long(f32::from_bits(x) as i64),
        (Float(x),Type::Double) => Double(f64::from(f32::from_bits(x)).to_bits()),
        (Double(x),Type::Int) => Int(f64::from_bits(x) as i32),
        (Double(x),Type::Long) => Long(f64::from_bits(x) as i64),
        (Double(x),Type::Float) => Float((f64::from_bits(x) as f32).to_bits()),
        _ => return Err("неверное преобразование числа".into()),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use Value::{Int, Long, Float, Double};

    #[test]
    fn compare_nan_obeys_the_specific_instruction_and_equal_zeros() {
        for (code,v,z,neg_z,nan) in [
            (0x95, Float(f32::NAN.to_bits()), Float(0), Float(1<<31), -1),
            (0x96, Float(f32::NAN.to_bits()), Float(0), Float(1<<31), 1),
            (0x97, Double(f64::NAN.to_bits()), Double(0), Double(1<<63), -1),
            (0x98, Double(f64::NAN.to_bits()), Double(0), Double(1<<63), 1),
        ] {
            let op = Operation::decode(code).unwrap();
            for (a,b,want) in [(v.clone(),z.clone(),nan), (z.clone(),v,nan), (z,neg_z,0)] {
                let mut stack = vec![a,b];
                op.apply(&mut stack).unwrap();
                assert_eq!(stack, [Int(want)]);
            }
        }
    }

    #[test]
    fn narrowing_is_saturating_and_checks_the_actual_operand_type() {
        for (code,v,expected) in [
            (0x8b, Float(f32::NEG_INFINITY.to_bits()), Int(i32::MIN)),
            (0x8c, Float(f32::NAN.to_bits()), Long(0)),
            (0x8e, Double((-123.75f64).to_bits()), Int(-123)),
            (0x8f, Double(f64::INFINITY.to_bits()), Long(i64::MAX)),
            (0x90, Double((-0.0f64).to_bits()), Float(1<<31)),
        ] {
            let op = Operation::decode(code).unwrap();
            let mut stack = vec![Int(17), v];
            op.apply(&mut stack).unwrap();
            assert_eq!(stack, [Int(17),expected]);
            assert!(op.apply(&mut vec![Int(0)]).is_err());
        }
        let add = Operation::decode(0x63).unwrap();
        assert_eq!(add.slots(), (4,2));
        for mut bad in [vec![], vec![Double(0)], vec![Double(0), Long(0)], vec![Int(0), Float(0)]] {
            assert!(add.apply(&mut bad).is_err());
        }
    }
}
