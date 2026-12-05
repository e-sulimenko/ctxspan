const { Kafka } = require('kafkajs');

const region = process.env.USER_REGION;
const port = process.env.PORT;

async function handleUser(message) {
  await fetch('/api/users', {
    method: 'POST',
    body: JSON.stringify({ region, port, value: message.value }),
  });
}

async function run(consumer) {
  await consumer.subscribe({ topic: 'user.created' });
  await consumer.run({ eachMessage: handleUser });
}

module.exports = { run, handleUser };
