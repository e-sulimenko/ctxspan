use axum::routing::{get, post};
use axum::Router;

async fn create_user() {
  query("INSERT INTO users (user_id) VALUES ($1)");
}

async fn get_user() {
  query("SELECT user_id FROM public.users WHERE user_id = $1");
}

fn query(_: &str) {}

fn app() -> Router {
  Router::new()
    .route("/api/users", post(create_user))
    .route("/api/users/{id}", get(get_user))
}

fn main() {
  let _ = app;
}
