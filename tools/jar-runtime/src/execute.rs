//! Исполнитель уже переведённых операций. У всех вложенных методов одного
//! события общий счётчик работы и фиксированная граница глубины.
use std::collections::{BTreeMap, BTreeSet};

use crate::api::array_access;
use crate::arrays::{MAX_LENGTH, PrimitiveArray};
use crate::class::{Class, Member, Method, Type};
use crate::runtime::{Callback, Initialization, MAX_DEPTH, MAX_STRING, Object, Run, Value};
use crate::translate::{Call, Condition, Math, Mode, Op, Test};
use crate::{Result, Text, api};

#[cfg(test)]
mod coverage;

fn pop(s: &mut Vec<Value>) -> Result<Value> {
    s.pop().ok_or_else(|| "пустой стек".into())
}

// JVMS §6.5. dup, swap и pop разрешены только для однослотовых значений.
fn pop_one(stack: &mut Vec<Value>) -> Result<Value> {
    let v = pop(stack)?;
    if v.wide() { return Err("ожидается однослотовое значение".into()); }
    Ok(v)
}

fn pop_two(stack: &mut Vec<Value>) -> Result<()> {
    if !pop(stack)?.wide() { pop_one(stack)?; }
    Ok(())
}

// JVMS §6.5. dup2_x2 допускает четыре формы. Каждая из двух групп
// может содержать один long или double либо два обычных значения. Разрезать long нельзя.
fn duplicate(stack: &mut Vec<Value>, slots: usize, under: usize) -> Result<()> {
    fn start(values: &[Value], mut slots: usize) -> Result<usize> {
        let mut i = values.len();
        while slots != 0 {
            i = i.checked_sub(1).ok_or("слишком мало значений для dup")?;
            let width = if values[i].wide() { 2 } else { 1 };
            slots = slots.checked_sub(width).ok_or("dup не может разделить long или double")?;
        }
        Ok(i)
    }
    let from = start(stack, slots)?;
    let to = start(&stack[..from], under)?;
    let count = stack.len() - from;
    stack.extend_from_within(from..);
    if under != 0 { stack[to..].rotate_right(count); }
    Ok(())
}

// JVMS §2.6.1. Запись во второй слот long или double делает предыдущее
// значение недоступным. Второй слот нового значения остаётся пустым.
fn store_local(locals: &mut [Option<Value>], i: usize, v: Value) -> Result<()> {
    let wide = v.wide();
    if i >= locals.len() || (wide && i + 1 >= locals.len()) { return Err("индекс за пределами кадра".into()); }
    if i > 0 && locals[i - 1].as_ref().is_some_and(Value::wide) { locals[i - 1] = None; }
    if wide { locals[i + 1] = None; }
    locals[i] = Some(v);
    Ok(())
}

// JVMS §6.5. putfield, putstatic и ireturn сужают int до объявленного типа.
fn narrow(v: Value, descriptor: &str) -> Value {
    let Value::Int(i) = v else { return v };
    Value::Int(narrow_int(i, descriptor.as_bytes().last().copied().unwrap_or(b'I')))
}

fn narrow_int(i: i32, tag: u8) -> i32 {
    match tag {
        b'Z' => i & 1,
        b'B' => i32::from(i as i8),
        b'C' => i32::from(i as u16),
        b'S' => i32::from(i as i16),
        _ => i,
    }
}

fn last(s: &mut Vec<Value>, count: usize) -> Result<Vec<Value>> {
    Ok(s.split_off(s.len().checked_sub(count).ok_or("слишком мало аргументов")?))
}

fn int_math(kind: Math, a: i32, b: i32) -> Result<i32> {
    Ok(match kind {
        Math::Add => a.wrapping_add(b),
        Math::Sub => a.wrapping_sub(b),
        Math::Mul => a.wrapping_mul(b),
        Math::Div|Math::Rem if b == 0 => return Err("деление на нуль".into()),
        Math::Div => a.wrapping_div(b),
        Math::Rem => a.wrapping_rem(b),
        Math::Shl => a.wrapping_shl(b as u32),
        Math::Shr => a.wrapping_shr(b as u32),
        Math::UnsignedShr => (a as u32).wrapping_shr(b as u32) as i32,
        Math::And => a & b,
        Math::Or => a | b,
        Math::Xor => a ^ b,
    })
}

// JVMS §6.5. Сдвиг long использует младшие 6 бит int, деление MIN / -1
// возвращает MIN. Делитель 0 прерывает обработчик.
fn long_math(kind: Math, a: i64, b: i64) -> Result<i64> {
    Ok(match kind {
        Math::Add => a.wrapping_add(b),
        Math::Sub => a.wrapping_sub(b),
        Math::Mul => a.wrapping_mul(b),
        Math::Div|Math::Rem if b == 0 => return Err("деление на нуль".into()),
        Math::Div => a.wrapping_div(b),
        Math::Rem => a.wrapping_rem(b),
        Math::Shl => a.wrapping_shl(b as u32),
        Math::Shr => a.wrapping_shr(b as u32),
        Math::UnsignedShr => (a as u64).wrapping_shr(b as u32) as i64,
        Math::And => a & b,
        Math::Or => a | b,
        Math::Xor => a ^ b,
    })
}

fn test(condition: Test, a: i32, b: i32) -> bool {
    match condition {
        Test::Eq => a == b, Test::Ne => a != b,
        Test::Lt => a < b, Test::Le => a <= b,
        Test::Ge => a >= b, Test::Gt => a > b,
    }
}

fn branch(test_kind: Condition, stack: &mut Vec<Value>) -> Result<bool> {
    Ok(match test_kind {
        Condition::Always => true,
        Condition::Zero(t) => test(t,pop(stack)?.int()?,0),
        Condition::Ints(t) => {
            let b = pop(stack)?.int()?;
            test(t,pop(stack)?.int()?,b)
        }
        Condition::Null(eq) => {
            let v = pop(stack)?;
            v.check(Type::Ref)?;
            (v == Value::Null) == eq
        }
        Condition::Refs(eq) => {
            let b = pop(stack)?;
            let a = pop(stack)?;
            a.check(Type::Ref)?;
            b.check(Type::Ref)?;
            // Сравнение идентичности строк нельзя подменять equals().
            if matches!((&a,&b),(Value::Str(_),Value::Str(_))) { return Err("сравнивайте строки через equals".into()); }
            // У стилей сравнение значений не заменяет идентичность ссылок.
            let same = match (&a, &b) {
                (Value::Host(crate::runtime::Handle::Style(x)), Value::Host(crate::runtime::Handle::Style(y))) =>
                    std::sync::Arc::ptr_eq(x, y),
                _ => a == b,
            };
            same == eq
        }
    })
}

fn check_call(call: &Call, args: &[Value]) -> Result<()> {
    if args.len() != call.inputs() { return Err(format!("неверная форма вызова {}",call.member)); }
    let receiver = call.mode != Mode::Static;
    if receiver {
        args[0].check(Type::Ref)?;
        if args[0] == Value::Null { return Err(format!("вызов {} на null",call.member)); }
    }
    for (v,ty) in args.iter().skip(usize::from(receiver)).zip(call.sig.args.iter()) { v.check(*ty)?; }
    Ok(())
}

fn initial(class: &Class, static_: bool) -> Result<BTreeMap<Member,Value>> {
    let mut fields = BTreeMap::new();
    for field in class.fields.iter().filter(|f| f.static_ == static_) {
        let v = match &field.initial {
            Some(literal) => Value::literal(literal)?,
            None => match field.ty {
                Type::Int => Value::Int(0), Type::Long => Value::Long(0),
                Type::Float => Value::Float(0), Type::Double => Value::Double(0),
                _ => Value::Null,
            },
        };
        v.check(field.ty)?;
        fields.insert(field.key.clone(),narrow(v, &field.key.desc));
    }
    Ok(fields)
}

impl Run<'_> {
    fn initialize(&mut self, class: &Class, depth: usize) -> Result<()> {
        use Initialization::{Failed, Ready, Running};
        match self.state.initialization.get(&class.name) {
            // Внутри <clinit> допустимо обратиться к полям своего класса.
            Some(Running | Ready) => return Ok(()),
            Some(Failed) => return Err(format!("ранее не удалось инициализировать класс {}", class.name)),
            None => (),
        }
        self.state.initialization.insert(class.name.clone(), Running);
        let result = self.initialize_once(class, depth);
        let status = if result.is_ok() { Ready } else {
            // Частичные поля не должны удерживать ссылки на объекты гостя.
            self.state.discard_statics(class);
            Failed
        };
        self.state.initialization.insert(class.name.clone(), status);
        result
    }

    fn initialize_once(&mut self, class: &Class, depth: usize) -> Result<()> {
        self.charge(class.fields.iter().filter(|f| f.static_).count())?;
        self.state.install_statics(initial(class,true)?)?;
        // JVMS §5.5. До тела <clinit> класса запускаются только интерфейсы
        // с реализациями методов. Порядок задаётся списком implements.
        if !matches!(class.form,crate::class::Form::Interface { .. }) {
            for name in &class.ancestors {
                if let Some(parent) = self.program.classes.get(name)
                    && parent.form == (crate::class::Form::Interface { has_default:true }) {
                    self.initialize(parent, depth + 1)?;
                }
            }
        }
        if let Some(init) = class.methods.iter().find(|m| m.key.name.as_ref() == "<clinit>") {
            if !init.static_ || init.key.desc.as_ref() != "()V" { return Err("неверный инициализатор класса".into()); }
            self.method(init,vec![],depth+1)?;
        }
        Ok(())
    }

    pub fn new_object(&mut self, name: &Text, depth: usize) -> Result<Value> {
        if name.as_ref() == "java/lang/StringBuilder" {
            return self.state.allocate(Object::Buffer(String::new()));
        }
        if let Some(collection) = api::collections::Collection::new(name) {
            return self.state.allocate(Object::Collection(collection));
        }
        let class = self.program.classes.get(name).ok_or("класс не найден")?;
        if class.form != crate::class::Form::Concrete {
            return Err(format!("нельзя создать экземпляр интерфейса или абстрактного класса {name}"));
        }
        self.initialize(class,depth)?;
        let fields = initial(class,false)?;
        self.charge(fields.len())?;
        if class.parent.as_ref() == crate::class::record::PARENT {
            return self.state.allocate(Object::PendingRecord { class: name.clone(), fields, started: false });
        }
        self.state.allocate(Object::Instance { class: name.clone(), fields })
    }

    pub fn named(&mut self, owner: &str, name: &str, desc: &str, args: Vec<Value>) -> Result<Option<Value>> {
        let key = Member { owner: owner.into(), name: name.into(), desc: desc.into() };
        let method = self.program.method(&key).ok_or_else(|| format!("нет метода {key}"))?;
        self.method(method, args, 0)
    }

    pub fn callback(&mut self, cb: &Callback, args: Vec<Value>) -> Result<Option<Value>> {
        if let Some(key) = &cb.method {
            let mut values = vec![cb.receiver.clone()];
            values.extend(args);
            return self.named(&key.owner,&key.name,&key.desc,values);
        }
        let Object::Lambda { site, captured } = self.state.get(&cb.receiver)? else {
            return Err("ожидается ссылка на обработчик".into());
        };
        if site.params != args.len() { return Err(format!("неверное число аргументов {}",site.name)); }
        // Например, Consumer<String> может ссылаться на builder::append.
        // Для void отбрасываем результат метода, но сохраняем его ошибки.
        let discard = site.descriptor.ends_with(")V");
        let target = site.target.clone();
        let mut values = captured.clone();
        values.extend(args);
        let result = self.call(&target, values, 0)?;
        if discard { Ok(None) } else { Ok(result) }
    }

    fn call(&mut self, call: &Call, mut args: Vec<Value>, depth: usize) -> Result<Option<Value>> {
        if depth >= MAX_DEPTH { return Err("превышена глубина вызовов JAR".into()); }
        check_call(call, &args)?;
        let receiver = call.mode != Mode::Static;
        // invokespecial (например I.super.foo()) всегда вызывает
        // указанное тело, даже если получатель переопределил этот метод.
        let result = if call.mode == Mode::Virtual
            && let Some(dispatch) = self.program.classes.get(&call.member.owner)
                .and_then(|c| c.dispatch.get(&call.member)) {
            let Object::Instance { class, .. } = self.state.get(&args[0])? else {
                return Err(format!("неверный получатель {}",call.member));
            };
            let target = dispatch.get(class).and_then(|key| self.program.method(key))
                .ok_or_else(|| format!("нет реализации {} для {class}",call.member))?;
            self.method(target, args, depth)?
        } else if let Some(method) = self.program.method(call.target()) {
            if call.special.is_some() && !api::instance(self, &args[0], &call.member.owner)? {
                return Err(format!("неверный получатель {}",call.member));
            }
            self.method(method, args, depth)?
        } else {
            self.charge(4 + args.len())?;
            let this = if receiver { Some(args.remove(0)) } else { None };
            api::invoke(self, &call.member, this, &args).map_err(|e| format!("{} ({e})",call.member))?
        };
        match &result {
            Some(v) => v.check(call.sig.result)?,
            None if call.sig.result != Type::Void => return Err(format!("нет результата {}",call.member)),
            _ => (),
        }
        #[cfg(test)]
        if !self.program.classes.contains_key(&call.member.owner) { coverage::hit(&call.member); }
        Ok(result)
    }

    fn method(&mut self, method: &Method, args: Vec<Value>, depth: usize) -> Result<Option<Value>> {
        self.execute_method(method,args,depth,false)
    }

    fn execute_method(&mut self, method: &Method, args: Vec<Value>, depth: usize, delegated: bool) -> Result<Option<Value>> {
        if depth >= MAX_DEPTH { return Err("превышена глубина вызовов JAR".into()); }
        let mut values = args.into_iter();
        self.charge(1 + method.locals + method.stack)?;
        let mut locals = vec![None;method.locals];
        // Не доверяем локальной переменной 0: код может перезаписать её.
        // Сохраняем исходную ссылку, в том числе при вложенных вызовах.
        let mut record = None;
        let mut index = 0;
        if !method.static_ {
            let this = values.next().ok_or("отсутствует получатель метода")?;
            match self.state.get_mut(&this)? {
                Object::PendingRecord { class, started, .. } if *started == delegated
                    && class == &method.key.owner && method.key.name.as_ref() == "<init>" => {
                    *started = true;
                    record = Some((this.clone(), BTreeSet::new()));
                }
                Object::Instance { class, .. } if class == &method.key.owner
                    || (self.program.classes.get(&method.key.owner)
                        .is_some_and(|c| matches!(c.form,crate::class::Form::Interface { .. }))
                        && self.program.classes.get(class).is_some_and(|c| c.ancestors.contains(&method.key.owner))) => {
                    if method.key.name.as_ref() == "<init>"
                        && self.program.classes[class].parent.as_ref() == crate::class::record::PARENT {
                        return Err("повторный вызов конструктора Record".into());
                    }
                }
                _ => return Err(format!("неверный получатель {}",method.key)),
            }
            locals[index] = Some(this);
            index += 1;
        } else {
            let class = self.program.classes.get(&method.key.owner).ok_or("не найден класс")?;
            self.initialize(class,depth)?;
        }
        for ty in method.signature.args.iter() {
            let v = values.next().ok_or("недостаточно аргументов метода")?;
            v.check(*ty)?;
            locals[index] = Some(v);
            index += ty.width();
        }
        if values.next().is_some() { return Err("лишний аргумент метода".into()); }
        let mut stack = Vec::with_capacity(method.stack);
        let mut pc = 0;
        loop {
            self.charge(1)?;
            let op = method.ops.get(pc).ok_or("конец метода без возврата")?;
            pc += 1;
            match op {
                Op::Null => stack.push(Value::Null),
                Op::Const(lit) => stack.push(Value::literal(lit)?),
                Op::Load(i,ty) => {
                    let v = locals[*i].as_ref().ok_or("локальная переменная ещё не задана")?;
                    v.check(*ty)?;
                    stack.push(v.clone());
                }
                Op::Store(i,ty) => {
                    let v = pop(&mut stack)?;
                    v.check(*ty)?;
                    store_local(&mut locals, *i, v)?;
                }
                Op::Increment(i,delta) => {
                    let n = locals[*i].as_ref().ok_or("iinc без начального значения")?.int()?;
                    locals[*i] = Some(Value::Int(n.wrapping_add(*delta)));
                }
                Op::Duplicate { slots, under } => duplicate(&mut stack, *slots, *under)?,
                Op::Drop => { pop_one(&mut stack)?; }
                Op::DropTwo => pop_two(&mut stack)?,
                Op::Swap => {
                    let a = pop_one(&mut stack)?;
                    let b = pop_one(&mut stack)?;
                    stack.extend([a,b]);
                }
                Op::Math(op) => {
                    let b = pop(&mut stack)?.int()?;
                    let a = pop(&mut stack)?.int()?;
                    stack.push(Value::Int(int_math(*op,a,b)?));
                }
                Op::LongMath(op) => {
                    let rhs = pop(&mut stack)?;
                    let b = if op.is_shift() { i64::from(rhs.int()?) } else { rhs.long()? };
                    let a = pop(&mut stack)?.long()?;
                    stack.push(Value::Long(long_math(*op, a, b)?));
                }
                Op::Negate => {
                    let a = pop(&mut stack)?.int()?;
                    stack.push(Value::Int(a.wrapping_neg()));
                }
                Op::LongNegate => {
                    let a = pop(&mut stack)?.long()?;
                    stack.push(Value::Long(a.wrapping_neg()));
                }
                Op::LongCompare => {
                    let b = pop(&mut stack)?.long()?;
                    let a = pop(&mut stack)?.long()?;
                    stack.push(Value::Int(a.cmp(&b) as i32));
                }
                Op::Narrow(tag) => {
                    let a = pop(&mut stack)?.int()?;
                    stack.push(Value::Int(narrow_int(a, *tag)));
                }
                Op::Number(op) => op.apply(&mut stack)?,
                Op::ArrayNew|Op::StringArrayNew|Op::GuestArrayNew(_)|Op::PrimitiveNew(_) => {
                    let n = pop(&mut stack)?.int()? as usize;
                    if n > MAX_LENGTH { return Err("неверный размер массива".into()); }
                    self.charge(n)?;
                    self.state.check_capacity(n)?;
                    let array = match op {
                        Op::PrimitiveNew(kind) => Object::PrimitiveArray(PrimitiveArray::new(*kind, n)?),
                        Op::StringArrayNew => Object::StringArray(vec![Value::Null; n]),
                        Op::GuestArrayNew(element) => Object::GuestArray {
                            element: element.clone(), items: vec![Value::Null; n],
                        },
                        _ => Object::Array(vec![Value::Null; n]),
                    };
                    stack.push(self.state.allocate(array)?);
                }
                Op::ArrayLength => {
                    let array = pop(&mut stack)?;
                    let len = self.state.get(&array)?.array_len()?;
                    stack.push(Value::Int(len as i32));
                }
                Op::PrimitiveAccess { kind, store } => {
                    let value = if *store { Some(pop(&mut stack)?) } else { None };
                    let at = pop(&mut stack)?.int()? as usize;
                    let array = pop(&mut stack)?;
                    let Object::PrimitiveArray(a) = self.state.get_mut(&array)? else {
                        return Err("ожидается массив примитивов".into());
                    };
                    if let Some(v) = a.access(*kind, at, value)? { stack.push(v); }
                }
                Op::ArrayGet|Op::ArrayPut => {
                    let value = if matches!(op,Op::ArrayPut) { Some(pop(&mut stack)?) } else { None };
                    let at = pop(&mut stack)?.int()? as usize;
                    let array = pop(&mut stack)?;
                    if let Some(v) = array_access(self, &array, at, value)? { stack.push(v); }
                }
                Op::New(name) => stack.push(self.new_object(name,depth)?),
                Op::Cast(ty)|Op::InstanceOf(ty) => {
                    let value = pop(&mut stack)?;
                    value.check(Type::Ref)?;
                    let valid = api::instance(self, &value, ty)?;
                    if matches!(op,Op::Cast(_)) {
                        if !valid && value != Value::Null { return Err(format!("объект не имеет тип {ty}")); }
                        stack.push(value);
                    } else { stack.push(Value::Int(i32::from(valid))); }
                }
                Op::Field { key, write, static_ } => {
                    if *static_ && let Some(handle) = api::constant(key) {
                        #[cfg(test)]
                        coverage::hit(key);
                        stack.push(Value::Host(handle));
                        continue;
                    }
                    let to_write = if *write { Some(pop(&mut stack)?) } else { None };
                    let slot = if *static_ {
                        let class = self.program.classes.get(&key.owner).ok_or("нет класса статического поля")?;
                        self.initialize(class, depth)?;
                        self.state.static_field(key)
                    } else {
                        let owner = pop(&mut stack)?;
                        match self.state.get_mut(&owner)? {
                            Object::PendingRecord { fields, .. } => {
                                let Some((id, written)) = &mut record else { return Err("Record ещё не готов".into()); };
                                // В явном конструкторе допустимо прочитать this.x
                                // после присваивания, например для вычисления this.y.
                                if id != &owner || !(if *write { written.insert(key.clone()) } else { written.contains(key) }) {
                                    return Err(format!("недопустимый доступ к компоненту Record {key}"));
                                }
                                fields.get_mut(key)
                            }
                            Object::Instance { class, fields } => {
                                if *write && self.program.classes[class].parent.as_ref() == crate::class::record::PARENT {
                                    return Err(format!("компонент Record уже записан ({key})"));
                                }
                                fields.get_mut(key)
                            }
                            _ => return Err("нет полей объекта".into()),
                        }
                    }.ok_or_else(|| format!("нет поля {key}"))?;
                    if let Some(v) = to_write {
                        v.check(class_type(slot))?;
                        *slot = narrow(v, &key.desc);
                    } else { stack.push(slot.clone()); }
                }
                Op::Branch(cond,dst) => if branch(*cond,&mut stack)? { pc = *dst; },
                Op::Switch(cases,default) => {
                    let n = pop(&mut stack)?.int()?;
                    pc = cases.binary_search_by_key(&n, |(key,_)| *key).map(|i| cases[i].1).unwrap_or(*default);
                }
                Op::DelegateRecord(call) => {
                    let args = last(&mut stack,call.inputs())?;
                    check_call(call,&args)?;
                    let (id, written) = record.take().ok_or("делегирование вне конструктора Record")?;
                    if !written.is_empty() || args.first() != Some(&id) || call.member.owner != method.key.owner {
                        return Err("неверный получатель канонического конструктора Record".into());
                    }
                    let target = self.program.method(&call.member).ok_or("нет конструктора Record")?;
                    self.execute_method(target,args,depth+1,true)?;
                }
                Op::Call(call) => {
                    let args = last(&mut stack,call.inputs())?;
                    if let Some(v) = self.call(call,args,depth+1)? { stack.push(v); }
                }
                Op::Lambda(site) => {
                    let captured = last(&mut stack, site.captures.len())?;
                    for (v, ty) in captured.iter().zip(site.captures.iter()) { v.check(*ty)?; }
                    stack.push(self.state.allocate(Object::Lambda { site: (**site).clone(), captured })?);
                }
                Op::Concat(site) => {
                    let values = last(&mut stack,site.sig.args.len())?;
                    let mut args = values.iter().zip(site.sig.args.iter()).zip(&site.tags);
                    let mut constants = site.constants.iter();
                    let mut text = String::new();
                    for c in site.recipe.chars() {
                        let rendered;
                        let mut buf = [0; 4];
                        let part: &str = match c {
                            '\u{1}' => {
                                let ((v,t),tag) = args.next().ok_or("нет аргумента конкатенации")?;
                                v.check(*t)?;
                                rendered = api::stringify(self, v, *tag)?;
                                &rendered
                            }
                            '\u{2}' => constants.next().ok_or("нет константы строки")?,
                            _ => c.encode_utf8(&mut buf),
                        };
                        if part.len() > MAX_STRING - text.len() { return Err("слишком длинная строка".into()); }
                        text.push_str(part);
                    }
                    self.charge(text.len() / 8)?;
                    stack.push(Value::text(text)?);
                }
                Op::Return(ty) => {
                    if let Some((id, written)) = record {
                        let obj = self.state.get_mut(&id)?;
                        let Object::PendingRecord { class, fields, .. } = obj else {
                            return Err("неверное состояние Record".into());
                        };
                        if *ty != Type::Void || written.len() != fields.len() {
                            return Err("конструктор заполнил не все компоненты Record".into());
                        }
                        *obj = Object::Instance { class: class.clone(), fields: std::mem::take(fields) };
                    }
                    if *ty == Type::Void { return Ok(None); }
                    let v = pop(&mut stack)?;
                    v.check(*ty)?;
                    return Ok(Some(narrow(v, &method.key.desc)));
                }
            }
        }
    }
}

fn class_type(v: &Value) -> Type {
    match v {
        Value::Int(_) => Type::Int, Value::Long(_) => Type::Long,
        Value::Float(_) => Type::Float, Value::Double(_) => Type::Double, _ => Type::Ref,
    }
}

#[cfg(test)]
mod tests {
    mod io;
    mod records;
    use super::*;

    use crate::runtime::{Action, Handle, Program, State};

    fn builtin(owner: &str, name: &str, desc: &str, mode: Mode) -> Call {
        Call::new(Member { owner: owner.into(), name: name.into(), desc: desc.into() }, mode).unwrap()
    }

    fn program_with(calls: &[&Call]) -> Program {
        Program {
            descriptor: crate::descriptor::Descriptor {
                observer_classes: vec![], observers: vec![],
                info: crate::Info { name: "probe".into(), version: "1".into(), kind: crate::Kind::Fabric },
                display_name: "Probe".into(), description: None, licenses: Default::default(),
                authors: Default::default(), contributors: Default::default(), custom_keys: Default::default(),
                provides: Default::default(), permissions: Default::default(),
                entries: vec![], commands: vec![],
            },
            classes: BTreeMap::new(),
            bindings: calls.iter().map(|call| {
                (call.member.clone(), api::resolve(&call.member, false, call.mode).unwrap())
            }).collect(),
        }
    }

    fn test_run<'a>(program: &'a Program, state: &'a mut State) -> Run<'a> {
        Run { program, state, input: Default::default(), output: Default::default(),
            fuel: 50_000, enabling: false, completing: false }
    }

    #[test]
    fn empty_game_style_is_a_singleton_with_an_exact_field_signature() {
        let mut key = Member { owner: "net/minecraft/class_2583".into(),
            name: "field_24360".into(), desc: "Lnet/minecraft/class_2583;".into() };
        let a = Value::Host(api::constant(&key).unwrap());
        let b = Value::Host(api::constant(&key).unwrap());
        assert_eq!(a.display().unwrap(), "{}");
        assert!(branch(Condition::Refs(true), &mut vec![a, b]).unwrap());
        key.desc = "Ljava/lang/Object;".into();
        assert!(api::constant(&key).is_none());
        let gray = Member { owner: "net/minecraft/class_124".into(),
            name: "field_1080".into(), desc: "Lnet/minecraft/class_124;".into() };
        let value = Value::Host(api::constant(&gray).unwrap());
        assert_eq!(value.display().unwrap(), "§7");
        assert!(branch(Condition::Refs(false), &mut vec![value, Value::Null]).unwrap());
    }

    #[test]
    fn game_style_changes_are_immutable_and_idempotent() {
        use crate::runtime::Handle::{Gray, Style};
        let paint = builtin("net/minecraft/class_2583", "method_10977",
            "(Lnet/minecraft/class_124;)Lnet/minecraft/class_2583;", Mode::Virtual);
        let program = program_with(&[&paint]);
        let mut state = State::default();
        let mut run = test_run(&program, &mut state);
        let base = Value::Host(Style(crate::api::style::Style::empty()));
        let mut apply = |v, color| run.call(&paint, vec![v,color], 0);
        let a = apply(base.clone(), Value::Host(Gray)).unwrap().unwrap();
        let b = apply(base.clone(), Value::Host(Gray)).unwrap().unwrap();
        assert_eq!(a,b);
        assert_eq!(base.display().unwrap(), "{}");
        assert_eq!(a.display().unwrap(), "{color=gray}");
        assert!(branch(Condition::Refs(false), &mut vec![a.clone(), b]).unwrap());
        let same = apply(a.clone(), Value::Host(Gray)).unwrap().unwrap();
        assert!(branch(Condition::Refs(true), &mut vec![a.clone(), same]).unwrap());
        assert_eq!(apply(a, Value::Null).unwrap(), Some(base.clone()));
        assert!(apply(base.clone(), base).is_err());
    }

    #[test]
    fn game_text_style_replaces_in_place_including_aliases() {
        use crate::runtime::Handle::{Gray, Style};
        let literal = builtin("net/minecraft/class_2561", "method_43470",
            "(Ljava/lang/String;)Lnet/minecraft/class_5250;", Mode::Static);
        let paint = builtin("net/minecraft/class_5250", "method_10862",
            "(Lnet/minecraft/class_2583;)Lnet/minecraft/class_5250;", Mode::Virtual);
        let read = builtin("com/mojang/brigadier/Message", "getString", "()Ljava/lang/String;", Mode::Virtual);
        let program = program_with(&[&literal, &paint, &read]);
        let mut state = State::default();
        let mut run = test_run(&program, &mut state);
        let empty = crate::api::style::Style::empty();
        let gray = empty.color(&Value::Host(Gray)).unwrap();
        let italic = empty.italic(&Value::Host(crate::runtime::Handle::BoxedBool(true))).unwrap();
        for (input, plain) in [("xx","literal{xx}"), ("","empty"), ("a}b{c","literal{a}b{c}")] {
            let s = Value::text(input).unwrap();
            let item = run.call(&literal, vec![s.clone()], 0).unwrap().unwrap();
            let alias = item.clone();
            for (style, suffix) in [
                (&gray, "[style={color=gray}]"), (&italic, "[style={italic}]"), (&empty, ""),
            ] {
                let result = run.call(&paint, vec![item.clone(), Value::Host(Style(style.clone()))], 0);
                assert_eq!(result, Ok(Some(alias.clone())));
                assert_eq!(api::stringify(&mut run, &alias, b'L').unwrap(), format!("{plain}{suffix}"));
                assert_eq!(run.call(&read, vec![alias.clone()], 0), Ok(Some(s.clone())));
            }
            assert!(run.call(&paint, vec![item.clone(), s.clone()], 0).is_err());
            assert_eq!(run.call(&paint, vec![item.clone(), Value::Null], 0), Ok(Some(alias.clone())));
            assert!(api::stringify(&mut run, &alias, b'L').is_err());
            assert_eq!(run.call(&read, vec![item], 0), Ok(Some(s)));
        }
    }

    #[test]
    fn game_text_roundtrips_brigadier_messages_and_preserves_distinct_references() {
        let desc = "(Ljava/lang/String;)Lnet/minecraft/class_5250;";
        let owner = "net/minecraft/class_2561";
        let create = builtin(owner, "method_43470", desc, Mode::Static);
        let read = builtin("com/mojang/brigadier/Message", "getString", "()Ljava/lang/String;", Mode::Virtual);
        let program = program_with(&[&create, &read]);
        let mut state = State::default();
        let mut run = test_run(&program, &mut state);
        for s in ["", "a", "b", "Привет 🌸", "%s/%d", "key.translated", "§4red\n42", "[{\"text\":\"q\"}]", "a\0b"] {
            let input = Value::text(s).unwrap();
            let a = run.call(&create, vec![input.clone()], 0).unwrap().unwrap();
            let b = run.call(&create, vec![input.clone()], 0).unwrap().unwrap();
            assert!(api::instance(&run, &a, "com/mojang/brigadier/Message").unwrap());
            assert!(api::instance(&run, &a, owner).unwrap());
            assert!(branch(Condition::Refs(false), &mut vec![a.clone(), b.clone()]).unwrap());
            assert!(branch(Condition::Refs(true), &mut vec![a.clone(), a.clone()]).unwrap());
            assert_eq!(run.call(&read, vec![b], 0), Ok(Some(input.clone())));
            assert_eq!(run.call(&read, vec![a], 0), Ok(Some(input)));
        }
        assert!(run.call(&create, vec![Value::Null], 0).is_err());
        assert!(run.call(&read, vec![Value::text("plain").unwrap()], 0).is_err());
        assert!(api::resolve(&create.member, false, Mode::Virtual).is_none());
        assert!(api::resolve(&read.member, false, Mode::Static).is_none());
        let wrong = builtin(owner, "method_43470", "(Ljava/lang/String;)Ljava/lang/Object;", Mode::Static);
        assert!(api::resolve(&wrong.member, false, Mode::Static).is_none());
    }

    #[test]
    fn array_type_checks_reject_stale_handles_and_return_false_for_live_hosts() {
        for kind in [crate::Kind::Bukkit, crate::Kind::Fabric] {
            let mut program = program_with(&[]);
            program.descriptor.info.kind = kind;
            program.classes.insert("probe/Marker".into(), Class {
                name: "probe/Marker".into(), public: true, form: crate::class::Form::Interface { has_default:false },
                ancestors: vec![], dispatch: Default::default(), parent: "java/lang/Object".into(),
                interfaces: vec![], fields: vec![], methods: vec![],
            });
            let mut state = State::default();
            let mut run = test_run(&program, &mut state);
            let id = run.state.serial;
            let mut snapshots = vec![Handle::Actor(id), Handle::Event(id), Handle::Block(id)];
            if kind == crate::Kind::Fabric {
                snapshots.extend([Handle::Source(id), Handle::Connection(id), Handle::World(id),
                    Handle::BlockState(id), Handle::BlockEntity(id)]);
            }
            let snapshots: Vec<_> = snapshots.into_iter().map(Value::Host).collect();
            for value in &snapshots {
                assert!(api::instance(&run, value, "[I").is_err());
            }
            run.input.actor = Some(crate::Actor { name: "Проба".into(), kind: crate::ActorKind::Player("id".into()), level: 0 });
            run.input.command = "probe".into();
            run.input.block = Some(crate::Block { pos: [1, 2, 3], material: "CHEST".into(), has_entity: true });
            for ty in ["[I", "[Z", "[Ljava/lang/Object;", "[Ljava/lang/CharSequence;", "[Lprobe/Marker;"] {
                for value in &snapshots {
                    assert_eq!(api::instance(&run, value, ty), Ok(false));
                }
                assert_eq!(api::instance(&run, &Value::Host(Handle::Server), ty), Ok(false));
            }
            run.state.serial += 1;
            for value in &snapshots {
                assert!(api::instance(&run, value, "[Ljava/lang/String;").is_err());
                assert!(api::instance(&run, value, "[Lprobe/Marker;").is_err());
            }
        }
    }

    #[test]
    fn clone_through_a_string_array_supertype_preserves_the_allocated_component() -> Result<()> {
        let clone = |owner: &str| builtin(owner, "clone", "()Ljava/lang/Object;", Mode::Virtual);
        for owner in ["java/lang/Object", "java/lang/Cloneable", "java/io/Serializable", "[Ljava/lang/Integer;", "[[I", "[D"] {
            assert!(api::resolve(&clone(owner).member, false, Mode::Virtual).is_none());
        }
        for ty in ["java/lang/String", "java/lang/Object", "java/lang/CharSequence", "java/lang/Comparable",
            "java/io/Serializable", "java/lang/constant/Constable", "java/lang/constant/ConstantDesc"] {
            let call = clone(&format!("[L{ty};"));
            assert!(api::resolve(&call.member, false, Mode::Static).is_none());
            let program = program_with(&[&call]);
            let mut state = State::default();
            let mut run = test_run(&program, &mut state);
            let item = Value::text("пример")?;
            let original = run.state.allocate(Object::StringArray(vec![item.clone()]))?;
            let copy = run.call(&call, vec![original.clone()], 0)?.unwrap();
            assert_ne!(copy, original);
            assert!(api::instance(&run, &copy, "[Ljava/lang/String;")?);
            assert_eq!(array_access(&mut run, &copy, 0, None)?, Some(item.clone()));
            assert!(array_access(&mut run, &copy, 0, Some(original.clone())).is_err());
            assert_eq!(array_access(&mut run, &copy, 0, Some(Value::Null))?, None);
            assert_eq!(array_access(&mut run, &original, 0, None)?, Some(item));
            if ty != "java/lang/Object" {
                let wrong = run.state.allocate(Object::Array(vec![]))?;
                assert!(run.call(&call, vec![wrong], 0).is_err());
            }
        }
        Ok(())
    }

    #[test]
    fn copying_arrays_checks_bounds_types_and_fuel_before_writing() {
        use Value::{Int, Long, Null};
        let call = builtin("java/lang/System", "arraycopy", "(Ljava/lang/Object;ILjava/lang/Object;II)V", Mode::Static);
        let program = program_with(&[&call]);
        let mut state = State::default();
        let initial = Value::text("x").unwrap();
        let s = state.allocate(Object::StringArray(vec![initial.clone(), Null])).unwrap();
        let obj = state.allocate(Object::Array(vec![Null, s.clone()])).unwrap();
        let ints = state.allocate(Object::PrimitiveArray(PrimitiveArray::new(crate::arrays::Primitive::Int, 2).unwrap())).unwrap();
        let mut run = test_run(&program, &mut state);
        for values in [
            vec![s.clone(), Int(-1), s.clone(), Int(0), Int(1)],
            vec![s.clone(), Int(1), s.clone(), Int(0), Int(2)],
            vec![s.clone(), Int(1), s.clone(), Int(i32::MAX), Int(1)],
            vec![s.clone(), Int(0), s.clone(), Int(0), Int(-1)],
            vec![s.clone(), Int(0), ints.clone(), Int(0), Int(0)],
            vec![ints.clone(), Int(0), s.clone(), Int(0), Int(0)],
            vec![s.clone(), Int(0), s.clone(), Int(0), Long(1)],
            vec![Null, Int(0), s.clone(), Int(0), Int(0)],
        ] {
            assert!(run.call(&call, values, 0).is_err());
        }
        let copy = vec![obj, Int(0), s.clone(), Int(0), Int(2)];
        run.fuel = 4 + copy.len() + 1;
        assert!(run.call(&call, copy.clone(), 0).unwrap_err().contains("лимит"));
        assert!(matches!(run.state.get(&s), Ok(Object::StringArray(a)) if a[0] == initial && a[1] == Null));
        run.fuel = 100;
        // null совместим со String, а вторая ссылка указывает на массив.
        assert!(run.call(&call, copy, 0).unwrap_err().contains("тип элемента"));
        assert!(matches!(run.state.get(&s), Ok(Object::StringArray(a)) if a == &[Null, Null]));
        assert_eq!(run.call(&call, vec![s.clone(), Int(2), s, Int(2), Int(0)], 0), Ok(None));
    }

    #[test]
    fn primitive_arrays_are_typed_and_clone_respects_the_heap_limit() {
        use crate::arrays::Primitive::{Byte, Int};
        let mut state = State::default();
        let clone = builtin("[I", "clone", "()Ljava/lang/Object;", Mode::Virtual);
        let copy = builtin("java/util/Arrays", "copyOfRange", "([III)[I", Mode::Static);
        let fill = builtin("java/util/Arrays", "fill", "([IIII)V", Mode::Static);
        let program = program_with(&[&clone, &copy, &fill]);
        let a = state.allocate(Object::PrimitiveArray(PrimitiveArray::new(Int, 2).unwrap())).unwrap();
        let b = state.allocate(Object::PrimitiveArray(PrimitiveArray::new(Byte, 2).unwrap())).unwrap();
        let mut run = test_run(&program, &mut state);
        assert!(run.call(&clone, vec![b.clone()], 0).is_err());
        for (arr, start, end) in [(b, 0, 0), (a.clone(), 1, 0), (a.clone(), -1, 1), (a.clone(), 0, 3)] {
            assert!(run.call(&fill, vec![arr, Value::Int(start), Value::Int(end), Value::Int(5)], 0).is_err());
        }
        for (start,end) in [(3,3), (0,257), (1,0), (-1,0), (0,i32::MAX)] {
            assert!(run.call(&copy, vec![a.clone(), Value::Int(start), Value::Int(end)], 0).is_err());
        }
        assert!(matches!(run.state.get(&a), Ok(Object::PrimitiveArray(array)) if array.data.as_ref() == [0,0]));
        run.state.allocate(Object::Array(vec![Value::Null; crate::runtime::MAX_VALUES - 5])).unwrap();
        assert!(run.call(&clone, vec![a.clone()], 0).unwrap_err().contains("лимит"));
        let one = run.call(&copy, vec![a, Value::Int(2), Value::Int(3)], 0).unwrap().unwrap();
        assert!(matches!(run.state.get(&one), Ok(Object::PrimitiveArray(array)) if array.data.as_ref() == [0]));
    }

    #[test]
    fn utf16_array_ranges_validate_the_destination_and_surrogate_pairs() {
        use Value::Int;
        let to_chars = builtin("java/lang/String", "toCharArray", "()[C", Mode::Virtual);
        let get = builtin("java/lang/String", "getChars", "(II[CI)V", Mode::Virtual);
        let of = builtin("java/lang/String", "valueOf", "([CII)Ljava/lang/String;", Mode::Static);
        let program = program_with(&[&to_chars, &get, &of]);
        let mut state = State::default();
        let mut run = test_run(&program, &mut state);
        let source = Value::text("а🚀я").unwrap();
        let array = run.call(&to_chars, vec![source.clone()], 0).unwrap().unwrap();
        assert!(run.call(&to_chars, vec![Value::text("🚀".repeat(129)).unwrap()], 0).is_err());
        assert!(run.call(&get, vec![source.clone(), Int(0), Int(3), array.clone(), Int(2)], 0).is_err());
        assert!(run.call(&get, vec![source.clone(), Int(3), Int(1), array.clone(), Int(0)], 0).is_err());
        assert!(run.call(&of, vec![array.clone(), Int(1), Int(1)], 0).unwrap_err().contains("суррогат"));
        assert_eq!(run.call(&of, vec![array, Int(0), Int(4)], 0), Ok(Some(source)));
    }

    #[test]
    fn builder_sequences_borrow_text_only_for_char_sequence_calls() {
        let string = |name, desc| builtin("java/lang/String", name, desc, Mode::Virtual);
        let contains = string("contains", "(Ljava/lang/CharSequence;)Z");
        let replace = string("replace", "(Ljava/lang/CharSequence;Ljava/lang/CharSequence;)Ljava/lang/String;");
        let equals = string("equals", "(Ljava/lang/Object;)Z");
        let program = program_with(&[&contains, &replace, &equals]);
        let mut state = State::default();
        let mut run = test_run(&program, &mut state);
        let needle = run.state.allocate(Object::Buffer("a".into())).unwrap();
        let replacement = run.state.allocate(Object::Buffer("X".into())).unwrap();
        let input = Value::text("aba").unwrap();
        assert_eq!(run.call(&contains, vec![input.clone(), needle.clone()], 0), Ok(Some(Value::Int(1))));
        assert_eq!(run.call(&replace, vec![input.clone(), needle.clone(), replacement], 0), Value::text("XbX").map(Some));
        assert_eq!(run.call(&equals, vec![Value::text("a").unwrap(), needle.clone()], 0), Ok(Some(Value::Int(0))));
        let array = run.state.allocate(Object::StringArray(vec![])).unwrap();
        assert!(run.call(&contains, vec![input.clone(), array], 0).is_err());
        let large = run.state.allocate(Object::Buffer("x".repeat(MAX_STRING))).unwrap();
        assert!(run.call(&replace, vec![input.clone(), needle, large.clone()], 0).is_err());
        run.fuel = 16;
        let error = run.call(&contains, vec![input, large], 0).unwrap_err();
        assert!(error.contains("лимит операций"), "{error}");
    }

    #[test]
    fn builder_slice_uses_utf16_and_checks_the_range_before_mutation() {
        let owner = "java/lang/StringBuilder";
        let init = builtin(owner, "<init>", "(I)V", Mode::Special);
        let append = builtin(owner, "append", "(Ljava/lang/CharSequence;II)Ljava/lang/StringBuilder;", Mode::Virtual);
        let len = builtin("java/lang/CharSequence", "length", "()I", Mode::Virtual);
        let program = program_with(&[&init, &append, &len]);
        let mut state = State::default();
        let mut run = test_run(&program, &mut state);
        let builder = run.state.allocate(Object::Buffer(String::new())).unwrap();
        assert!(run.call(&init, vec![builder.clone(), Value::Int(-1)], 0).is_err());
        assert_eq!(run.call(&init, vec![builder.clone(), Value::Int(16)], 0), Ok(None));
        assert_eq!(run.call(&len, vec![builder.clone()], 0), Ok(Some(Value::Int(0))));
        let input = Value::text("a🚀b").unwrap();
        for (start, end) in [(-1, 0), (1, 5), (3, 2), (1, 2), (2, 3)] {
            assert!(run.call(&append, vec![builder.clone(), input.clone(), Value::Int(start), Value::Int(end)], 0).is_err());
        }
        assert_eq!(run.call(&len, vec![builder.clone()], 0), Ok(Some(Value::Int(0))));
        for (s, a, b) in [(input, 1, 3), (builder.clone(), 0, 2), (Value::Null, 1, 3)] {
            assert_eq!(run.call(&append, vec![builder.clone(), s, Value::Int(a), Value::Int(b)], 0),
                Ok(Some(builder.clone())));
        }
        assert_eq!(run.call(&len, vec![builder.clone()], 0), Ok(Some(Value::Int(6))));
        assert!(matches!(run.state.get(&builder).unwrap(), Object::Buffer(s) if s == "🚀🚀ul"));
    }

    #[test]
    fn object_conversion_renders_builders_before_mutation_and_obeys_limits() {
        let value_of = builtin("java/lang/String", "valueOf", "(Ljava/lang/Object;)Ljava/lang/String;", Mode::Static);
        let append = builtin("java/lang/StringBuilder", "append", "(Ljava/lang/Object;)Ljava/lang/StringBuilder;", Mode::Virtual);
        let print = builtin("java/io/PrintStream", "println", "(Ljava/lang/Object;)V", Mode::Virtual);
        let log = builtin("org/slf4j/Logger", "info", "(Ljava/lang/String;Ljava/lang/Object;)V", Mode::Virtual);
        let program = program_with(&[&value_of, &append, &print, &log]);
        let mut state = State::default();
        let mut run = test_run(&program, &mut state);
        let b = run.state.allocate(Object::Buffer("ok".into())).unwrap();
        assert_eq!(run.call(&value_of, vec![b.clone()], 0), Value::text("ok").map(Some));
        assert_eq!(run.call(&append, vec![b.clone(), b.clone()], 0), Ok(Some(b.clone())));
        assert_eq!(run.call(&print, vec![Value::Host(Handle::Print), b.clone()], 0), Ok(None));
        let logger = Value::Host(Handle::Slf4jLogger("probe".into()));
        assert_eq!(run.call(&log, vec![logger, Value::text("a={}").unwrap(), b.clone()], 0), Ok(None));
        assert_eq!(run.output.actions, [Action::Log("okok".into()), Action::Log("a=okok".into())]);
        assert_eq!(api::stringify(&mut run, &Value::Int(1), b'Z').unwrap(), "true");
        assert_eq!(api::stringify(&mut run, &Value::Int(65), b'C').unwrap(), "A");
        let full = run.state.allocate(Object::Buffer("x".repeat(MAX_STRING))).unwrap();
        assert!(run.call(&append, vec![b.clone(), full], 0).is_err());
        assert_eq!(run.call(&value_of, vec![b], 0), Value::text("okok").map(Some));
    }

    #[test]
    fn builder_constructor_and_bound_references_distinguish_null_and_void() {
        use crate::translate::Lambda;

        let owner: Text = "java/lang/StringBuilder".into();
        let init = builtin(&owner, "<init>", "(Ljava/lang/String;)V", Mode::Special);
        let append = builtin(&owner, "append", "(Ljava/lang/String;)Ljava/lang/StringBuilder;", Mode::Virtual);
        let program = program_with(&[&init, &append]);
        let mut state = State::default();
        let mut run = test_run(&program, &mut state);
        let bad = run.new_object(&owner, 0).unwrap();
        assert!(run.call(&init, vec![bad, Value::Null], 0).is_err());
        let builder = run.new_object(&owner, 0).unwrap();
        assert_eq!(run.call(&init, vec![builder.clone(), Value::text("x").unwrap()], 0), Ok(None));

        // Одна ссылка на метод в двух контекстах. В обоих случаях append
        // должен добавить текст "null", но только Function вернёт сам объект.
        for (interface, name, descriptor, expected) in [
            ("java/util/function/Consumer", "accept", "(Ljava/lang/Object;)V", None),
            ("java/util/function/Function", "apply", "(Ljava/lang/Object;)Ljava/lang/Object;", Some(builder.clone())),
        ] {
            let site = Lambda {
                target: append.clone(), interface: interface.into(), name: name.into(),
                descriptor: descriptor.into(), captures: vec![Type::Ref].into(), params: 1,
            };
            let receiver = run.state.allocate(Object::Lambda { site, captured: vec![builder.clone()] }).unwrap();
            let cb = Callback::function(&receiver);
            assert_eq!(run.callback(&cb, vec![Value::Null]), Ok(expected));
            let full = Value::text("a".repeat(MAX_STRING)).unwrap();
            assert!(run.callback(&cb, vec![full]).is_err());
        }
        assert!(matches!(run.state.get(&builder).unwrap(), Object::Buffer(s) if s == "xnullnull"));
    }

    #[test]
    fn array_writes_use_the_allocated_component_type() {
        let program = program_with(&[]);
        let mut state = State::default();
        let mut run = test_run(&program, &mut state);
        let strings = run.state.allocate(Object::StringArray(vec![Value::Null])).unwrap();
        let text = Value::text("пример").unwrap();
        assert_eq!(array_access(&mut run, &strings, 0, Some(text.clone())), Ok(None));
        assert!(array_access(&mut run, &strings, 0, Some(Value::Ref(0))).is_err());
        assert_eq!(array_access(&mut run, &strings, 0, None), Ok(Some(text)));
        assert_eq!(array_access(&mut run, &strings, 0, Some(Value::Null)), Ok(None));
        assert_eq!(array_access(&mut run, &strings, 0, None), Ok(Some(Value::Null)));
        let objects = run.state.allocate(Object::Array(vec![Value::Null])).unwrap();
        assert_eq!(array_access(&mut run, &objects, 0, Some(Value::Ref(1))), Ok(None));
        assert!(array_access(&mut run, &objects, 0, Some(Value::Int(1))).is_err());
        assert!(array_access(&mut run, &objects, usize::MAX, None).is_err());
        assert_eq!(array_access(&mut run, &objects, 0, None), Ok(Some(Value::Ref(1))));
    }

    #[test]
    fn long_locals_invalidate_both_overlapping_positions() {
        let mut locals = vec![Some(Value::Int(7)); 4];
        store_local(&mut locals, 1, Value::Long(-1)).unwrap();
        assert_eq!(locals, [Some(Value::Int(7)), Some(Value::Long(-1)), None, Some(Value::Int(7))]);
        store_local(&mut locals, 2, Value::Long(9)).unwrap();
        assert_eq!(locals, [Some(Value::Int(7)), None, Some(Value::Long(9)), None]);
        store_local(&mut locals, 3, Value::Null).unwrap();
        assert_eq!(locals[2], None);
        assert!(store_local(&mut locals, 3, Value::Long(7)).is_err());
    }

    #[test]
    fn slot_categories_and_reference_checks_are_strict() {
        let mut stack = vec![Value::Int(1), Value::Null, Value::Long(7)];
        pop_two(&mut stack).unwrap();
        assert_eq!(stack.len(), 2);
        pop_two(&mut stack).unwrap();
        assert!(stack.is_empty());
        assert!(pop_two(&mut vec![Value::Long(7), Value::Null]).is_err());
        assert!(pop_one(&mut vec![Value::Long(42)]).is_err());
        let key = Member { owner: "java/lang/String".into(), name: "length".into(), desc: "()I".into() };
        let call = Call::new(key, Mode::Virtual).unwrap();
        for v in [Value::Int(1), Value::Long(1)] {
            assert!(check_call(&call, std::slice::from_ref(&v)).is_err());
            assert!(branch(Condition::Null(true), &mut vec![v.clone()]).is_err());
            assert!(branch(Condition::Refs(false), &mut vec![Value::Null, v]).is_err());
        }
        assert!(check_call(&call, &[Value::Null]).is_err());
        assert!(check_call(&call, &[Value::text("я").unwrap()]).is_ok());
        assert!(branch(Condition::Null(true), &mut vec![Value::Null]).unwrap());
    }

    #[test]
    fn narrow_integer_fields_and_returns_use_the_descriptor() {
        assert_eq!(narrow(Value::Int(2), "()Z"), Value::Int(0));
        assert_eq!(narrow(Value::Int(-1), "Z"), Value::Int(1));
        assert_eq!(narrow(Value::Int(255), "B"), Value::Int(-1));
        assert_eq!(narrow(Value::Int(-1), "()C"), Value::Int(65535));
        assert_eq!(narrow(Value::Int(32768), "S"), Value::Int(-32768));
        assert_eq!(narrow(Value::Int(32768), "I"), Value::Int(32768));
    }

    #[test]
    fn duplicate_preserves_each_category_and_the_insertion_point() {
        use Value::{Int, Long, Null};
        for (slots, top) in [(1, vec![Int(7)]), (2, vec![Int(7), Int(8)]), (2, vec![Long(9)])] {
            for (under, rest) in [(0, vec![]), (1, vec![Null]), (2, vec![Null, Int(3)]), (2, vec![Long(4)])] {
                let mut stack = [vec![Int(0)], rest.clone(), top.clone()].concat();
                duplicate(&mut stack, slots, under).unwrap();
                assert_eq!(stack, [vec![Int(0)], top.clone(), rest, top.clone()].concat());
            }
        }
        for (slots, under, mut stack) in [
            (1, 0, vec![Long(2)]), (2, 0, vec![Long(1), Null]),
            (2, 1, vec![Long(1), Long(2)]), (1, 2, vec![Long(1), Int(2), Int(3)]),
            (2, 2, vec![Null, Long(4)]), (1, 0, vec![]),
        ] {
            let before = stack.clone();
            assert!(duplicate(&mut stack, slots, under).is_err());
            assert_eq!(stack, before);
        }
    }

    #[test]
    fn arithmetic_matches_java_overflow_and_shift_width() {
        assert_eq!(int_math(Math::Add,i32::MAX,1).unwrap(),i32::MIN);
        assert_eq!(int_math(Math::Div,i32::MIN,-1).unwrap(),i32::MIN);
        assert_eq!(int_math(Math::UnsignedShr,-1,33).unwrap(),i32::MAX);
        assert!(int_math(Math::Rem,2,0).is_err());
        assert_eq!(long_math(Math::Add, i64::MAX, 1), Ok(i64::MIN));
        assert_eq!(long_math(Math::Div, i64::MIN, -1), Ok(i64::MIN));
        assert_eq!(long_math(Math::Rem, i64::MIN, -1), Ok(0));
        assert_eq!(long_math(Math::UnsignedShr, -1, 65), Ok(i64::MAX));
        assert_eq!(long_math(Math::Shl, 1, -1), Ok(i64::MIN));
        assert_eq!(long_math(Math::Shr, i64::MIN, -1), Ok(-1));
        assert!(long_math(Math::Div, 1, 0).is_err());
        assert!(long_math(Math::Rem, 1, 0).is_err());
    }
}
