use std::{
    collections::BTreeMap,
    io::{self, Write},
};

use serde::Serialize;
use utoipa::OpenApi;
use zedone_core::ApiDoc;

#[derive(Serialize)]
struct DeterministicOpenApi {
    #[serde(flatten)]
    document: utoipa::openapi::OpenApi,
    #[serde(flatten)]
    extensions: BTreeMap<String, serde_json::Value>,
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut document = ApiDoc::openapi();
    let extensions = document
        .extensions
        .take()
        .map(|mut items| items.drain().collect())
        .unwrap_or_default();
    let json = serde_json::to_string_pretty(&DeterministicOpenApi {
        document,
        extensions,
    })?;
    let mut output = io::stdout().lock();
    output.write_all(json.as_bytes())?;
    output.write_all(b"\n")?;
    Ok(())
}
