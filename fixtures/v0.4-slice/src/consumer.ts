export async function run(consumer) {
  await consumer.subscribe({ topic: 'user.created' });
}
