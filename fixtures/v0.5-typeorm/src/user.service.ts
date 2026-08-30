export class UserService {
  constructor(@InjectRepository(User) private users) {}

  async list() {
    return this.users.find();
  }

  async create() {
    return this.users.save({ email: "a@b.c" });
  }
}
