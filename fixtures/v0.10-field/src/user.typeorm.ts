export class UserService {
  constructor(@InjectRepository(User) private users) {}

  async emails() {
    return this.users.find({ select: { email: true } });
  }

  async byEmail(e) {
    return this.users.findOneBy({ email: e });
  }

  async sorted() {
    return this.users.find({ order: { name: "ASC" } });
  }

  async save(u) {
    return this.users.save({ email: "a@b.c", name: "A" });
  }

  async rename(id, n) {
    return this.users.update({ id }, { name: n });
  }

  async dynamic(fields) {
    return this.users.find({ select: fields });
  }
}
