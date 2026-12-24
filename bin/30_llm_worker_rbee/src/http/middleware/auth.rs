//! The token check of a worker

use axum::{
    extract::State,
    http::{Request, StatusCode},
    middleware::Next,
    response::{IntoResponse, Response},
    Json,
};
use rbee_jobs::{bearer, same_secret};
use serde_json::json;
use std::sync::Arc;

/// Authentication state
///
/// Holds the expected API token for authentication.
/// This is separate from the backend state to keep concerns separated.
#[derive(Clone)]
pub struct AuthState {
    pub expected_token: String,
}

/// Answers 401 unless the request has the expected token.
pub async fn auth_middleware(
    State(auth_state): State<Arc<AuthState>>,
    req: Request<axum::body::Body>,
    next: Next,
) -> Response {
    let (error, message) = match bearer(req.headers()) {
        Some(token) if same_secret(token, &auth_state.expected_token) => return next.run(req).await,
        Some(_) => ("invalid_token", "The bearer token is not this worker's RBEE_TOKEN."),
        None => ("token_required", "This worker requires RBEE_TOKEN as a bearer token."),
    };
    tracing::warn!("Refused a request: {error}");
    (StatusCode::UNAUTHORIZED, Json(json!({"error": error, "message": message}))).into_response()
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{
        body::Body,
        http::{Request, StatusCode},
        middleware,
        routing::get,
        Router,
    };
    use tower::ServiceExt;

    async fn test_handler() -> &'static str {
        "OK"
    }

    fn create_test_app(expected_token: String) -> Router {
        let auth_state = Arc::new(AuthState { expected_token });

        Router::new()
            .route("/test", get(test_handler))
            .layer(middleware::from_fn_with_state(auth_state.clone(), auth_middleware))
            .with_state(auth_state)
    }

    #[tokio::test]
    async fn test_auth_success() {
        let app = create_test_app("test-token-12345".to_string());

        let response = app
            .oneshot(
                Request::builder()
                    .uri("/test")
                    .header("Authorization", "Bearer test-token-12345")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();

        assert_eq!(response.status(), StatusCode::OK);
    }

    #[tokio::test]
    async fn test_auth_missing_header() {
        let app = create_test_app("test-token-12345".to_string());

        let response = app
            .oneshot(Request::builder().uri("/test").body(Body::empty()).unwrap())
            .await
            .unwrap();

        assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
    }

    #[tokio::test]
    async fn test_auth_invalid_token() {
        let app = create_test_app("correct-token".to_string());

        let response = app
            .oneshot(
                Request::builder()
                    .uri("/test")
                    .header("Authorization", "Bearer wrong-token")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();

        assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
    }

    #[tokio::test]
    async fn test_auth_invalid_format() {
        let app = create_test_app("test-token".to_string());

        let response = app
            .oneshot(
                Request::builder()
                    .uri("/test")
                    .header("Authorization", "Basic test-token")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();

        assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
    }
}
