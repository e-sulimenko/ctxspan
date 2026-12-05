const { Kafka } = require('kafkajs');

const region = process.env.USER_REGION;

async function publishUser(user) {
  const producer = new Kafka({ clientId: 'api' }).producer();
  await producer.send({
    topic: 'user.created',
    messages: [{ value: JSON.stringify({ ...user, region }) }],
  });
}

module.exports = { publishUser };
