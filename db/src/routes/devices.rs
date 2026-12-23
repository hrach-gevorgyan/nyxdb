//! `/_devices`: a login per device (`crate::devices`). Only for the admin
//! password, and only from this computer: the answer to a `PUT` holds the
//! device's key, which must not cross the network in the clear. Whoever runs
//! the server hands it over in their own safe way (Offlog: when pairing).

use super::*;

pub(super) async fn list_devices(State(state): State<AppState>) -> Json<Value> {
    let devices: Vec<Value> = state
        .devices
        .list()
        .into_iter()
        .map(|d| {
            let connected = state.registry.is_connected(&d.id);
            let mut row = json!(d);
            row["connected"] = json!(connected);
            row
        })
        .collect();
    Json(json!({ "devices": devices }))
}

/// Adds a device; for one that is there, a new key and the old one's end.
pub(super) async fn put_device(State(state): State<AppState>, Path(id): Path<String>, body: Bytes) -> Result<Response, ApiError> {
    if !crate::devices::valid_id(&id) {
        return Err(ApiError(StatusCode::BAD_REQUEST, "bad_request", "a device id is 1 to 64 letters, digits, - and _"));
    }
    let body: Value = if body.is_empty() {
        json!({})
    } else {
        serde_json::from_slice(&body).map_err(|_| ApiError(StatusCode::BAD_REQUEST, "bad_request", "invalid JSON body"))?
    };
    let name: String = body["name"].as_str().unwrap_or(&id).chars().take(100).collect();
    let key = blocking(|| state.devices.add(&id, &name)).map_err(server_error)?;
    state.registry.close_device(&id);
    Ok((StatusCode::CREATED, Json(json!({"ok": true, "id": id, "key": key}))).into_response())
}

/// Ends a device's login and closes its connections, live feeds included.
pub(super) async fn delete_device(State(state): State<AppState>, Path(id): Path<String>) -> Result<Json<Value>, ApiError> {
    let was_there = blocking(|| state.devices.remove(&id)).map_err(server_error)?;
    state.registry.close_device(&id);
    if was_there { Ok(Json(json!({"ok": true}))) } else { Err(not_found()) }
}
