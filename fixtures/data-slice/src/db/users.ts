import pg from 'pg';

export async function createUser(pool: { query: (sql: string) => Promise<unknown> }) {
  await pool.query('INSERT INTO users (user_id) VALUES ($1)');
}
