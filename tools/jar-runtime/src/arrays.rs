//! Одномерные массивы. JVMS §6.5 (newarray, anewarray, baload/bastore).
//! Слоты примитивов хранят уже суженное значение. В ссылочных массивах
//! тип компонента сохраняется при приведении к типу родителя.
use crate::Result;
use crate::runtime::{Object, Value};

pub(crate) const MAX_LENGTH: usize = 256;
pub(crate) const WRONG_COMPONENT: &str = "неверный тип элемента массива";
pub(crate) const OUT_OF_BOUNDS: &str = "индекс за пределами массива";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Primitive { Boolean, Byte, Char, Short, Int, Long }

impl Primitive {
    pub fn from_atype(atype: u8) -> Result<Self> {
        Ok(match atype {
            4 => Self::Boolean, 5 => Self::Char, 8 => Self::Byte, 9 => Self::Short,
            10 => Self::Int, 11 => Self::Long,
            6 | 7 => return Err("массивы float и double не поддерживаются".into()),
            _ => return Err(format!("неверный тип newarray {atype}")),
        })
    }

    pub fn descriptor(self) -> &'static str {
        match self {
            Self::Boolean => "[Z", Self::Byte => "[B", Self::Char => "[C",
            Self::Short => "[S", Self::Int => "[I", Self::Long => "[J",
        }
    }

    pub fn width(self) -> usize { if self == Self::Long { 2 } else { 1 } }

    pub fn narrow(self, value: &Value) -> Result<i64> {
        Ok(match self {
            Self::Boolean => i64::from(value.int()? & 1),
            Self::Byte => i64::from(value.int()? as i8),
            Self::Char => i64::from(value.int()? as u16),
            Self::Short => i64::from(value.int()? as i16),
            Self::Int => i64::from(value.int()?),
            Self::Long => value.long()?,
        })
    }
}

/// У массива ссылок в имени класса записан дескриптор элемента.
pub(crate) fn component(ty: &str) -> Option<&str> {
    ty.strip_prefix("[L")?.strip_suffix(';')
}

impl Object {
    pub fn array_len(&self) -> Result<usize> {
        match self {
            Self::PrimitiveArray(a) => Ok(a.data.len()),
            Self::Array(a) | Self::StringArray(a) | Self::GuestArray { items: a, .. } => Ok(a.len()),
            _ => Err("ожидается массив".into()),
        }
    }
}

#[derive(Clone)]
pub(crate) struct PrimitiveArray {
    pub kind: Primitive,
    pub data: Box<[i64]>,
}

impl PrimitiveArray {
    pub fn new(kind: Primitive, len: usize) -> Result<Self> {
        if len > MAX_LENGTH { return Err("неверный размер массива".into()); }
        Ok(Self { kind, data: vec![0; len].into_boxed_slice() })
    }

    pub fn instance(&self, ty: &str) -> bool {
        ty == self.kind.descriptor() || matches!(ty, "java/lang/Object"|"java/lang/Cloneable"|"java/io/Serializable")
    }

    // Две инструкции для byte также работают с boolean, но это разные классы.
    pub fn access(&mut self, op: Primitive, at: usize, write: Option<Value>) -> Result<Option<Value>> {
        if op != self.kind && !(op == Primitive::Byte && self.kind == Primitive::Boolean) {
            return Err(WRONG_COMPONENT.into());
        }
        let slot = self.data.get_mut(at).ok_or(OUT_OF_BOUNDS)?;
        if let Some(value) = write {
            *slot = self.kind.narrow(&value)?;
            Ok(None)
        } else if self.kind == Primitive::Long {
            Ok(Some(Value::Long(*slot)))
        } else {
            Ok(Some(Value::Int(*slot as i32)))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{MAX_LENGTH, Primitive::*, PrimitiveArray};
    use crate::runtime::Value;

    #[test]
    fn integer_array_round_trips_apply_jvm_narrowing() {
        for (kind, input, result) in [
            (Boolean, -3, 1), (Boolean, 2, 0), (Byte, 255, -1), (Byte, -129, 127),
            (Char, -1, 65535), (Char, 0x10000, 0), (Short, 0x8000, -32768),
            (Int, i32::MIN, i32::MIN),
        ] {
            let op = if kind == Boolean { Byte } else { kind };
            let mut array = PrimitiveArray::new(kind, 1).unwrap();
            assert_eq!(array.access(op, 0, None), Ok(Some(Value::Int(0))));
            assert_eq!(array.access(op, 0, Some(Value::Int(input))), Ok(None));
            for wrong in [Value::Null, Value::Ref(0), Value::Long(1)] {
                assert!(array.access(op, 0, Some(wrong)).is_err());
            }
            assert!(array.access(Long, 0, Some(Value::Long(0))).is_err());
            assert!(array.access(op, usize::MAX, None).is_err());
            assert!(array.access(op, 1, Some(Value::Int(0))).is_err());
            assert_eq!(array.access(op, 0, None), Ok(Some(Value::Int(result))));
            assert!(array.instance(kind.descriptor()));
            assert!(!array.instance("[J"));
            assert!(!array.instance("[Ljava/lang/Object;"));
            assert!(array.instance("java/lang/Cloneable"));
        }
    }

    #[test]
    fn long_arrays_require_two_slot_values_and_a_bounded_length() {
        assert!(PrimitiveArray::new(Long, MAX_LENGTH + 1).is_err());
        let mut a = PrimitiveArray::new(Long, MAX_LENGTH).unwrap();
        let last = MAX_LENGTH - 1;
        assert_eq!(a.access(Long, last, None), Ok(Some(Value::Long(0))));
        assert_eq!(a.access(Long, last, Some(Value::Long(i64::MAX))), Ok(None));
        assert!(a.access(Long, last, Some(Value::Int(123))).is_err());
        assert!(a.access(Int, last, None).is_err());
        assert_eq!(a.access(Long, last, None), Ok(Some(Value::Long(i64::MAX))));
        assert!(PrimitiveArray::new(Int, 0).unwrap().access(Int, 0, None).is_err());
    }
}
