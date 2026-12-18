//! Значения, измеренные в изолированных вызовах 1.21.11. Результат
//! пустого стиля общий. Повторная установка того же признака возвращает
//! исходный объект, остальные изменения сохраняют другие признаки.
use std::sync::{Arc, LazyLock};
use crate::runtime::{Handle, Value};
use crate::Result;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct Style {
    gray: bool,
    italic: Option<bool>,
}

impl Style {
    pub fn empty() -> Arc<Self> {
        static EMPTY: LazyLock<Arc<Style>> = LazyLock::new(Default::default);
        EMPTY.clone()
    }

    fn update(self: &Arc<Self>, changed: Self) -> Arc<Self> {
        if **self == changed { self.clone() }
        else if changed == Self::default() { Self::empty() }
        else { Arc::new(changed) }
    }

    pub fn color(self: &Arc<Self>, value: &Value) -> Result<Arc<Self>> {
        let gray = match value {
            Value::Null => false,
            Value::Host(Handle::Gray) => true,
            _ => return Err("неподдерживаемый цвет текста".into()),
        };
        Ok(self.update(Self { gray, ..**self }))
    }

    pub fn italic(self: &Arc<Self>, value: &Value) -> Result<Arc<Self>> {
        let italic = match value {
            Value::Null => None,
            Value::Host(Handle::BoxedBool(b)) => Some(*b),
            _ => return Err("для курсива нужен Boolean или null".into()),
        };
        Ok(self.update(Self { italic, ..**self }))
    }

    pub fn display(&self) -> &'static str {
        match (self.gray, self.italic) {
            (false,None) => "{}",
            (true,None) => "{color=gray}",
            (false,Some(true)) => "{italic}",
            (false,Some(false)) => "{!italic}",
            (true,Some(true)) => "{color=gray,italic}",
            (true,Some(false)) => "{color=gray,!italic}",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::runtime::Value::{Host, Null};

    #[test]
    fn italic_is_tri_state_and_clear_preserves_color() {
        let empty = Style::empty();
        assert!(Arc::ptr_eq(&empty, &Style::empty()));
        let gray = empty.color(&Host(Handle::Gray)).unwrap();
        for (start, yes, no) in [
            (&empty, "{italic}", "{!italic}"),
            (&gray, "{color=gray,italic}", "{color=gray,!italic}"),
        ] {
            assert!(Arc::ptr_eq(start, &start.italic(&Null).unwrap()));
            for (enabled, display) in [(true, yes), (false, no)] {
                let b = Host(Handle::BoxedBool(enabled));
                let a = start.italic(&b).unwrap();
                let c = start.italic(&b).unwrap();
                assert_eq!(a.display(), display);
                assert_eq!(a,c);
                assert!(!Arc::ptr_eq(&a,&c));
                assert!(Arc::ptr_eq(&a, &a.italic(&b).unwrap()));
                let cleared = a.italic(&Null).unwrap();
                assert_eq!(&cleared,start);
                assert_eq!(Arc::ptr_eq(&cleared,start), !start.gray);
            }
        }
        assert!(empty.italic(&Value::Int(1)).is_err());
    }
}
