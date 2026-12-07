//! Version 1 against docs/openapi.yaml: the operations it lists, the query parameters and request body each takes, and
//! the response each gives for a status. The route tests check every answer they receive with `check`, and every body
//! the API accepted with `check_request`.

use std::collections::BTreeSet;
use std::sync::LazyLock;

use reqwest::{Method, StatusCode};
use serde_json::{Value, json};

/// docs/openapi.yaml as JSON.
static SPEC: LazyLock<Value> =
    LazyLock::new(|| yaml_serde::from_str(super::SPEC).expect("docs/openapi.yaml reads as YAML"));

/// The whole document as one resource, so a schema's `$ref`s resolve against it. Each object schema that lists its
/// properties, and says nothing of others, refuses others here, so an answer carries no field the spec leaves out. The
/// members of an `allOf` that extends a schema leave that to the schema holding the `allOf`: an inline member stays
/// open, and a referenced one is read through an open copy under `/x-open`, so the schema stays closed on its own.
const SPEC_URI: &str = "urn:boothdex:openapi";
static SCHEMAS: LazyLock<jsonschema::Registry<'static>> = LazyLock::new(|| {
    let (mut inline, mut referenced) = (BTreeSet::new(), Vec::new());
    each(&SPEC, "", &mut |at, v| {
        for (i, member) in v["allOf"]
            .as_array()
            .filter(|all| all.len() > 1)
            .into_iter()
            .flatten()
            .enumerate()
        {
            let at = format!("{at}/allOf/{i}");
            match member["$ref"].as_str() {
                Some(r) => referenced.push((at, r.trim_start_matches('#').to_owned())),
                None => {
                    inline.insert(at);
                }
            }
        }
    });
    let mut spec = SPEC.clone();
    close(&mut spec, "", &inline);
    for (at, target) in referenced {
        let key = target.trim_start_matches('/').replace('/', ".");
        let mut open = spec
            .pointer(&target)
            .unwrap_or_else(|| panic!("no {target}"))
            .clone();
        open.as_object_mut()
            .map(|schema| schema.remove("unevaluatedProperties"));
        spec["x-open"][&key] = open;
        spec.pointer_mut(&at).unwrap()["$ref"] = json!(format!("#/x-open/{key}"));
    }
    let registry = jsonschema::Registry::new()
        .draft(jsonschema::Draft::Draft202012)
        .add(SPEC_URI, spec);
    registry
        .and_then(|r| r.prepare())
        .expect("the spec's schemas resolve")
});

/// Calls `f` with every value of `v` and its pointer.
fn each(v: &Value, at: &str, f: &mut impl FnMut(&str, &Value)) {
    f(at, v);
    match v {
        Value::Object(map) => map
            .iter()
            .for_each(|(key, v)| each(v, &format!("{at}/{}", token(key)), f)),
        Value::Array(list) => list
            .iter()
            .enumerate()
            .for_each(|(i, v)| each(v, &format!("{at}/{i}"), f)),
        _ => {}
    }
}

fn close(v: &mut Value, at: &str, members: &BTreeSet<String>) {
    match v {
        Value::Object(map) => {
            let lists = map.contains_key("properties")
                && !map.contains_key("additionalProperties")
                && !members.contains(at);
            let extends = map
                .get("allOf")
                .and_then(Value::as_array)
                .is_some_and(|all| all.len() > 1);
            if lists || extends {
                map.insert("unevaluatedProperties".into(), Value::Bool(false));
            }
            map.iter_mut()
                .for_each(|(key, v)| close(v, &format!("{at}/{}", token(key)), members));
        }
        Value::Array(list) => list
            .iter_mut()
            .enumerate()
            .for_each(|(i, v)| close(v, &format!("{at}/{i}"), members)),
        _ => {}
    }
}

/// Each operation the spec lists: method, path template, and whether it reads the session.
pub(super) fn operations() -> Vec<(Method, String, bool)> {
    let mut found = Vec::new();
    for (path, item) in SPEC["paths"].as_object().unwrap() {
        for (method, op) in item
            .as_object()
            .unwrap()
            .iter()
            .filter(|(key, _)| *key != "parameters")
        {
            let secured = op["security"]
                .as_array()
                .is_some_and(|s| s.iter().any(|s| s.get("session").is_some()));
            found.push((
                method.to_uppercase().parse().unwrap(),
                path.clone(),
                secured,
            ));
        }
    }
    assert!(found.len() > 40, "read {} operations", found.len());
    found
}

/// The path template that answers `path`; a literal segment wins over a `{parameter}`.
fn template(method: &Method, path: &str) -> Option<&'static str> {
    let method = method.as_str().to_lowercase();
    let fits = |template: &str| {
        let (mut t, mut p) = (template.split('/'), path.split('/'));
        std::iter::from_fn(|| match (t.next(), p.next()) {
            (None, None) => None,
            (Some(t), Some(p)) => Some(t == p || (t.starts_with('{') && !p.is_empty())),
            _ => Some(false),
        })
        .all(|fit| fit)
    };
    let paths = SPEC["paths"].as_object().unwrap();
    paths
        .iter()
        .filter(|(t, item)| item.get(&method).is_some() && fits(t))
        .min_by_key(|(t, _)| t.matches('{').count())
        .map(|(t, _)| t.as_str())
}

fn resolved(value: &'static Value) -> &'static Value {
    value["$ref"].as_str().map_or(value, |r| {
        SPEC.pointer(r.trim_start_matches('#'))
            .unwrap_or_else(|| panic!("no {r}"))
    })
}

/// The query parameters the spec lists for `method` `path`: its path's and its own.
pub(super) fn query_parameters(method: &Method, path: &str) -> BTreeSet<String> {
    let item = &SPEC["paths"][path];
    let listed = [
        &item["parameters"],
        &item[method.as_str().to_lowercase()]["parameters"],
    ];
    let parameters = listed
        .into_iter()
        .filter_map(Value::as_array)
        .flatten()
        .map(resolved);
    parameters
        .filter(|p| p["in"] == "query")
        .map(|p| p["name"].as_str().unwrap().to_owned())
        .collect()
}

/// A JSON pointer's reference token.
fn token(key: &str) -> String {
    key.replace('~', "~0").replace('/', "~1")
}

/// Panics unless the answer to `method` `path` (relative to `/api/v1`, its query included) is one the spec gives for
/// the operation and `status`: the media type the spec names, and a JSON body of its schema. An error status the
/// operation does not list, or a path no operation serves, must answer a `Problem`, as the spec's conventions say.
pub(crate) fn check(
    method: &Method,
    path: &str,
    status: StatusCode,
    media: Option<&str>,
    body: &str,
) {
    let path = path.split('?').next().unwrap();
    let media = media.map(|m| m.split(';').next().unwrap().trim());
    let at = template(method, path).map(|t| {
        format!(
            "/paths/{}/{}/responses/{}",
            token(t),
            method.as_str().to_lowercase(),
            status.as_str()
        )
    });
    let schema = match at.filter(|at| SPEC.pointer(at).is_some()) {
        Some(at) => {
            let response = SPEC.pointer(&at).unwrap();
            let at = response["$ref"]
                .as_str()
                .map_or(at, |r| r.trim_start_matches('#').to_owned());
            let Some(content) = resolved(response)["content"].as_object() else {
                assert!(
                    body.is_empty(),
                    "{method} {path} {status}: the spec gives no body, the answer has {body}"
                );
                return;
            };
            let media = media.unwrap_or_else(|| {
                panic!("{method} {path} {status}: an answer without a media type")
            });
            assert!(
                content.contains_key(media),
                "{method} {path} {status}: {media}, where the spec gives {:?}",
                content.keys().collect::<Vec<_>>()
            );
            if !media.ends_with("json") {
                return;
            }
            format!("{at}/content/{}/schema", token(media))
        }
        None => {
            assert!(
                status.is_client_error() || status.is_server_error(),
                "{method} {path}: the spec gives no {status}"
            );
            assert_eq!(
                media,
                Some("application/problem+json"),
                "{method} {path} {status}"
            );
            "/components/schemas/Problem".to_owned()
        }
    };
    validate(&schema, body, &format!("{method} {path} {status}"));
}

/// Whether the spec lists a `requestBody` for `method` at the path template `path`.
pub(super) fn takes_body(method: &Method, path: &str) -> bool {
    SPEC["paths"][path][method.as_str().to_lowercase()]
        .get("requestBody")
        .is_some()
}

/// Panics unless a request body the API accepted (`status` a success) is one the operation's `requestBody` takes: the
/// media type it lists, and a JSON body of its schema.
pub(crate) fn check_request(
    method: &Method,
    path: &str,
    status: StatusCode,
    media: &str,
    body: &str,
) {
    let path = path.split('?').next().unwrap();
    let Some(template) = template(method, path).filter(|_| status.is_success()) else {
        return;
    };
    let at = format!(
        "/paths/{}/{}/requestBody",
        token(template),
        method.as_str().to_lowercase()
    );
    let request = SPEC.pointer(&at).unwrap_or_else(|| {
        panic!("{method} {path}: the API accepted a body, where the spec lists no requestBody")
    });
    let content = &resolved(request)["content"];
    let media = media.split(';').next().unwrap().trim();
    assert!(
        content.get(media).is_some(),
        "{method} {path}: sent {media}, where the spec takes {content}"
    );
    validate(
        &format!("{at}/content/{}/schema", token(media)),
        body,
        &format!("{method} {path} request"),
    );
}

/// Panics unless `body` is JSON of the schema at the spec's pointer `schema`.
fn validate(schema: &str, body: &str, what: &str) {
    let reference = format!(
        "{SPEC_URI}#{}",
        schema.replace('{', "%7B").replace('}', "%7D")
    );
    let validator = jsonschema::options()
        .with_registry(&SCHEMAS)
        .should_validate_formats(true)
        .build(&json!({ "$ref": reference }));
    let validator = validator.unwrap_or_else(|e| panic!("{schema}: {e}"));
    let body: Value = serde_json::from_str(body).unwrap_or_else(|e| panic!("{what}: {e}: {body}"));
    let errors: Vec<String> = validator
        .iter_errors(&body)
        .map(|e| format!("{} at {}", e, e.instance_path()))
        .collect();
    assert!(
        errors.is_empty(),
        "{what}, against {schema}:\n{}\n{body}",
        errors.join("\n")
    );
}

/// Axum answers a body it cannot read with 400 (not JSON), 413 (over its default limit of 2 MiB), 415 (no JSON media
/// type) or 422 (JSON of another shape), so each operation that takes a body lists them; a body read as any JSON value
/// cannot get 422.
#[test]
fn each_operation_that_takes_a_body_lists_the_answers_to_an_unreadable_one() {
    let mut missing = Vec::new();
    for (method, path, _) in operations() {
        let op = &SPEC["paths"][&path][method.as_str().to_lowercase()];
        if op.get("requestBody").is_none() {
            continue;
        }
        let any_json = (method.as_str(), path.as_str()) == ("PATCH", "/me/preferences");
        let statuses: &[&str] = if any_json {
            &["400", "413", "415"]
        } else {
            &["400", "413", "415", "422"]
        };
        missing.extend(
            statuses
                .iter()
                .filter(|s| op["responses"].get(**s).is_none())
                .map(|s| format!("{method} {path} {s}")),
        );
    }
    assert!(missing.is_empty(), "{missing:?}");
}
