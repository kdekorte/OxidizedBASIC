//! `Short` is a 16-bit whole number: a value stored into it wraps to its low 16
//! bits, it is named `Short` by `TypeName`, and it is 2 bytes in a record.
use oxbasic_runtime::Output;
use oxbasic_runtime::{FileType, Interpreter, Variant};

struct Buf(String);
impl Output for Buf {
    fn write(&mut self, s: &str) {
        self.0.push_str(s);
    }
}

fn run(src: &str) -> String {
    let prog = oxbasic_parser::parse(src).unwrap();
    let mut out = Buf(String::new());
    Interpreter::new(&prog, &mut out).run().unwrap();
    out.0
}

#[test]
fn a_short_stores_and_prints_within_its_range() {
    let out = run("Dim s As Short\ns = 32767\nPrint s\n");
    assert_eq!(out.split_whitespace().collect::<Vec<_>>(), ["32767"]);
}

#[test]
fn a_value_stored_into_a_short_wraps_to_16_bits() {
    // 40000 is 0x9C40: its low 16 bits as a signed Short are -25536
    let out = run("Dim s As Short, n As Long\nn = 40000\ns = n\nPrint s\n");
    assert_eq!(out.split_whitespace().collect::<Vec<_>>(), ["-25536"]);
}

#[test]
fn typename_and_vartype_name_a_short() {
    let out = run("Dim s As Short\nPrint TypeName(s)\nPrint VarType(s)\n");
    assert_eq!(out.split_whitespace().collect::<Vec<_>>(), ["Short", "2"]);
}

#[test]
fn a_short_is_two_bytes_in_a_record() {
    assert_eq!(oxbasic_runtime::fixed_size(&FileType::Short), Some(2));
    let bytes = oxbasic_runtime::encode_value(&FileType::Short, &Variant::Short(-2)).unwrap();
    assert_eq!(bytes, vec![0xFE, 0xFF]);
    let back = oxbasic_runtime::decode_value(&FileType::Short, &bytes, &mut 0).unwrap();
    assert!(matches!(back, Variant::Short(-2)));
}
