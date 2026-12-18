//! Java 16–25. Для записи из внешней библиотеки читаем компоненты и
//! проверяем их связь с полями и методами. Тела по-прежнему переводятся
//! при обращении. Правила атрибута и канонического конструктора
//! https://docs.oracle.com/javase/specs/jvms/se25/html/jvms-4.html#jvms-4.7.30
//! https://docs.oracle.com/javase/specs/jls/se25/html/jls-8.html#jls-8.10

use super::{BTreeMap, BTreeSet, Deferred, FINAL, Member, Method, Op, PRIVATE, PUBLIC,
    Pool, Reader, Result, STATIC, Text, Type, field_descriptor, member_name};
use crate::translate::Mode;

pub(crate) const PARENT: &str = "java/lang/Record";

/// Порядок параметров задаёт Record, а не таблица полей.
/// Дополнительные поля допустимы только у класса, не у экземпляра.
pub(super) fn validate(data: &[u8], pool: &Pool, owner: &Text, public: bool,
    fields: &BTreeMap<Member, u16>, methods: &BTreeMap<Member, Deferred>) -> Result<Text> {
    let mut r = Reader::new(data);
    let count = usize::from(r.u16()?);
    if count > 128 || fields.values().filter(|flags| **flags & STATIC == 0).count() != count {
        return Err(format!("число компонентов Record не совпадает с полями {owner}"));
    }
    let mut names = BTreeSet::new();
    let mut signature = String::from("(");
    for _ in 0..count {
        let name = pool.symbol(r.u16()?)?;
        let desc = pool.symbol(r.u16()?)?;
        member_name(&name, true)?;
        field_descriptor(&desc)?;
        pool.attributes(&mut r)?;
        if !names.insert(name.clone()) || matches!(name.as_ref(), "<init>" | "<clinit>" |
            "clone" | "finalize" | "getClass" | "hashCode" | "notify" | "notifyAll" | "toString" | "wait") {
            return Err(format!("неверное или повторное имя компонента Record {owner}.{name}"));
        }
        let field = Member { owner: owner.clone(), name, desc };
        if fields.get(&field) != Some(&(PRIVATE | FINAL)) {
            return Err(format!("для компонента Record требуется поле private final {field}"));
        }
        let getter = Member { desc: format!("(){}", field.desc).into(), ..field.clone() };
        if !methods.get(&getter).is_some_and(|m| m.info.flags & (PUBLIC | STATIC) == PUBLIC) {
            return Err(format!("нет открытого метода чтения компонента Record {getter}"));
        }
        signature.push_str(&field.desc);
        if signature.len() > 510 { return Err("слишком длинная сигнатура Record".into()); }
    }
    r.done()?;
    signature.push_str(")V");
    let key = Member { owner: owner.clone(), name: "<init>".into(), desc: signature.into() };
    if !methods.get(&key).is_some_and(|m| !public || m.info.flags & PUBLIC != 0) {
        return Err(format!("нет доступного канонического конструктора Record {key}"));
    }
    Ok(key.desc)
}

/// В каноническом конструкторе javac сначала вызывает Record() на this.
/// У родителя нет полей. Снимаем this со стека только в этом месте.
/// Произвольный вызов Record() через общий API по-прежнему невозможен.
pub(super) fn constructor(method: &mut Method, canonical: &str) -> Result<()> {
    let ops = &mut method.ops;
    if method.key.desc.as_ref() != canonical {
        // JLS §8.10.4. Перегрузка передаёт этот же объект каноническому
        // конструктору. Принимаем прямой this(...), без других выходов.
        if let [Op::Load(0,Type::Ref), args @ .., Op::Call(call), Op::Return(Type::Void)] = ops.as_slice()
            && call.mode == Mode::Special && call.member.owner == method.key.owner
            && call.member.name.as_ref() == "<init>" && call.member.desc.as_ref() == canonical
            && args.iter().all(|op| match op {
                Op::Load(index,_) => *index != 0,
                Op::Null | Op::Const(_) | Op::Field { write:false, static_:true, .. } => true,
                Op::Call(helper) => helper.mode == Mode::Static,
                _ => false,
            }) {
            let at = ops.len() - 2;
            ops[at] = Op::DelegateRecord(call.clone());
            return Ok(());
        }
        return Err(format!("неподдерживаемая перегрузка конструктора Record {}", method.key));
    }
    let valid = matches!(&ops[..],
        [Op::Load(0, Type::Ref), Op::Call(call), ..] if call.mode == Mode::Special
            && call.member.owner.as_ref() == PARENT && call.member.name.as_ref() == "<init>"
            && call.member.desc.as_ref() == "()V");
    if !valid || ops.iter().skip(2).any(|op| match op {
        Op::Call(call) if call.member.name.as_ref() == "<init>" =>
            matches!(call.member.owner.as_ref(), PARENT | "java/lang/Object"),
        Op::Branch(_, dest) => *dest < 2,
        Op::Switch(items, dest) => *dest < 2 || items.iter().any(|(_, target)| *target < 2),
        _ => false,
    }) {
        return Err(format!("неподдерживаемая форма конструктора Record {}", method.key));
    }
    ops[1] = Op::Drop;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::class::{LibraryClass, parse};

    // Собственный минимальный Record с компонентом int и методом чтения.
    // Атрибут, флаги, конструктор и дескриптор можно менять независимо.
    const COMPONENT: &[u8] = &[0,1, 0,7, 0,8, 0,0];
    const INIT: &[u8] = &[0x2a, 0xb7,0,15, 0x2a,0x1b,0xb5,0,17, 0xb1];

    struct Sample<'a> {
        major: u8,
        flags: u16,
        parent: &'a str,
        field: u16,
        read: u16,
        signature: &'a str,
        init: &'a [u8],
        attributes: Vec<&'a [u8]>,
    }

    impl Default for Sample<'_> {
        fn default() -> Self {
            Self { major: 60, flags: PUBLIC | FINAL | 0x20, parent: PARENT, field: PRIVATE | FINAL,
                read: PUBLIC, signature: "(I)V", init: INIT, attributes: vec![COMPONENT] }
        }
    }

    impl Sample<'_> {
        fn bytes(&self) -> Vec<u8> {
            let mut out = vec![0xca,0xfe,0xba,0xbe,0,0,0,self.major,0,18];
            for v in ["probe/Mark", self.parent, "Code", "Record", "<init>", "()V", "n",
                      "I", "()I", self.signature, "J"] {
                out.push(1);
                out.extend((v.len() as u16).to_be_bytes());
                out.extend(v.as_bytes());
            }
            // Классы 12 и 13, ссылки на Record() и n под номерами 15 и 17.
            out.extend([7,0,1, 7,0,2, 12,0,5,0,6, 10,0,13,0,14, 12,0,7,0,8, 9,0,12,0,16]);
            out.extend(self.flags.to_be_bytes());
            out.extend([0,12, 0,13, 0,0, 0,1]);
            out.extend(self.field.to_be_bytes());
            out.extend([0,7, 0,8, 0,0, 0,2]);
            for (flags, name, desc, body) in [
                (PUBLIC, 5, 10, self.init), (self.read, 7, 9, &[0x2a,0xb4,0,17,0xac][..]),
            ] {
                out.extend(flags.to_be_bytes());
                out.extend([0,name, 0,desc, 0,1, 0,3]);
                out.extend((12 + body.len() as u32).to_be_bytes());
                out.extend([0,2, 0,3]);
                out.extend((body.len() as u32).to_be_bytes());
                out.extend(body);
                out.extend([0,0, 0,0]);
            }
            out.extend((self.attributes.len() as u16).to_be_bytes());
            for data in &self.attributes {
                out.extend([0,4]);
                out.extend((data.len() as u32).to_be_bytes());
                out.extend_from_slice(data);
            }
            out
        }

        fn constructor(&self) -> Result<Method> {
            let (class, index) = LibraryClass::parse(&self.bytes())?;
            let key = Member { owner: class.name, name: "<init>".into(), desc: self.signature.into() };
            index.translate(&key, &mut 32)
        }
    }

    #[test]
    fn only_a_complete_java_16_or_newer_library_record_is_accepted() {
        for major in [60, 61, 65, 69] {
            let record = Sample { major, ..Sample::default() };
            let init = record.constructor().unwrap();
            assert!(matches!(init.ops[1], Op::Drop));
            assert!(parse(&record.bytes(), &mut 128).is_err());
        }
        for bad in [
            Sample { major: 59, ..Sample::default() },
            Sample { flags: PUBLIC | 0x20, ..Sample::default() },
            Sample { parent: "java/lang/Object", ..Sample::default() },
            Sample { attributes: vec![], ..Sample::default() },
            Sample { attributes: vec![COMPONENT, COMPONENT], ..Sample::default() },
            Sample { attributes: vec![&COMPONENT[..7]], ..Sample::default() },
            Sample { attributes: vec![&[0,0]], ..Sample::default() },
            Sample { attributes: vec![&[0,1,0,7,0,11,0,0]], ..Sample::default() },
            Sample { field: PUBLIC | FINAL, ..Sample::default() },
            Sample { field: PRIVATE, ..Sample::default() },
            Sample { field: PRIVATE | FINAL | STATIC, ..Sample::default() },
            Sample { read: PRIVATE, ..Sample::default() },
            Sample { read: PUBLIC | STATIC, ..Sample::default() },
            Sample { signature: "(J)V", ..Sample::default() },
        ] {
            assert!(LibraryClass::parse(&bad.bytes()).is_err());
        }
    }

    #[test]
    fn record_delegation_requires_one_direct_call_on_the_original_receiver() {
        let mut method = Sample::default().constructor().unwrap();
        let target = crate::translate::Call::new(method.key.clone(), Mode::Special).unwrap();
        method.key.desc = "()V".into();
        let arg = || Op::Const(crate::class::Literal::Integer(3));
        let this = || Op::Load(0,Type::Ref);
        let delegate = || Op::Call(Box::new(target.clone()));
        let ret = || Op::Return(Type::Void);
        method.ops = vec![this(), arg(), delegate(), ret()];
        constructor(&mut method,"(I)V").unwrap();
        assert!(matches!(method.ops[2],Op::DelegateRecord(_)));
        for ops in [
            vec![Op::Load(1,Type::Ref), arg(), delegate(), ret()],
            vec![this(), this(), delegate(), ret()],
            vec![this(), arg(), delegate(), arg(), Op::Drop, ret()],
            vec![this(), arg(), delegate(), this(), arg(), delegate(), ret()],
            vec![ret()],
        ] {
            method.ops = ops;
            assert!(constructor(&mut method,"(I)V").is_err());
        }
        let mut wrong = target;
        wrong.member.owner = "other/Mark".into();
        method.ops = vec![this(), arg(), Op::Call(Box::new(wrong)), ret()];
        assert!(constructor(&mut method,"(I)V").is_err());
    }

    #[test]
    fn record_super_call_is_limited_to_the_constructor_prefix() {
        for init in [
            &[0xb1][..],
            &[0x01,0xb7,0,15,0xb1],
            &[0x2a,0xb7,0,15,0xa7,0xff,0xfc],
            &[0x2a,0xb7,0,15,0x2a,0xb7,0,15,0xb1],
        ] {
            let error = Sample { init, ..Sample::default() }.constructor().err().unwrap();
            assert!(error.contains("форма конструктора Record"), "{error}");
        }
    }
}
