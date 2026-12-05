import { createUser } from './users';

export async function specCreateUser() {
  await createUser({ query: async () => undefined });
}
