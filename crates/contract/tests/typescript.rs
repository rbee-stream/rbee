//! Keeps frontend/packages/client/src/generated.ts, and the operations in the docs, equal to the types here.
//! After a change: UPDATE_BINDINGS=1 cargo test -p rbee-contract --test typescript

use rbee_contract::*;
use serde::Serialize;
use specta::datatype::{DataType, EnumVariants, FunctionResultVariant};
use specta::{NamedType, TypeCollection};
use specta_typescript::{datatype, BigIntExportBehavior, Typescript};

/// Fails when a file of the repository does not have this text. With `UPDATE_BINDINGS` it gets it.
fn check_file(path: &str, expected: &str) {
    let full = format!("{}/../../{path}", env!("CARGO_MANIFEST_DIR"));
    if std::env::var_os("UPDATE_BINDINGS").is_some() {
        std::fs::write(&full, expected).unwrap();
    }
    assert!(
        std::fs::read_to_string(&full).unwrap_or_default() == expected,
        "{path} is out of date; run: UPDATE_BINDINGS=1 cargo test -p rbee-contract --test typescript"
    );
}

fn constant(name: &str, value: impl Serialize) -> String {
    format!("\nexport const {name} = {} as const\n", serde_json::to_string_pretty(&value).unwrap())
}

#[test]
fn generated_types_are_current() {
    let mut types = TypeCollection::default();
    types
        .register::<Build>()
        .register::<Capabilities>()
        .register::<HiveOperation>()
        .register::<HiveSnapshot>()
        .register::<InstalledWorkers>()
        .register::<JobAccepted>()
        .register::<JobEvent>()
        .register::<ModelList>()
        .register::<PairRequest>()
        .register::<Paired>()
        .register::<QueenSnapshot>()
        .register::<Refusal>()
        .register::<WorkerList>()
        .register::<WorkerSpawned>();
    let mut expected = Typescript::default()
        .header("// Written by crates/contract/tests/typescript.rs. Do not edit.\n")
        .bigint(BigIntExportBehavior::Number)
        .export(&types)
        .unwrap();
    expected += &constant("PROTOCOL", PROTOCOL);
    expected += &constant("PROTOCOL_HEADER", PROTOCOL_HEADER);
    expected += &constant("VERSION_HEADER", VERSION_HEADER);
    expected += &constant("PULSE_MS", PULSE.as_millis() as u64);
    expected += &constant("CANCEL_WAIT_MS", CANCEL_WAIT.as_millis() as u64);
    expected += &constant("QUEEN_PORT", QUEEN_PORT);
    expected += &constant("HIVE_PORT", HIVE_PORT);
    expected += &constant("RELEASED_BUILDS", RELEASED_BUILDS);
    expected += &constant("SUPPORTED_ARCHITECTURES", SUPPORTED_ARCHITECTURES);
    expected += &constant("PREFERRED_QUANTS", PREFERRED_QUANTS);
    expected += &constant("NOT_A_MODEL", NOT_A_MODEL);

    check_file("frontend/packages/client/src/generated.ts", &expected);
}

fn line(docs: &str) -> String {
    docs.lines().map(str::trim).collect::<Vec<_>>().join(" ").trim_end_matches('.').to_string()
}

/// The table of all operations, and the types of their results and of the state
fn operations() -> String {
    let typescript =
        Typescript::default().header("").framework_header("").bigint(BigIntExportBehavior::Number);
    let mut results = TypeCollection::default();
    results
        .register::<InferReport>()
        .register::<InstalledWorkers>()
        .register::<ModelList>()
        .register::<WorkerList>()
        .register::<WorkerSpawned>();
    let result_of = |operation: &str| {
        let is_result = |docs: &str| docs.trim().starts_with(&format!("Result of `{operation}`"));
        let found = results.into_iter().find(|(_, result)| is_result(result.docs()));
        found.map_or("`null`".to_string(), |(_, result)| format!("`{}`", result.name()))
    };

    let mut types = TypeCollection::default();
    let operations = HiveOperation::definition_named_data_type(&mut types);
    let DataType::Enum(operations) = operations.inner else { panic!("the operations are an enum") };
    let mut text =
        "| Operation | Fields | What it does | Result |\n|---|---|---|---|\n".to_string();
    for (operation, variant) in operations.variants() {
        let fields = match variant.inner() {
            EnumVariants::Named(fields) => &fields.fields()[..],
            _ => &[],
        };
        let fields = fields.iter().map(|(name, field)| {
            let ty = FunctionResultVariant::Value(field.ty().unwrap().clone());
            let ty = datatype(&typescript, &ty, &types).unwrap();
            let (optional, ty) = ty.strip_suffix(" | null").map_or(("", &*ty), |ty| ("?", ty));
            let docs = Some(line(field.docs()))
                .filter(|docs| !docs.is_empty())
                .map(|docs| format!(". {docs}"));
            format!("`{name}{optional}: {ty}`{}", docs.unwrap_or_default())
        });
        let fields = fields.collect::<Vec<_>>().join("<br>");
        text += &format!(
            "| `{operation}` | {fields} | {} | {} |\n",
            line(variant.docs()),
            result_of(operation)
        );
    }
    let results = typescript.export(&results).unwrap().replace(" \n", "\n");
    format!("{text}\n```ts\n{}\n```\n", results.trim())
}

#[test]
fn the_operations_in_the_docs_are_current() {
    let path = "frontend/apps/user-docs/app/hive-api/page.md";
    let page =
        std::fs::read_to_string(format!("{}/../../{path}", env!("CARGO_MANIFEST_DIR"))).unwrap();
    let (start, rest) = page.split_once("typescript.rs -->\n").unwrap();
    let (_, end) = rest.split_once("<!-- /operations -->").unwrap();
    check_file(
        path,
        &format!("{start}typescript.rs -->\n\n{}\n<!-- /operations -->{end}", operations()),
    );
}
