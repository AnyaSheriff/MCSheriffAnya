//! Однократный перевод инструкций JVMS §6. В готовом плане нет смещений
//! в байтах, произвольных bootstrap-вызовов или доступа к constant pool.
use std::collections::VecDeque;

use crate::arrays::Primitive;
use crate::class::{Literal, Member, Pool, Reader, Signature, Type, field_type};
use crate::runtime::MAX_STRING;
use crate::{Result, Text, api};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Mode { Static, Special, Virtual }

#[derive(Debug, Clone)]
pub(crate) struct Call {
    // Права проверяем по владельцу, указанному в байткоде. Тело
    // унаследованного метода может находиться в закрытом интерфейсе.
    pub member: Member,
    pub special: Option<std::sync::Arc<Member>>,
    pub mode: Mode,
    pub sig: Signature,
}

impl Call {
    pub fn new(member: Member, mode: Mode) -> Result<Self> {
        let sig = Signature::parse(&member.desc)?;
        if member.name.as_ref() == "<init>" && (mode != Mode::Special || sig.result != Type::Void) {
            return Err("недопустимый вызов конструктора".into());
        }
        Ok(Self { member, mode, sig, special: None })
    }

    pub fn target(&self) -> &Member { self.special.as_deref().unwrap_or(&self.member) }

    pub fn inputs(&self) -> usize { self.sig.args.len() + usize::from(self.mode != Mode::Static) }
}

#[derive(Debug, Clone)]
pub(crate) struct Lambda {
    pub target: Call,
    pub interface: Text,
    pub descriptor: Text,
    pub name: Text,
    pub captures: std::sync::Arc<[Type]>,
    pub params: usize,
}

#[derive(Debug)]
pub(crate) struct Concat {
    pub sig: Signature,
    pub tags: Vec<u8>,
    pub recipe: Text,
    pub constants: Vec<Text>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Test { Eq, Ne, Lt, Ge, Gt, Le }

#[derive(Debug, Clone, Copy)]
pub(crate) enum Condition { Always, Zero(Test), Ints(Test), Refs(bool), Null(bool) }

impl Condition {
    fn inputs(self) -> usize {
        match self { Self::Always => 0, Self::Zero(_) | Self::Null(_) => 1, _ => 2 }
    }
}

#[derive(Debug, Clone, Copy)]
pub(crate) enum Math { Add, Sub, Mul, Div, Rem, Shl, Shr, UnsignedShr, And, Or, Xor }

impl Math {
    pub fn is_shift(self) -> bool {
        matches!(self, Self::Shl | Self::Shr | Self::UnsignedShr)
    }
}

#[derive(Debug)]
pub(crate) enum Op {
    Null,
    Const(Literal),
    Load(usize, Type),
    Store(usize, Type),
    Increment(usize, i32),
    Duplicate { slots: usize, under: usize },
    Drop,
    DropTwo,
    Swap,
    Math(Math),
    LongMath(Math),
    Negate,
    LongNegate,
    LongCompare,
    Narrow(u8),
    Number(crate::number::Operation),
    ArrayLength,
    ArrayGet,
    ArrayPut,
    ArrayNew,
    StringArrayNew,
    GuestArrayNew(Text),
    PrimitiveNew(Primitive),
    PrimitiveAccess { kind: Primitive, store: bool },
    New(Text),
    Cast(Text),
    InstanceOf(Text),
    Field { key: Member, write: bool, static_: bool },
    Branch(Condition, usize),
    Switch(Vec<(i32, usize)>, usize),
    Call(Box<Call>),
    DelegateRecord(Box<Call>),
    Concat(Box<Concat>),
    Lambda(Box<Lambda>),
    Return(Type),
}

fn debit(budget: &mut usize, units: usize) -> Result<()> {
    *budget = budget.checked_sub(units).ok_or("слишком большой объём перевода JAR")?;
    Ok(())
}

fn concat_room(recipe: &str, args: usize, constants: usize, budget: &mut usize) -> Result<usize> {
    // Один шаблон и его список констант могут использоваться во многих местах.
    debit(budget, constants + recipe.len().div_ceil(16))?;
    if recipe.len() > 8192
        || recipe.bytes().filter(|&b| b == 1).count() != args
        || recipe.bytes().filter(|&b| b == 2).count() != constants {
        return Err("неверный шаблон конкатенации".into());
    }
    MAX_STRING.checked_sub(recipe.len() - args - constants).ok_or_else(|| "слишком длинная строка".into())
}

fn check_callback(sam: &Member, instantiated: &str, target: &str) -> Result<()> {
    // Строгое совпадение применимо к нашим событиям Fabric без параметров типа.
    // У Consumer<T> тип в сигнатуре интерфейса может быть стёрт до Object.
    if !api::fabric::is_callback(&sam.owner) { return Ok(()); }
    if !api::fabric::supports_callback(sam) || sam.desc.as_ref() != instantiated {
        return Err(format!("неверная сигнатура обработчика {sam}"));
    }
    // Для void результат ссылки на метод можно отбросить. BEFORE требует boolean.
    if sam.desc.ends_with(")Z") && !target.ends_with(")Z") {
        return Err("обработчик BEFORE должен возвращать boolean".into());
    }
    Ok(())
}

fn dynamic(p: &Pool, index: u16, budget: &mut usize) -> Result<Op> {
    let site = p.dynamic(index)?;
    // У boolean, char и int один тип в стеке, но разное представление в тексте.
    let mut tags = Vec::new();
    let sig = Signature::with_tags(&site.desc, |tag| tags.push(tag))?;
    if sig.result != Type::Ref { return Err("недопустимый результат invokedynamic".into()); }
    match (site.bootstrap.owner.as_ref(), site.bootstrap.name.as_ref()) {
        ("java/lang/invoke/StringConcatFactory", "makeConcatWithConstants") => {
            let (&recipe, extra) = site.args.split_first().ok_or("нет шаблона конкатенации")?;
            let Literal::String(recipe) = p.literal(recipe)? else { return Err("ожидается строковый шаблон".into()) };
            if !site.desc.ends_with(")Ljava/lang/String;") { return Err("конкатенация должна вернуть строку".into()); }
            if sig.args.iter().any(|t| matches!(t, Type::Float | Type::Double)) {
                return Err("нет форматирования float/double для конкатенации".into());
            }
            let mut room = concat_room(&recipe, sig.args.len(), extra.len(), budget)?;
            let mut constants = Vec::with_capacity(extra.len());
            for &i in extra {
                let Literal::String(value) = p.literal(i)? else { return Err("неподдерживаемая константа строки".into()) };
                room = room.checked_sub(value.len()).ok_or("слишком длинная строка")?;
                constants.push(value);
            }
            Ok(Op::Concat(Box::new(Concat { sig, tags, recipe, constants })))
        }
        ("java/lang/invoke/LambdaMetafactory", "metafactory") => {
            let &[sam, handle, instantiated] = site.args else { return Err("неверная лямбда".into()) };
            let descriptor = p.method_descriptor(sam)?;
            let params = Signature::parse(&descriptor)?.args.len();
            let instantiated = p.method_descriptor(instantiated)?;
            let shape = Signature::parse(&instantiated)?;
            let interface = site.desc.rsplit_once(")L").and_then(|(_, s)| s.strip_suffix(';'))
                .ok_or("ожидается интерфейс лямбды")?;
            let (tag, member) = p.handle(handle)?;
            let mode = match tag {
                5 | 9 => Mode::Virtual,
                6 => Mode::Static,
                7 => Mode::Special,
                _ => return Err(format!("неподдерживаемый тип ссылки на метод {tag}")),
            };
            let target = Call::new(member, mode)?;
            if target.inputs() != params + sig.args.len() || params != shape.args.len() {
                return Err("неверное количество параметров лямбды".into());
            }
            debit(budget, interface.len().div_ceil(16))?;
            let sam = Member { owner: interface.into(), name: site.name, desc: descriptor };
            check_callback(&sam, &instantiated, &target.member.desc)?;
            Ok(Op::Lambda(Box::new(Lambda {
                name: sam.name, interface: sam.owner, descriptor: sam.desc, target, captures: sig.args, params,
            })))
        }
        _ => Err(format!("неподдерживаемый bootstrap {}", site.bootstrap)),
    }
}

fn variable(index: usize, ty: Type, store: bool, locals: usize) -> Result<Op> {
    if index + ty.width() > locals { return Err("индекс за пределами кадра".into()); }
    Ok(if store { Op::Store(index, ty) } else { Op::Load(index, ty) })
}

fn offset(at: usize, delta: i32) -> Result<usize> {
    at.checked_add_signed(delta as isize).ok_or_else(|| "переход за начало метода".into())
}

fn switch(r: &mut Reader<'_>, at: usize, table: bool, budget: &mut usize) -> Result<Op> {
    while !r.at.is_multiple_of(4) {
        if r.u8()? != 0 { return Err("неверное выравнивание switch".into()); }
    }
    let default = offset(at, r.u32()? as i32)?;
    let first = r.u32()? as i32;
    let count = if table { 1 + i64::from(r.u32()? as i32) - i64::from(first) } else { i64::from(first) };
    if !(0..=1024).contains(&count) || (table && count == 0) { return Err("недопустимый размер switch".into()); }
    debit(budget, count as usize)?;
    let mut cases = Vec::with_capacity(count as usize);
    for i in 0..count {
        let key = if table { first + i as i32 } else { r.u32()? as i32 };
        if cases.last().is_some_and(|&(last,_)| key <= last) { return Err("неверная таблица switch".into()); }
        cases.push((key, offset(at, r.u32()? as i32)?));
    }
    Ok(Op::Switch(cases, default))
}

pub(crate) fn code(bytes: &[u8], p: &Pool, locals: usize, sig: &Signature, budget: &mut usize,
                   observer_frames: Option<&[usize]>) -> Result<Vec<Op>> {
    let mut r = Reader::new(bytes);
    let mut addresses = vec![usize::MAX; bytes.len()];
    let mut ops = Vec::new();
    while r.at < bytes.len() {
        debit(budget, 1)?;
        let at = r.at;
        addresses[at] = ops.len();
        let byte = r.u8()?;
        let instruction = match byte {
            0x01 => Op::Null,
            0x02..=0x08 => Op::Const(Literal::Integer(i32::from(byte)-3)),
            0x09..=0x0a => Op::Const(Literal::Long(i64::from(byte)-9)),
            0x0b..=0x0d => Op::Const(Literal::Float(f32::from(byte - 0x0b).to_bits())),
            0x0e..=0x0f => Op::Const(Literal::Double(f64::from(byte - 0x0e).to_bits())),
            0x10 => Op::Const(Literal::Integer(i32::from(r.u8()? as i8))),
            0x11 => Op::Const(Literal::Integer(i32::from(r.u16()? as i16))),
            0x12..=0x14 => {
                let key = if byte == 0x12 { u16::from(r.u8()?) } else { r.u16()? };
                let literal = p.literal(key)?;
                if matches!(literal, Literal::Long(_) | Literal::Double(_)) != (byte == 0x14) { return Err("неверная ширина ldc".into()); }
                Op::Const(literal)
            }
            0x15..=0x19|0x36..=0x3a => {
                let ty = match byte {
                    0x15|0x36 => Type::Int, 0x16|0x37 => Type::Long,
                    0x17|0x38 => Type::Float, 0x18|0x39 => Type::Double, _ => Type::Ref,
                };
                variable(usize::from(r.u8()?), ty, byte >= 0x36, locals)?
            }
            0x1a..=0x2d|0x3b..=0x4e => {
                let store = byte >= 0x3b;
                let n = byte - if store { 0x3b } else { 0x1a };
                let ty = match n / 4 { 0 => Type::Int, 1 => Type::Long, 2 => Type::Float, 3 => Type::Double, _ => Type::Ref };
                variable(usize::from(n % 4), ty, store, locals)?
            }
            0x32 => Op::ArrayGet,
            0x53 => Op::ArrayPut,
            // JVMS §6.5. baload/bastore обслуживают также boolean[].
            0x2e|0x4f => Op::PrimitiveAccess { kind: Primitive::Int, store: byte == 0x4f },
            0x2f|0x50 => Op::PrimitiveAccess { kind: Primitive::Long, store: byte == 0x50 },
            0x33|0x54 => Op::PrimitiveAccess { kind: Primitive::Byte, store: byte == 0x54 },
            0x34|0x55 => Op::PrimitiveAccess { kind: Primitive::Char, store: byte == 0x55 },
            0x35|0x56 => Op::PrimitiveAccess { kind: Primitive::Short, store: byte == 0x56 },
            0x57 => Op::Drop,
            0x58 => Op::DropTwo,
            // JVMS §6.5. dup, dup_x1, dup_x2 и те же три варианта для двух слотов.
            0x59..=0x5e => {
                let form = usize::from(byte - 0x59);
                Op::Duplicate { slots: 1 + form / 3, under: form % 3 }
            }
            0x5f => Op::Swap,
            0x60 => Op::Math(Math::Add),
            0x61 => Op::LongMath(Math::Add),
            0x64 => Op::Math(Math::Sub),
            0x65 => Op::LongMath(Math::Sub),
            0x68 => Op::Math(Math::Mul),
            0x69 => Op::LongMath(Math::Mul),
            0x6c => Op::Math(Math::Div),
            0x6d => Op::LongMath(Math::Div),
            0x70 => Op::Math(Math::Rem),
            0x71 => Op::LongMath(Math::Rem),
            0x74 => Op::Negate,
            0x75 => Op::LongNegate,
            0x78 => Op::Math(Math::Shl),
            0x79 => Op::LongMath(Math::Shl),
            0x7a => Op::Math(Math::Shr),
            0x7b => Op::LongMath(Math::Shr),
            0x7c => Op::Math(Math::UnsignedShr),
            0x7d => Op::LongMath(Math::UnsignedShr),
            0x7e => Op::Math(Math::And),
            0x7f => Op::LongMath(Math::And),
            0x80 => Op::Math(Math::Or),
            0x81 => Op::LongMath(Math::Or),
            0x82 => Op::Math(Math::Xor),
            0x83 => Op::LongMath(Math::Xor),
            0x84 => {
                let idx = usize::from(r.u8()?);
                if idx >= locals { return Err("iinc за пределами кадра".into()); }
                Op::Increment(idx, i32::from(r.u8()? as i8))
            }
            0x62|0x63|0x66|0x67|0x6a|0x6b|0x6e|0x6f|0x72|0x73|0x76|0x77|
            0x85..=0x90|0x95..=0x98 => Op::Number(crate::number::Operation::decode(byte)?),
            0x91 => Op::Narrow(b'B'),
            0x92 => Op::Narrow(b'C'),
            0x93 => Op::Narrow(b'S'),
            0x94 => Op::LongCompare,
            0x99..=0xa7|0xc6|0xc7 => {
                let tests = [Test::Eq,Test::Ne,Test::Lt,Test::Ge,Test::Gt,Test::Le];
                let cond = match byte {
                    0x99..=0x9e => Condition::Zero(tests[(byte-0x99) as usize]),
                    0x9f..=0xa4 => Condition::Ints(tests[(byte-0x9f) as usize]),
                    0xa5|0xa6 => Condition::Refs(byte==0xa5),
                    0xc6|0xc7 => Condition::Null(byte==0xc6),
                    _ => Condition::Always,
                };
                Op::Branch(cond, offset(at,i32::from(r.u16()? as i16))?)
            }
            0xaa|0xab => switch(&mut r,at,byte == 0xaa,budget)?,
            0xac..=0xb1 => {
                let ty = match byte {
                    0xac => Type::Int, 0xad => Type::Long, 0xae => Type::Float, 0xaf => Type::Double,
                    0xb0 => Type::Ref, _ => Type::Void,
                };
                if ty != sig.result { return Err("результат не соответствует методу".into()); }
                Op::Return(ty)
            }
            0xb2..=0xb5 => {
                let key = p.member(r.u16()?,true)?;
                field_type(&key.desc)?;
                Op::Field { key, write: byte & 1 == 1, static_: byte < 0xb4 }
            }
            0xb6..=0xb9 => {
                let mode = match byte { 0xb7 => Mode::Special, 0xb8 => Mode::Static, _ => Mode::Virtual };
                let call = Call::new(p.member(r.u16()?,false)?,mode)?;
                if byte==0xb9 && (usize::from(r.u8()?) != 1+call.sig.args.iter().map(|t| t.width()).sum::<usize>() || r.u8()? != 0) {
                    return Err("неверные параметры invokeinterface".into());
                }
                Op::Call(Box::new(call))
            }
            0xba => {
                let index = r.u16()?;
                if r.u16()? != 0 { return Err("неверный invokedynamic".into()); }
                dynamic(p,index,budget)?
            }
            0xbb => Op::New(p.class(r.u16()?)?),
            0xbc => Op::PrimitiveNew(Primitive::from_atype(r.u8()?)?),
            0xbd => {
                let name = p.class(r.u16()?)?;
                match name.as_ref() {
                    "java/lang/String" => Op::StringArrayNew,
                    "java/lang/Object" => Op::ArrayNew,
                    elem if elem.starts_with('[') => return Err("многомерные массивы не поддерживаются".into()),
                    _ => Op::GuestArrayNew(name),
                }
            }
            0xbe => Op::ArrayLength,
            0xc0|0xc1 => {
                let ty = p.class(r.u16()?)?;
                if ty.starts_with('[') { field_type(&ty)?; }
                if byte == 0xc0 { Op::Cast(ty) } else { Op::InstanceOf(ty) }
            }
            0xc5 => return Err("многомерные массивы не поддерживаются".into()),
            _ => return Err(format!("инструкция 0x{byte:02x} по смещению {at} пока не поддержана")),
        };
        ops.push(instruction);
    }
    if let Some(frames) = observer_frames { check_targets(&ops, frames)?; }
    let resolve = |address: &mut usize| -> Result<()> {
        *address = addresses.get(*address).copied().filter(|&i| i != usize::MAX)
            .ok_or("переход не на начало инструкции")?;
        Ok(())
    };
    for op in &mut ops {
        match op {
            Op::Branch(_, address) => resolve(address)?,
            Op::Switch(cases, default) => {
                resolve(default)?;
                for (_, address) in cases { resolve(address)?; }
            }
            _ => (),
        }
    }
    Ok(ops)
}

// До замены байтовых смещений индексами инструкций проверяем полный список целей.
fn check_targets(ops: &[Op], frames: &[usize]) -> Result<()> {
    let mut targets = std::collections::BTreeSet::new();
    for op in ops {
        match op {
            Op::Branch(_, dst) => { targets.insert(*dst); }
            Op::Switch(cases, default) => {
                targets.insert(*default);
                targets.extend(cases.iter().map(|(_, dst)| *dst));
            }
            _ => (),
        }
    }
    if targets.into_iter().ne(frames.iter().copied()) {
        return Err("Mixin: кадры StackMapTable не совпадают с целями переходов".into());
    }
    Ok(())
}

impl Op {
    // JVMS §2.6.2. В Vec<Value> long занимает одно место, в max_stack два.
    fn stack_effect(&self) -> (usize,usize) {
        let slots = |args: &[Type]| args.iter().map(|t| t.width()).sum::<usize>();
        match self {
            Self::Const(Literal::Long(_) | Literal::Double(_)) => (0,2),
            Self::Null|Self::Const(_)|Self::New(_) => (0,1),
            Self::Load(_,ty) => (0,ty.width()),
            Self::Store(_,ty)|Self::Return(ty) => (ty.width(),0),
            Self::Drop|Self::Switch(..) => (1,0),
            Self::DropTwo => (2,0),
            Self::Increment(..) => (0,0),
            Self::Duplicate { slots, under } => (slots + under, 2 * slots + under),
            Self::Swap => (2,2),
            Self::Math(_)|Self::ArrayGet => (2,1),
            Self::LongMath(op) => (if op.is_shift() { 3 } else { 4 }, 2),
            Self::LongNegate => (2,2),
            Self::LongCompare => (4,1),
            Self::Narrow(_) => (1,1),
            Self::ArrayPut => (3,0),
            Self::PrimitiveNew(_) => (1,1),
            Self::PrimitiveAccess { kind, store: false } => (2,kind.width()),
            Self::PrimitiveAccess { kind, store: true } => (2+kind.width(),0),
            Self::Cast(_)|Self::InstanceOf(_)|Self::ArrayNew|Self::StringArrayNew|Self::GuestArrayNew(_)|Self::ArrayLength|Self::Negate => (1,1),
            Self::Number(op) => op.slots(),
            Self::Field { key,static_,write } => {
                let width = if matches!(key.desc.as_ref(), "J" | "D") { 2 } else { 1 };
                let receiver = usize::from(!static_);
                if *write { (receiver + width, 0) } else { (receiver, width) }
            }
            Self::Branch(c,_) => (c.inputs(),0),
            Self::Call(call) | Self::DelegateRecord(call) => (slots(&call.sig.args) + usize::from(call.mode != Mode::Static), call.sig.result.width()),
            Self::Concat(site) => (slots(&site.sig.args),1),
            Self::Lambda(site) => (slots(&site.captures),1),
        }
    }
}

// В условном наблюдателе все переходы и возвраты оставляют пустой стек,
// поэтому каждый следующий блок можно проверять с нуля в порядке байткода.
// Различаем категории JVM; конкретные классы ссылок проверяет исполнитель.
fn observer_types(ops: &[Op]) -> Result<()> {
    use Type::*;
    let mut stack = Vec::new();
    for op in ops {
        let mut pop = |ty| if stack.pop() == Some(ty) { Ok(()) } else { Err("Mixin: неверный тип операнда") };
        let result = match op {
            Op::Null | Op::Const(Literal::String(_) | Literal::Class(_)) => Ref,
            Op::Const(Literal::Integer(_)) => Int,
            Op::Const(Literal::Long(_)) => Long,
            Op::Const(Literal::Float(_)) => Float,
            Op::Const(Literal::Double(_)) => Double,
            Op::Field { key, write, static_ } => {
                let ty = field_type(&key.desc)?;
                if *write { pop(ty)?; }
                if !static_ { pop(Ref)?; }
                if *write { Void } else { ty }
            }
            Op::Call(call) if call.mode != Mode::Special => {
                for &ty in call.sig.args.iter().rev() { pop(ty)?; }
                if call.mode != Mode::Static { pop(Ref)?; }
                call.sig.result
            }
            Op::Math(_) => { pop(Int)?; pop(Int)?; Int }
            Op::Negate | Op::Narrow(_) => { pop(Int)?; Int }
            Op::LongCompare => { pop(Long)?; pop(Long)?; Int }
            Op::Cast(_) => { pop(Ref)?; Ref }
            Op::InstanceOf(_) | Op::ArrayLength => { pop(Ref)?; Int }
            Op::Branch(cond, _) => {
                let ty = if matches!(cond, Condition::Refs(_) | Condition::Null(_)) { Ref } else { Int };
                for _ in 0..cond.inputs() { pop(ty)?; }
                Void
            }
            Op::Switch(..) => { pop(Int)?; Void }
            Op::Return(Void) => Void,
            Op::Drop => {
                if !stack.pop().is_some_and(|ty: Type| ty.width() == 1) {
                    return Err("Mixin: pop требует значение шириной в один слот".into());
                }
                Void
            }
            _ => return Err("Mixin: неподдерживаемая инструкция условного наблюдателя".into()),
        };
        if result != Void { stack.push(result); }
    }
    Ok(())
}

#[cfg(test)]
fn check_flow(ops: &[Op], max_stack: usize) -> Result<()> {
    flow(ops, max_stack, false)
}

pub(crate) fn flow(ops: &[Op], max_stack: usize, observer: bool) -> Result<()> {
    let mut depth = vec![None; ops.len()];
    let mut work = VecDeque::from([(0usize, 0usize)]);
    while let Some((pc, before)) = work.pop_front() {
        let slot = depth.get_mut(pc).ok_or("выход за конец метода")?;
        if let Some(previous) = slot {
            if *previous != before { return Err("несовместимые ветви стека".into()); }
            continue;
        }
        *slot = Some(before);
        let (pop, push) = ops[pc].stack_effect();
        let after = before.checked_sub(pop).ok_or("пустой стек")? + push;
        if after > max_stack { return Err("стек превышает объявленный размер".into()); }
        if observer && after != 0 && matches!(ops[pc], Op::Branch(..) | Op::Switch(..)) {
            return Err("Mixin: непустой стек в точке перехода".into());
        }
        match &ops[pc] {
            Op::Branch(test, dst) => {
                work.push_back((*dst,after));
                if !matches!(test,Condition::Always) { work.push_back((pc+1,after)); }
            }
            Op::Switch(cases, default) => {
                work.push_back((*default,after));
                work.extend(cases.iter().map(|(_,dst)| (*dst,after)));
            }
            Op::Return(_) => if after != 0 { return Err("лишние значения при возврате".into()); },
            _ => work.push_back((pc+1,after)),
        }
    }
    if observer && depth.contains(&None) { return Err("Mixin: недостижимая инструкция".into()); }
    if observer && ops.iter().any(|op| matches!(op, Op::Branch(..) | Op::Switch(..))) {
        observer_types(ops)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn observer_frames_match_every_jump_and_require_empty_stack() {
        let jump = Op::Branch(Condition::Always, 2);
        assert!(check_targets(std::slice::from_ref(&jump), &[2]).is_ok());
        for frames in [&[][..], &[1], &[2, 3]] {
            assert!(check_targets(std::slice::from_ref(&jump), frames).is_err());
        }
        let ops = [Op::Null, jump, Op::Drop, Op::Return(Type::Void)];
        assert!(check_flow(&ops, 1).is_ok());
        assert!(flow(&ops, 1, true).is_err());
        assert!(flow(&[Op::Return(Type::Void), Op::Return(Type::Void)], 0, true).is_err());
        let test = || Op::Branch(Condition::Zero(Test::Eq), 2);
        let ret = || Op::Return(Type::Void);
        assert!(flow(&[Op::Null, test(), ret()], 1, true).is_err());
        assert!(flow(&[Op::Const(Literal::Integer(1)), test(), ret()], 1, true).is_ok());
        assert!(flow(&[Op::Const(Literal::Integer(1)), test(), Op::Const(Literal::Long(1)),
            Op::Drop, Op::Drop, ret()], 2, true).is_err());
        let switch = Op::Switch(vec![(1, 8), (2, 8)], 12);
        assert!(check_targets(std::slice::from_ref(&switch), &[8, 12]).is_ok());
        assert!(check_targets(&[switch], &[8]).is_err());
    }

    #[test]
    fn primitive_array_stack_width_depends_on_element() {
        use Primitive::{Long, Int};
        let access = |kind, store| Op::PrimitiveAccess { kind, store };
        let write = [
            Op::Null, Op::Const(Literal::Integer(0)), Op::Const(Literal::Long(123)),
            access(Long, true), Op::Return(Type::Void),
        ];
        assert!(check_flow(&write,4).is_ok());
        assert!(check_flow(&write,3).is_err());
        let read = |kind| [
            Op::Null, Op::Const(Literal::Integer(0)), access(kind, false), Op::Return(Type::Long),
        ];
        assert!(check_flow(&read(Long),2).is_ok());
        assert!(check_flow(&read(Int),2).is_err());
    }

    #[test]
    fn wide_copies_shifts_and_comparisons_validate_the_slot_limit() {
        let shifted = [
            Op::Const(Literal::Long(2)), Op::Const(Literal::Integer(3)),
            Op::LongMath(Math::Shl), Op::Return(Type::Long),
        ];
        assert!(check_flow(&shifted, 3).is_ok());
        assert!(check_flow(&shifted, 2).is_err());
        let compared = [
            Op::Const(Literal::Long(2)), Op::Duplicate { slots: 2, under: 0 },
            Op::LongNegate, Op::LongCompare, Op::Return(Type::Int),
        ];
        assert!(check_flow(&compared, 4).is_ok());
        assert!(check_flow(&compared, 3).is_err());
        let short = [
            Op::Const(Literal::Long(2)), Op::Const(Literal::Integer(3)),
            Op::LongMath(Math::Add), Op::Return(Type::Long),
        ];
        assert!(check_flow(&short, 4).is_err());
        let missing = [Op::Const(Literal::Long(2)), Op::Duplicate { slots: 2, under: 1 },
            Op::DropTwo, Op::Return(Type::Long)];
        assert!(check_flow(&missing, 5).is_err());
    }

    #[test]
    fn wide_operands_count_as_two_stack_slots() {
        let ops = [Op::Const(Literal::Long(1)), Op::Return(Type::Long)];
        assert!(check_flow(&ops, 1).is_err());
        assert!(check_flow(&ops, 2).is_ok());
        let ops = [Op::Load(0, Type::Int), Op::Number(crate::number::Operation::decode(0x85).unwrap()), Op::Store(0, Type::Long),
            Op::Load(0, Type::Long), Op::Number(crate::number::Operation::decode(0x88).unwrap()), Op::Return(Type::Int)];
        assert!(check_flow(&ops, 1).is_err());
        assert!(check_flow(&ops, 2).is_ok());
        let key = Member { owner: "C".into(), name: "v".into(), desc: "J".into() };
        let get = Op::Field { key, write: false, static_: false };
        let call = Call::new(Member {
            owner: "C".into(), name: "m".into(), desc: "(JI)J".into(),
        }, Mode::Virtual).unwrap();
        assert_eq!(get.stack_effect(), (1, 2));
        assert_eq!(Op::Call(Box::new(call)).stack_effect(), (4, 2));
        assert!(check_flow(&[Op::Null, Op::Null, Op::DropTwo, Op::Return(Type::Void)], 2).is_ok());
    }

    #[test]
    fn variable_sized_operations_consume_translation_budget() {
        let mut budget = 3;
        let recipe = "я\u{1}\u{2}\u{2}";
        assert_eq!(concat_room(recipe, 1, 2, &mut budget), Ok(MAX_STRING - 2));
        assert_eq!(budget, 0);
        assert!(concat_room(recipe, 1, 2, &mut budget).is_err());
        assert!(concat_room("x", 1, 0, &mut 1).is_err());
        assert!(concat_room(&"x".repeat(MAX_STRING + 1), 0, 0, &mut 1024).is_err());
        let bytes: Vec<_> = [0i32, 2, -2, 0, 1, 0].into_iter().flat_map(i32::to_be_bytes).collect();
        let mut budget = 2;
        assert!(switch(&mut Reader::new(&bytes), 0, false, &mut budget).is_ok());
        assert_eq!(budget, 0);
        assert!(switch(&mut Reader::new(&bytes), 0, false, &mut 1).is_err());
        let empty_table: Vec<_> = [0i32, 1, 0].into_iter().flat_map(i32::to_be_bytes).collect();
        assert!(switch(&mut Reader::new(&empty_table), 0, true, &mut 1).is_err());
    }

    #[test]
    fn fabric_callbacks_require_known_non_generic_signatures_and_boolean_before() {
        let data: serde_json::Value = serde_json::from_str(include_str!("../contracts/fabric.json")).unwrap();
        let event = |name: &str| {
            let row = data["methods"].as_array().unwrap().iter().find(|row| row["name"] == name).unwrap();
            Member {
                owner: row["owner"].as_str().unwrap().into(), name: name.into(),
                desc: row["descriptor"].as_str().unwrap().into(),
            }
        };
        let before = event("beforeBlockBreak");
        assert!(check_callback(&before, &before.desc, &before.desc).is_ok());
        let wrong_result = before.desc.replace(")Z", ")I");
        assert!(check_callback(&before, &before.desc, &wrong_result).is_err());
        let wrong_argument = before.desc.replace("world/level/Level;", "world/level/Other;");
        assert!(check_callback(&before, &wrong_argument, &before.desc).is_err());
        let after = event("afterBlockBreak");
        assert!(check_callback(&after, &after.desc, &before.desc).is_ok());
        let generic = Member {
            owner: "java/util/function/Consumer".into(), name: "accept".into(),
            desc: "(Ljava/lang/Object;)V".into(),
        };
        assert!(check_callback(&generic, "(Ljava/lang/String;)V", "(Ljava/lang/String;)I").is_ok());
    }

    #[test]
    fn rejects_underflows_overflows_fallthrough_and_inconsistent_joins() {
        let ret = || Op::Return(Type::Void);
        assert!(check_flow(&[Op::Drop,ret()],1).is_err());
        assert!(check_flow(&[Op::Null,Op::Drop,ret()],0).is_err());
        assert!(check_flow(&[Op::Null,Op::Drop],1).is_err());
        assert!(check_flow(&[Op::Null,Op::Branch(Condition::Null(true),3),Op::Null,ret()],2).is_err());
        assert!(check_flow(&[Op::Branch(Condition::Always,0)],0).is_ok());
    }
}
