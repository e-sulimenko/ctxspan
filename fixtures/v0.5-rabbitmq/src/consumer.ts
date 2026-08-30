export async function listenEmail(ch) {
  await ch.consume("email.send", (_msg) => {});
}
