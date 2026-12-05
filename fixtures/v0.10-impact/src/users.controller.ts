@Controller('users')
export class UsersController {
  @Post()
  create(pool: { query: (sql: string) => Promise<unknown> }) {
    return pool.query('INSERT INTO users (user_id) VALUES ($1)');
  }

  @Get(':id')
  findOne(pool: { query: (sql: string) => Promise<unknown> }) {
    return pool.query('SELECT user_id FROM public.users WHERE user_id = $1');
  }
}
