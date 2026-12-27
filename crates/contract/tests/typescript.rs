//! Keeps frontend/packages/client/src/generated.ts, and the operations in the docs, equal to the types here.
//! After a change: UPDATE_BINDINGS=1 cargo test -p rbee-contract --test typescript

use rbee_contract::*;
use serde::Serialize;
use specta::datatype::{DataType, Fields};
use specta::Types;
use specta_typescript::{primitives::reference, Exporter, Typescript};
use specta_util::Remapper;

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

/// Large integers as `number`: none of them is too large for it.
fn with_numbers(types: Types) -> Types {
    Remapper::new().dangerous_bigints_as_number().remap_types(types)
}

#[test]
fn generated_types_are_current() {
    let types = Types::default()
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
        .export(&with_numbers(types), specta_serde::Format)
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
    let results = Types::default()
        .register::<InferReport>()
        .register::<InstalledWorkers>()
        .register::<ModelList>()
        .register::<WorkerList>()
        .register::<WorkerSpawned>();
    let result_of = |operation: &str| {
        let is_result = |docs: &str| docs.trim().starts_with(&format!("Result of `{operation}`"));
        let found = results.iter_sorted().find(|result| is_result(&result.docs));
        found.map_or("`null`".to_string(), |result| format!("`{}`", result.name))
    };

    let types = with_numbers(Types::default().register::<HiveOperation>());
    let types = types.format(&specta_serde::Format).unwrap();
    let operations = types.iter_sorted().find(|named| named.name == "HiveOperation").unwrap();
    let Some(DataType::Enum(operations)) = &operations.ty else {
        panic!("the operations are an enum")
    };
    let mut text =
        "| Operation | Fields | What it does | Result |\n|---|---|---|---|\n".to_string();
    for (operation, variant) in &operations.variants {
        let Fields::Named(fields) = &variant.fields else { panic!("{operation} has no tag") };
        let fields =
            fields.fields.iter().filter(|(name, _)| name != "operation").map(|(name, field)| {
                let ty =
                    reference(&Typescript::default(), &types, field.ty.as_ref().unwrap()).unwrap();
                let (optional, ty) = ty.strip_suffix(" | null").map_or(("", &*ty), |ty| ("?", ty));
                let docs = Some(line(&field.docs))
                    .filter(|docs| !docs.is_empty())
                    .map(|docs| format!(". {docs}"));
                format!("`{name}{optional}: {ty}`{}", docs.unwrap_or_default())
            });
        let fields = fields.collect::<Vec<_>>().join("<br>");
        text += &format!(
            "| `{operation}` | {fields} | {} | {} |\n",
            line(&variant.docs),
            result_of(operation)
        );
    }
    let results = with_numbers(results);
    let plain = Exporter::from(Typescript::default()).framework_prelude("");
    let results = plain.export(&results, specta_serde::Format).unwrap().replace(" \n", "\n");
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
