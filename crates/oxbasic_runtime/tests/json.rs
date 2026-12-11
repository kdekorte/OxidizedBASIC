use oxbasic_runtime::{run_source, Output};

struct Buf(String);

impl Output for Buf {
    fn write(&mut self, text: &str) {
        self.0.push_str(text);
    }
}

fn run(source: &str) -> Result<String, String> {
    let mut output = Buf(String::new());
    run_source(source, &mut output)?;
    Ok(output.0)
}

#[test]
fn parses_and_navigates_deep_json_objects_and_arrays() {
    let output = run(
        r#"
Dim root, company, departments, department, teams, team, lead
root = JsonParse("{""company"":{""departments"":[{""name"":""Engineering"",""teams"":[{""name"":""Platform"",""lead"":{""name"":""Ada""}}]}]}}")
company = JsonGet(root, "company")
departments = JsonGet(company, "departments")
department = JsonAt(departments, 0)
teams = JsonGet(department, "teams")
team = JsonAt(teams, 0)
lead = JsonGet(team, "lead")
Print JsonGet(lead, "name")
Print JsonType(root); JsonType(departments); JsonType(JsonGet(lead, "name"))
"#,
    )
    .unwrap();
    assert_eq!(output, "Ada\nobjectarraystring\n");
}

#[test]
fn reports_json_keys_lengths_and_presence_including_null_values() {
    let output = run(r#"
Dim root, keys, child
root = JsonParse("{""z"":1,""a"":null,""nested"":{""ok"":true}}")
keys = JsonKeys(root)
Print JsonLength(root); JsonLength(keys); JsonHas(root, "a"); JsonHas(root, "A"); JsonHas(root, "missing")
Print JsonAt(keys, 0)
Print JsonAt(keys, 1)
Print JsonAt(keys, 2)
child = JsonGet(root, "a")
Print JsonType(child)
"#)
    .unwrap();
    assert_eq!(output, " 3  3 TrueFalseFalse\na\nnested\nz\nnull\n");
}

#[test]
fn missing_keys_and_out_of_range_indexes_return_null() {
    let output = run(r#"
Dim root, items, missing, outside
root = JsonParse("{""items"":[1]}")
items = JsonGet(root, "items")
missing = JsonGet(root, "absent")
outside = JsonAt(items, 1)
Print IsNull(missing); IsNull(outside); IsNull(JsonAt(items, -1))
"#)
    .unwrap();
    assert_eq!(output, "TrueTrueTrue\n");
}

#[test]
fn json_stringify_round_trips_json_values_and_rejects_basic_empty() {
    let output = run(r#"
Dim value, text
value = JsonParse("{""x"":1,""items"":[true,null,""ok""]}")
text = JsonStringify(value)
Print text
Print JsonStringify(JsonParse(text)) = text
"#)
    .unwrap();
    assert_eq!(output, "{\"items\":[true,null,\"ok\"],\"x\":1}\nTrue\n");
    let error = run("Dim value\nPrint JsonStringify(value)\n").unwrap_err();
    assert!(error.contains("runtime error 13"), "{error}");
    assert_eq!(
        run("Dim value As Currency\nvalue = 1.25\nPrint JsonStringify(value)\n").unwrap(),
        "1.25\n"
    );
}

#[test]
fn json_functions_reject_null_arguments_and_wrong_container_types() {
    for source in [
        "Print JsonGet(Null, \"x\")\n",
        "Print JsonGet(JsonParse(\"{}\"), Null)\n",
        "Print JsonAt(Null, 0)\n",
        "Print JsonAt(JsonParse(\"[]\"), Null)\n",
        "Print JsonHas(Null, \"x\")\n",
        "Print JsonHas(JsonParse(\"{}\"), Null)\n",
        "Print JsonKeys(Null)\n",
        "Print JsonLength(Null)\n",
    ] {
        let error = run(source).unwrap_err();
        assert!(error.contains("runtime error 94"), "{source}: {error}");
    }

    for source in [
        "Print JsonGet(JsonParse(\"[]\"), \"x\")\n",
        "Print JsonGet(JsonParse(\"{}\"), 1)\n",
        "Print JsonAt(JsonParse(\"{}\"), 0)\n",
        "Print JsonAt(JsonParse(\"[1]\"), 0.5)\n",
        "Print JsonHas(JsonParse(\"[]\"), \"x\")\n",
        "Print JsonKeys(JsonParse(\"[]\"))\n",
        "Print JsonLength(1)\n",
        "Print JsonType(Empty)\n",
        "Dim matrix(1, 1)\nPrint JsonAt(matrix, 0)\n",
        "Dim matrix(1, 1)\nPrint JsonLength(matrix)\n",
        "Dim matrix(1, 1)\nPrint JsonStringify(matrix)\n",
    ] {
        let error = run(source).unwrap_err();
        assert!(error.contains("runtime error 13"), "{source}: {error}");
    }
}

#[test]
fn json_array_indexes_are_zero_based_even_with_option_base_one() {
    let output = run(r#"
Option Base 1
Dim values
values = JsonParse("[""first"",""second""]")
Print LBound(values); UBound(values)
Print JsonAt(values, 0)
Print JsonAt(values, 1)
"#)
    .unwrap();
    assert_eq!(output, " 0  1 \nfirst\nsecond\n");
}

#[test]
fn malformed_json_reports_an_argument_error() {
    let error = run("Print JsonParse(\"{bad}\")\n").unwrap_err();
    assert!(error.contains("runtime error 5"), "{error}");
}
