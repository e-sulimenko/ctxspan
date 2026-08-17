@Resolver()
export class UsersResolver {
  @Query()
  users(pool: { query: (sql: string) => Promise<unknown> }) {
    return pool.query('SELECT user_id FROM public.users');
  }

  @Mutation()
  createUser(pool: { query: (sql: string) => Promise<unknown> }) {
    return pool.query('INSERT INTO users (user_id) VALUES ($1)');
  }
}
