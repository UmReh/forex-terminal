// Compares the API described by the Rust code with docs/openapi.json.

use std::collections::BTreeSet;

use serde_json::{Map, Value, json};
use utoipa::OpenApi;

use super::{auth, candles, health, instruments};

#[derive(OpenApi)]
#[openapi(paths(
    auth::login,
    auth::refresh,
    auth::logout,
    candles::list_candles,
    health::get_health,
    instruments::list_instruments
))]
struct ApiDoc;

// Shrinks with every chunk
const NOT_BUILT_YET: [&str; 6] = [
    "get /account",
    "get /orders",
    "post /orders",
    "get /orders/{order_id}",
    "get /positions",
    "post /positions/{position_id}/close",
];

fn contract() -> Value {
    serde_json::from_str(include_str!("../../../docs/openapi.json")).unwrap()
}

fn code() -> Value {
    serde_json::to_value(ApiDoc::openapi()).unwrap()
}

fn operations(doc: &Value) -> BTreeSet<String> {
    let mut found = BTreeSet::new();
    for (path, methods) in doc["paths"].as_object().unwrap() {
        for method in methods.as_object().unwrap().keys() {
            found.insert(format!("{method} {path}"));
        }
    }
    found
}

// Follows $ref and keeps only what changes the shape: types, fields, required and enum values
fn shape(doc: &Value, value: &Value) -> Value {
    if let Some(reference) = value["$ref"].as_str() {
        return shape(doc, doc.pointer(&reference[1..]).expect(reference));
    }
    let mut kept = Map::new();
    if let Some(kind) = value.get("type") {
        kept.insert("type".into(), sorted(kind));
    }
    for list in ["required", "enum"] {
        if let Some(items) = value.get(list) {
            kept.insert(list.into(), sorted(items));
        }
    }
    if let Some(items) = value.get("items") {
        kept.insert("items".into(), shape(doc, items));
    }
    if let Some(fields) = value["properties"].as_object() {
        let fields = fields
            .iter()
            .map(|(name, field)| (name.clone(), shape(doc, field)));
        kept.insert("properties".into(), fields.collect::<Map<_, _>>().into());
    }
    kept.into()
}

fn sorted(value: &Value) -> Value {
    let mut items = value.as_array().cloned().unwrap_or(vec![value.clone()]);
    items.sort_by_key(Value::to_string);
    items.into()
}

fn operation_shape(doc: &Value, operation: &Value) -> Value {
    let resolve = |value: &Value| match value["$ref"].as_str() {
        Some(reference) => doc.pointer(&reference[1..]).unwrap().clone(),
        None => value.clone(),
    };
    let body = |value: &Value| shape(doc, &value["content"]["application/json"]["schema"]);

    let mut responses = Map::new();
    for (status, response) in operation["responses"].as_object().unwrap() {
        responses.insert(status.clone(), body(&resolve(response)));
    }
    let mut parameters = Vec::new();
    for parameter in operation["parameters"].as_array().into_iter().flatten() {
        let parameter = resolve(parameter);
        parameters.push(json!({
            "name": parameter["name"],
            "in": parameter["in"],
            "required": parameter["required"].as_bool().unwrap_or(false),
            "schema": shape(doc, &parameter["schema"]),
        }));
    }
    json!({
        "request": body(&operation["requestBody"]),
        "parameters": sorted(&parameters.into()),
        "responses": responses,
    })
}

#[test]
fn code_and_contract_have_the_same_endpoints() {
    let mut expected = operations(&contract());
    for operation in NOT_BUILT_YET {
        expected.remove(operation);
    }
    assert_eq!(operations(&code()), expected);
}

#[test]
fn every_endpoint_matches_the_contract() {
    let (contract, code) = (contract(), code());
    for operation in operations(&code) {
        let (method, path) = operation.split_once(' ').unwrap();
        assert_eq!(
            operation_shape(&code, &code["paths"][path][method]),
            operation_shape(&contract, &contract["paths"][path][method]),
            "{operation} differs (left: code, right: contract)"
        );
    }
}
