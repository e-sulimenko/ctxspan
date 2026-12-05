import { createUser } from '../src/users';

export async function e2eCreateUser() {
  await createUser({ query: async () => undefined });
}
