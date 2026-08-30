import { User } from './user.model';

export class UserService {
  async create() {
    await User.create({ email: 'a@b.c' });
    return User.findAll();
  }
}
