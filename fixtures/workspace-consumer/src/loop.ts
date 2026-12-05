async function run(consumer, producer) {
  await consumer.subscribe({ topic: 'user.created' });
  await producer.send({ topic: 'user.updated', messages: [] });
  await fetch('/api/users', { method: 'POST' });
}

module.exports = { run };
