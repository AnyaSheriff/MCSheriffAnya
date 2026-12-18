//! Отрицательные пробы на уровне внутренних операций. javac не позволяет
//! записать такие вызовы в обычном моде.
use super::*;
use crate::class::{Field, Signature};

fn key(name: &str, desc: &str) -> Member {
    Member { owner: "probe/Mark".into(), name: name.into(), desc: desc.into() }
}

fn method(name: &str, desc: &str, ops: Vec<Op>) -> Method {
    Method {
        key: key(name,desc), signature: Signature::parse(desc).unwrap(), public: true, static_: false,
        event: None, locals: 3, stack: 3, ops,
    }
}

fn field(write: bool) -> Op {
    Op::Field { key: key("n","I"), static_: false, write }
}

fn program() -> Program {
    let mut p = program_with(&[]);
    let class = Class {
        name: "probe/Mark".into(), parent: crate::class::record::PARENT.into(),
        form: crate::class::Form::Concrete, ancestors: vec![], dispatch: Default::default(), public: true, interfaces: vec!["probe/Tag".into()],
        fields: vec![Field { key: key("n","I"), static_: false, ty: Type::Int, initial: None }],
        methods: vec![
            method("<init>", "(I)V", vec![Op::Load(0,Type::Ref), Op::Load(1,Type::Int),
                field(true), Op::Return(Type::Void)]),
            method("n", "()I", vec![Op::Load(0,Type::Ref), field(false), Op::Return(Type::Int)]),
        ],
    };
    p.classes.insert(class.name.clone(),class);
    p
}

#[test]
fn record_cannot_be_read_before_initialization_or_constructed_twice() {
    let p = program();
    let mut state = State::default();
    let mut run = test_run(&p,&mut state);
    let id = run.new_object(&"probe/Mark".into(),0).unwrap();
    let alias = id.clone();
    assert!(run.named("probe/Mark","n","()I",vec![alias.clone()]).is_err());
    run.named("probe/Mark","<init>","(I)V",vec![id.clone(),Value::Int(7)]).unwrap();
    assert!(run.named("probe/Mark","<init>","(I)V",vec![alias,Value::Int(9)]).is_err());
    assert_eq!(run.named("probe/Mark","n","()I",vec![id]),Ok(Some(Value::Int(7))));
}

#[test]
fn record_failures_leave_the_receiver_unusable_and_other_records_unchanged() {
    let p = program();
    let mut state = State::default();
    let mut run = test_run(&p,&mut state);
    let ready = run.new_object(&"probe/Mark".into(),0).unwrap();
    run.named("probe/Mark","<init>","(I)V",vec![ready.clone(),Value::Int(7)]).unwrap();
    let nested = builtin("probe/Mark","<init>","(I)V",Mode::Special);
    for ops in [
        vec![Op::Return(Type::Void)],
        vec![Op::Load(0,Type::Ref), field(false), Op::Store(1,Type::Int),
            Op::Load(0,Type::Ref), Op::Load(1,Type::Int), field(true), Op::Return(Type::Void)],
        vec![Op::Load(0,Type::Ref), Op::Load(1,Type::Int), field(true),
            Op::Load(0,Type::Ref), Op::Load(1,Type::Int), field(true), Op::Return(Type::Void)],
        vec![Op::Load(2,Type::Ref), Op::Store(0,Type::Ref), Op::Load(0,Type::Ref),
            Op::Load(1,Type::Int), field(true), Op::Return(Type::Void)],
        vec![Op::Load(0,Type::Ref), Op::Load(1,Type::Int), Op::Call(Box::new(nested)),
            Op::Return(Type::Void)],
    ] {
        let id = run.new_object(&"probe/Mark".into(),0).unwrap();
        let bad = method("<init>", "(ILprobe/Mark;)V", ops);
        assert!(run.method(&bad, vec![id.clone(),Value::Int(9),ready.clone()],0).is_err());
        assert!(run.named("probe/Mark","n","()I",vec![id.clone()]).is_err());
        assert!(run.named("probe/Mark","<init>","(I)V",vec![id,Value::Int(9)]).is_err());
        assert_eq!(run.named("probe/Mark","n","()I",vec![ready.clone()]),Ok(Some(Value::Int(7))));
    }
}
