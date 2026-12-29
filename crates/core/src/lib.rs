pub mod access;
pub mod access_commands;
pub mod backup_catalog;
pub mod backups;
pub mod card_history;
pub mod cards;
pub mod cleanup;
pub mod column_positions;
pub mod columns;
pub mod command;
pub mod daily_backup;
pub mod error;
pub mod installation_cleanup;
pub mod installation_setup;
pub mod invitations;
pub mod maintenance;
pub mod ordering;
pub mod pairing;
pub mod placements;
pub mod qr;
pub mod recovery;
pub mod replay;
mod schema_descriptions;
pub mod search;
pub mod snapshots;
pub mod spaces;
pub mod sync;
pub mod tag_assignments;
pub mod tag_deletion;
pub mod tag_names;
pub mod tags;
pub mod text;
pub mod updates;
pub mod wire;

use schema_descriptions::SchemaDescriptions;
use utoipa::OpenApi;

#[derive(OpenApi)]
#[openapi(
    info(title = "ZeDone API"),
    paths(installation_setup::execute_contract, installation_cleanup::execute_contract, updates::execute_contract, maintenance::execute_contract, backup_catalog::forget, backup_catalog::folders, backup_catalog::location, backup_catalog::catalog, backup_catalog::read, backup_catalog::delete, backup_catalog::change, backup_catalog::cleanup, backups::inspect, backups::retry, backups::delete, backups::read, access_commands::inspect, access_commands::revoke,
        access_commands::issue, access_commands::replace, access_commands::list,
        invitations::create, invitations::inspect, invitations::cancel, invitations::list,
        pairing::inspect, pairing::cancel, pairing::list, pairing::confirm, pairing::reject, pairing::unlink,
        sync::inspect, sync::select, sync::pause, sync::catalog, sync::pull, sync::push,
        spaces::create, spaces::read, spaces::list, spaces::rename, snapshots::export, snapshots::import, snapshots::write_upload, snapshots::abort_upload,
        recovery::inspect, recovery::restore, recovery::read_backup, recovery::pause,
        recovery::missing::inspect, recovery::missing::restore,
        spaces::trash, spaces::restore, spaces::resolve_name, spaces::resolve_deletion,
        columns::create, columns::read, columns::list, columns::rename,
        columns::trash, columns::restore, columns::resolve_name, columns::resolve_deletion, ordering::move_column, ordering::move_card,
        placements::inspect, placements::resolve,
        column_positions::inspect, column_positions::resolve,
        cards::create, cards::read, card_history::history, cards::list, cards::edit, cards::resolve_text,
        cards::set_completed, cards::trash, cards::restore, cards::resolve_deletion,
        card_history::begin_editing, card_history::autosave, card_history::finish_editing, card_history::restore_text,
        tags::create, tags::read, tags::list, tags::rename, tags::delete, tags::set_card_tag,
        tag_assignments::inspect, tag_assignments::resolve,
        tag_names::resolve,
        tag_deletion::resolve,
        search::search, cleanup::inspect_trash, cleanup::purge_trash, cleanup::resolve_purge, cleanup::inspect_history, cleanup::clear_history),
    modifiers(&Security, &SchemaDescriptions, &DeliveryPolicy),
    components(schemas(
        error::CommandError,
        replay::StateVersion,
        wire::IpcInvocation,
        pairing::RequestPairing,
        wire::CommandRequest<pairing::RequestPairing>,
        wire::CommandRequest<serde_json::Value>,
        wire::CommandResponse<serde_json::Value>
    ))
)]
pub struct ApiDoc;

pub fn openapi_document() -> serde_json::Value {
    serde_json::to_value(ApiDoc::openapi()).expect("serializable OpenAPI document")
}

struct DeliveryPolicy;
impl utoipa::Modify for DeliveryPolicy {
    fn modify(&self, document: &mut utoipa::openapi::OpenApi) {
        use utoipa::openapi::{
            RefOr,
            schema::{AdditionalProperties, Schema},
        };

        fn seal_one_of_objects(schema: &mut RefOr<Schema>) {
            let RefOr::T(schema) = schema else {
                return;
            };
            match schema {
                Schema::Object(object) => {
                    for property in object.properties.values_mut() {
                        seal_one_of_objects(property);
                    }
                }
                Schema::OneOf(one_of) => {
                    for item in &mut one_of.items {
                        if let RefOr::T(Schema::Object(object)) = item
                            && !object.properties.is_empty()
                            && object.additional_properties.is_none()
                        {
                            object.additional_properties =
                                Some(Box::new(AdditionalProperties::FreeForm(false)));
                        }
                        seal_one_of_objects(item);
                    }
                }
                Schema::AnyOf(any_of) => {
                    for item in &mut any_of.items {
                        seal_one_of_objects(item);
                    }
                }
                Schema::AllOf(all_of) => {
                    for item in &mut all_of.items {
                        seal_one_of_objects(item);
                    }
                }
                Schema::Array(array) => {
                    if let utoipa::openapi::schema::ArrayItems::RefOrSchema(item) = &mut array.items
                    {
                        seal_one_of_objects(item);
                    }
                }
                _ => {}
            }
        }

        if let Some(components) = document.components.as_mut() {
            for schema in components.schemas.values_mut() {
                seal_one_of_objects(schema);
            }
        }

        let mut operations = serde_json::Map::new();
        for path in document.paths.paths.keys() {
            if let Some(operation) = path.strip_prefix("/v1/commands/") {
                let limit = wire::request_limit(operation);
                if limit != wire::MAX_REQUEST_BYTES {
                    operations.insert(operation.to_owned(), serde_json::json!(limit));
                }
            }
        }
        let extensions = document.extensions.get_or_insert_default();
        extensions.insert(
            "x-archive-byte-limit".into(),
            serde_json::json!(snapshots::MAX_ARCHIVE_BYTES),
        );
        extensions.insert(
            "x-archive-upload-chunk-bytes".into(),
            serde_json::json!(snapshots::MAX_ARCHIVE_UPLOAD_CHUNK_BYTES),
        );
        extensions.insert(
            "x-command-response-timeout-ms".into(),
            serde_json::json!(wire::COMMAND_RESPONSE_TIMEOUT_MS),
        );
        extensions.insert(
            "x-request-limits".into(),
            serde_json::json!({
                "default_bytes": wire::MAX_REQUEST_BYTES,
                "operations": operations,
            }),
        );
    }
}

struct Security;
impl utoipa::Modify for Security {
    fn modify(&self, document: &mut utoipa::openapi::OpenApi) {
        use utoipa::openapi::security::{Http, HttpAuthScheme, SecurityScheme};
        document
            .components
            .as_mut()
            .expect("schemas")
            .add_security_scheme(
                "access_key",
                SecurityScheme::Http(Http::new(HttpAuthScheme::Bearer)),
            );
    }
}
