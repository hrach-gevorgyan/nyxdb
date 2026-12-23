//! Per-request limits applied around the whole router (see `main.rs`).

/// Per-request limits: at most `slots` requests in progress (more wait for
/// a slot), and each answered 408 if it takes longer than `timeout` —
/// including reading its body, so a stalled upload can't hold memory and
/// a slot forever. Authenticated `GET`/`POST .../_changes` is exempt from both
/// (`exempt`): a longpoll legitimately waits (its own `timeout`, default
/// 60 s) and continuous feeds never end.
#[derive(Clone)]
pub struct Limits {
    pub timeout: Option<std::time::Duration>,
    pub slots: std::sync::Arc<tokio::sync::Semaphore>,
    /// Records each request, so background sweeps can wait for idle time.
    pub activity: std::sync::Arc<crate::maintenance::Activity>,
}

/// Whether `request` may skip the request timeout and slot limit: only an
/// authenticated GET or POST (`filter=_doc_ids`) of a `_changes` feed.
/// Before v0.1.8 the path alone decided, so an unauthenticated request
/// named `.../_changes` did too.
pub fn exempt(request: &axum::extract::Request) -> bool {
    matches!(*request.method(), axum::http::Method::GET | axum::http::Method::POST)
        && request.uri().path().ends_with("/_changes")
        && request.extensions().get::<crate::auth::Who>().is_some()
}

pub async fn limit_requests(
    axum::extract::State(limits): axum::extract::State<Limits>,
    request: axum::extract::Request,
    next: axum::middleware::Next,
) -> axum::response::Response {
    use axum::response::IntoResponse;
    limits.activity.touch();
    if exempt(&request) {
        return next.run(request).await;
    }
    let _slot = limits.slots.acquire().await;
    let Some(timeout) = limits.timeout else { return next.run(request).await };
    match tokio::time::timeout(timeout, next.run(request)).await {
        Ok(response) => response,
        Err(_) => (
            axum::http::StatusCode::REQUEST_TIMEOUT,
            axum::Json(serde_json::json!({"error": "request_timeout", "reason": "request took longer than NYXDB_REQUEST_TIMEOUT_SECS"})),
        )
            .into_response(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::auth::Who;

    fn request(method: &str, path: &str, who: Option<Who>) -> axum::extract::Request {
        let mut request = axum::http::Request::builder().method(method).uri(path).body(axum::body::Body::empty()).unwrap();
        if let Some(who) = who {
            request.extensions_mut().insert(who);
        }
        request
    }

    /// Only an authenticated GET or POST of a feed may skip the request timeout
    /// and slot limit; before v0.1.8 any request whose path ended in
    /// `/_changes` did, authenticated or not.
    #[test]
    fn only_authenticated_changes_gets_are_exempt() {
        assert!(exempt(&request("GET", "/db/_changes", Some(Who::Admin))));
        assert!(!exempt(&request("GET", "/db/_changes", None)), "unauthenticated, or a wrong password");
        assert!(exempt(&request("POST", "/db/_changes", Some(Who::Admin))), "filtered feed");
        assert!(!exempt(&request("POST", "/db/_changes", None)), "unauthenticated POST");
        assert!(!exempt(&request("PUT", "/db/_changes", Some(Who::Admin))), "not GET or POST");
        assert!(!exempt(&request("GET", "/db/doc", Some(Who::Admin))), "not a feed");
    }
}
