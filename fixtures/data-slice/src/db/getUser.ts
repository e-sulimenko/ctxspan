export async function getUser(pool: { query: (sql: string) => Promise<unknown> }) {
  await pool.query('SELECT user_id FROM public.users WHERE user_id = $1');
}
