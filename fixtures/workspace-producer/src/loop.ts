async function run(consumer, producer) {
  await consumer.subscribe({ topic: 'user.updated' });
  await producer.send({ topic: 'user.created', messages: [] });
}

module.exports = { run };
