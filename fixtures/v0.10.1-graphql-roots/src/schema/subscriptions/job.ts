import { withFilter } from 'graphql-subscriptions';

export const SUBSCRIPTION_PATH = 'Subscription.job';

export const jobFilter = async (payload: unknown, args: unknown, context: unknown) => true;

export default {
  type: JobSubscription,
  description: 'Jobs subscription',
  subscribe: withFilter(
    () => iterator(),
    jobFilter,
  ),
};
