export async function setup(ch) {
  await ch.assertExchange("events", "topic");
  await ch.assertQueue("email.send");
  await ch.bindQueue("email.send", "events", "email.send");
}
