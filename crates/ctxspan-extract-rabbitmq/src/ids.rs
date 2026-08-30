pub fn exchange_id(name: &str) -> String {
  format!("exchange:{name}")
}

pub fn queue_id(name: &str) -> String {
  format!("queue:{name}")
}

pub fn binding_id(exchange: &str, queue: &str, routing_key: &str) -> String {
  format!("binding:{exchange}→{queue}@{routing_key}")
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn ids() {
    assert_eq!(exchange_id("events"), "exchange:events");
    assert_eq!(queue_id("email.send"), "queue:email.send");
    assert_eq!(
      binding_id("events", "email.send", "email.send"),
      "binding:events→email.send@email.send"
    );
    assert_eq!(
      binding_id("events", "email.send", ""),
      "binding:events→email.send@"
    );
  }
}
