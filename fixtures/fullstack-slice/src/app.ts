import { createUser, getUser } from './users';

export function mount(app: {
  get: (path: string, handler: unknown) => void;
  post: (path: string, handler: unknown) => void;
}) {
  app.post('/api/users', createUser);
  app.get('/api/users/:id', getUser);
}
