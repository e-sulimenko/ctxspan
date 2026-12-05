export async function createUser(pool: { query: (sql: string) => Promise<unknown> }) {
  await pool.query('INSERT INTO users (user_id) VALUES ($1)');
}

export async function getUser(pool: { query: (sql: string) => Promise<unknown> }) {
  await pool.query('SELECT user_id FROM public.users WHERE user_id = $1');
}
