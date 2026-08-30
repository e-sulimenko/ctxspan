import { KafkaTopics } from './topics';

export async function publishUser(producer) {
  await producer.send({ topic: KafkaTopics.UserCreated, messages: [] });
}

export async function skipDynamic(producer, dynamicTopic) {
  await producer.send({ topic: dynamicTopic, messages: [] });
}

export async function skipInterpolated(producer, name) {
  await producer.send({ topic: `user.${name}`, messages: [] });
}
