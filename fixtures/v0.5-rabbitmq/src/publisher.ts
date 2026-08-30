export async function publishEmail(ch, body) {
  ch.publish("events", "email.send", body);
}
