import { deepHandler } from './deep';

export function mountDeep(app: {
  get: (path: string, handler: unknown) => void;
}) {
  app.get('/api/deep', deepHandler);
}
