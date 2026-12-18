use crate::Service;

pub async fn invoke(service: &Service, operation: &str, request: &str, credential: &str) -> String {
    service
        .dispatch_json(operation, request.as_bytes(), credential)
        .await
}

#[cfg(all(target_os = "android", feature = "tauri"))]
#[tauri::command]
pub async fn zedone_command(
    state: tauri::State<'_, Service>,
    invocation: zedone_core::wire::IpcInvocation,
    credential: String,
) -> Result<tauri::ipc::Response, ()> {
    let service = state.inner().clone();
    Ok(tauri::ipc::Response::new(
        service
            .dispatch_json_owned(
                &invocation.operation,
                invocation.request.into_bytes(),
                &credential,
            )
            .await,
    ))
}

#[cfg(all(target_os = "android", feature = "tauri"))]
pub fn tauri_handler<R: tauri::Runtime>()
-> impl Fn(tauri::ipc::Invoke<R>) -> bool + Send + Sync + 'static {
    tauri::generate_handler![zedone_command]
}
