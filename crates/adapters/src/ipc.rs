use crate::Service;

pub async fn invoke(service: &Service, operation: &str, request: &str, credential: &str) -> String {
    service
        .dispatch_json(operation, request.as_bytes(), credential)
        .await
}
