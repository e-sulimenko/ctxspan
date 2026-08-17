use axum::routing::{get, post};
use axum::Router;

async fn create_user() {}

async fn get_user() {}

fn app() -> Router {
  Router::new()
    .route("/api/users", post(create_user))
    .route("/api/users/{id}", get(get_user))
}

fn main() {
  let _ = app;
}
