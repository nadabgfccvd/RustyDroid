//! Issue #379 (reflection surface): `Class.getMethods`, `getDeclaredMethods`
//! and `getConstructors` allocate `Method`/`Constructor` instances and an
//! array from inside a Rust host call. The result must name exactly the
//! members that Java would return, with correct descriptors.

use rd_dex::Dex;
use rd_testsupport::vm::*;
use rd_vm::{Engine, ObjRef, Value, VmConfig};

const CLS: &str = "LReflTarget;";
const ACC_PRIVATE: u32 = 0x2;
const ACC_CONSTRUCTOR: u32 = 0x10000;

fn engine() -> Engine {
    let mut b = DexBuilder::new();
    let cls = b.class(CLS, "Ljava/lang/Object;");
    let ctor_code = b.code(1, 1, 0, op10x(0x0e));
    b.direct(
        cls,
        "<init>",
        "V",
        vec![],
        ACC_PUBLIC | ACC_CONSTRUCTOR,
        Some(ctor_code),
    );
    for (name, access) in [("a", ACC_PUBLIC), ("b", ACC_PUBLIC), ("c", ACC_PRIVATE)] {
        let code = b.code(1, 1, 0, op10x(0x0e));
        b.r#virtual(cls, name, "V", vec![], access, Some(code));
    }
    let dex = Dex::parse(b.finish()).expect("DEX");
    Engine::new(vec![dex], VmConfig::default())
}

fn class_obj(vm: &mut Engine, desc: &str) -> ObjRef {
    let s = vm.heap.alloc_string(desc.to_string()).expect("alloc name");
    vm.heap
        .alloc_instance(
            "Ljava/lang/Class;".to_string(),
            vec![("class_name".to_string(), Value::Obj(s))],
        )
        .expect("alloc Class")
}

/// Invokes `recv.name()` and returns `(name, descriptor)` for each element.
fn members(vm: &mut Engine, recv: ObjRef, name: &str, sig: &str) -> Vec<(String, String)> {
    let arr = match vm
        .invoke_instance(recv, name, sig, &[])
        .expect("reflect call")
    {
        Value::Obj(a) => a,
        other => panic!("{name} returned {other:?}, expected array"),
    };
    let elems: Vec<ObjRef> = vm
        .heap
        .as_array_elems(arr)
        .expect("array")
        .0
        .iter()
        .map(|v| match v {
            Value::Obj(o) => *o,
            other => panic!("element is not an object: {other:?}"),
        })
        .collect();
    elems
        .into_iter()
        .map(|o| {
            let field = |f: &str| match vm.heap.get_field(o, f).expect(f) {
                Value::Obj(s) => vm.heap.as_str(s).expect("as_str").to_string(),
                other => panic!("{f} is not a string: {other:?}"),
            };
            (field("rd_name"), field("rd_sig"))
        })
        .collect()
}

fn sorted_names(mut v: Vec<(String, String)>) -> Vec<String> {
    v.sort();
    v.into_iter().map(|(n, _)| n).collect()
}

#[test]
fn get_declared_methods_includes_private_members() {
    let mut vm = engine();
    let c = class_obj(&mut vm, CLS);
    let got = members(
        &mut vm,
        c,
        "getDeclaredMethods",
        "()[Ljava/lang/reflect/Method;",
    );
    assert_eq!(sorted_names(got.clone()), vec!["a", "b", "c"]);
    assert!(got.iter().all(|(_, sig)| sig == "()V"), "{got:?}");
}

#[test]
fn get_methods_returns_only_public_members() {
    let mut vm = engine();
    let c = class_obj(&mut vm, CLS);
    let got = members(&mut vm, c, "getMethods", "()[Ljava/lang/reflect/Method;");
    assert_eq!(sorted_names(got), vec!["a", "b"]);
}

#[test]
fn get_constructors_returns_public_init_only() {
    let mut vm = engine();
    let c = class_obj(&mut vm, CLS);
    let got = members(
        &mut vm,
        c,
        "getConstructors",
        "()[Ljava/lang/reflect/Constructor;",
    );
    assert_eq!(got, vec![("<init>".to_string(), "()V".to_string())]);
}

#[test]
fn method_invoke_rejects_wrong_receiver_and_bad_primitive_wrappers() {
    let mut b = DexBuilder::new();
    let cls = b.class(CLS, "Ljava/lang/Object;");
    // int takeInt(int x) { return x; } -> p0 = this, p1 = x; return p1
    let take_int_code = b.code(2, 2, 0, op11x(0x0f, 1));
    b.r#virtual(
        cls,
        "takeInt",
        "I",
        vec!["I"],
        ACC_PUBLIC,
        Some(take_int_code),
    );
    let dex = Dex::parse(b.finish()).expect("DEX");
    let mut vm = Engine::new(vec![dex], VmConfig::default());

    let c = class_obj(&mut vm, CLS);
    let mname = vm.heap.alloc_string("takeInt".to_string()).unwrap();
    let int_cls = class_obj(&mut vm, "I");
    let ptypes = vm
        .heap
        .alloc_array(rd_vm::heap::ElemKind::Obj, 1, "Ljava/lang/Class;")
        .unwrap();
    *vm.heap.array_elems_mut(ptypes).unwrap() = vec![Value::Obj(int_cls)];
    let method = match vm
        .invoke_instance(
            c,
            "getMethod",
            "(Ljava/lang/String;[Ljava/lang/Class;)Ljava/lang/reflect/Method;",
            &[Value::Obj(mname), Value::Obj(ptypes)],
        )
        .expect("getMethod")
    {
        Value::Obj(r) => r,
        other => panic!("expected Method, got {other:?}"),
    };

    let target = vm.heap.alloc_instance(CLS.to_string(), vec![]).unwrap();

    // Valid Integer argument succeeds and returns boxed Integer(7).
    let good_int = vm
        .heap
        .alloc_instance(
            "Ljava/lang/Integer;".to_string(),
            vec![("value".to_string(), Value::Int(7))],
        )
        .unwrap();
    let ok_args = vm
        .heap
        .alloc_array(rd_vm::heap::ElemKind::Obj, 1, "Ljava/lang/Object;")
        .unwrap();
    *vm.heap.array_elems_mut(ok_args).unwrap() = vec![Value::Obj(good_int)];
    let out = vm
        .invoke_instance(
            method,
            "invoke",
            "(Ljava/lang/Object;[Ljava/lang/Object;)Ljava/lang/Object;",
            &[Value::Obj(target), Value::Obj(ok_args)],
        )
        .expect("valid invoke");
    let Value::Obj(boxed) = out else {
        panic!("expected Integer, got {out:?}");
    };
    assert_eq!(vm.heap.get_field(boxed, "value").unwrap(), Value::Int(7));

    // Incompatible receiver (String instead of LReflTarget;) throws IllegalArgumentException.
    let wrong_recv = vm.heap.alloc_string("not target".to_string()).unwrap();
    assert!(matches!(
        vm.invoke_instance(
            method,
            "invoke",
            "(Ljava/lang/Object;[Ljava/lang/Object;)Ljava/lang/Object;",
            &[Value::Obj(wrong_recv), Value::Obj(ok_args)],
        ),
        Err(rd_vm::VmExit::Exception(ref t)) if t.class == "Ljava/lang/IllegalArgumentException;"
    ));

    // Non-wrapper argument (String) for int parameter throws IllegalArgumentException (not 0).
    let str_arg = vm.heap.alloc_string("abc".to_string()).unwrap();
    let bad_args = vm
        .heap
        .alloc_array(rd_vm::heap::ElemKind::Obj, 1, "Ljava/lang/Object;")
        .unwrap();
    *vm.heap.array_elems_mut(bad_args).unwrap() = vec![Value::Obj(str_arg)];
    assert!(matches!(
        vm.invoke_instance(
            method,
            "invoke",
            "(Ljava/lang/Object;[Ljava/lang/Object;)Ljava/lang/Object;",
            &[Value::Obj(target), Value::Obj(bad_args)],
        ),
        Err(rd_vm::VmExit::Exception(ref t)) if t.class == "Ljava/lang/IllegalArgumentException;"
    ));

    // Mismatched wrapper (Boolean) for int parameter throws IllegalArgumentException.
    let bool_arg = vm
        .heap
        .alloc_instance(
            "Ljava/lang/Boolean;".to_string(),
            vec![("value".to_string(), Value::Int(1))],
        )
        .unwrap();
    *vm.heap.array_elems_mut(bad_args).unwrap() = vec![Value::Obj(bool_arg)];
    assert!(matches!(
        vm.invoke_instance(
            method,
            "invoke",
            "(Ljava/lang/Object;[Ljava/lang/Object;)Ljava/lang/Object;",
            &[Value::Obj(target), Value::Obj(bad_args)],
        ),
        Err(rd_vm::VmExit::Exception(ref t)) if t.class == "Ljava/lang/IllegalArgumentException;"
    ));

    // Malformed descriptor on a Method must not panic the host in getParameterCount().
    let bad_m = vm
        .heap
        .alloc_instance("Ljava/lang/reflect/Method;".to_string(), vec![])
        .unwrap();
    for (f, val) in [
        ("rd_decl", CLS),
        ("rd_name", "broken"),
        ("rd_sig", "(Lno_semi"),
    ] {
        let s = vm.heap.alloc_string(val.to_string()).unwrap();
        vm.heap.put_field(bad_m, f, Value::Obj(s)).unwrap();
    }
    assert_eq!(
        vm.invoke_instance(bad_m, "getParameterCount", "()I", &[])
            .expect("malformed sig must not panic"),
        Value::Int(0)
    );
}
