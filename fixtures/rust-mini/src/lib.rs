mod child;
mod orders;

pub struct LegacyConfig {
  pub enabled: bool,
}

pub fn entry() {
  checkout();
  orders::process();
}

fn checkout() {
  create_user();
}

fn create_user() {
  save_user();
}

fn save_user() {}

fn a() {
  b();
}

fn b() {}

fn via_import() {
  use crate::child::helper;
  helper();
}

fn via_explicit() {
  crate::child::explicit();
}

fn negative_external() {
  std::mem::drop(1);
}

struct S;

impl S {
  fn m(&self) {}
}

fn negative_method() {
  S.m();
}
