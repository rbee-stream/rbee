//! Keeps frontend/packages/client/src/generated.ts equal to the types here.
//! After a change: UPDATE_BINDINGS=1 cargo test -p rbee-contract --test typescript

use rbee_contract::*;
use serde::Serialize;
use specta_typescript::{BigIntExportBehavior, Typescript};

fn constant(name: &str, value: impl Serialize) -> String {
    format!("\nexport const {name} = {} as const\n", serde_json::to_string_pretty(&value).unwrap())
}

#[test]
fn generated_types_are_current() {
    let mut types = specta::TypeCollection::default();
    types
        .register::<Build>()
        .register::<Capabilities>()
        .register::<HiveOperation>()
        .register::<HiveSnapshot>()
        .register::<InstalledWorkers>()
        .register::<JobAccepted>()
        .register::<JobEvent>()
        .register::<ModelList>()
        .register::<QueenSnapshot>()
        .register::<WorkerList>()
        .register::<WorkerSpawned>();
    let mut expected = Typescript::default()
        .header("// Written by crates/contract/tests/typescript.rs. Do not edit.\n")
        .bigint(BigIntExportBehavior::Number)
        .export(&types)
        .unwrap();
    expected += &constant("QUEEN_PORT", QUEEN_PORT);
    expected += &constant("HIVE_PORT", HIVE_PORT);
    expected += &constant("RELEASED_BUILDS", RELEASED_BUILDS);
    expected += &constant("SUPPORTED_ARCHITECTURES", SUPPORTED_ARCHITECTURES);

    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../frontend/packages/client/src/generated.ts");
    if std::env::var_os("UPDATE_BINDINGS").is_some() {
        std::fs::write(path, &expected).unwrap();
    }
    assert!(
        std::fs::read_to_string(path).unwrap_or_default() == expected,
        "generated.ts is out of date; run: UPDATE_BINDINGS=1 cargo test -p rbee-contract --test typescript"
    );
}
