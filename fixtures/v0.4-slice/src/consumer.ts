import { KafkaTopics } from './topics';

export async function run(consumer) {
  await consumer.subscribe({ topic: KafkaTopics.UserCreated });
}
