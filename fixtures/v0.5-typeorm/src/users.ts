export async function listUsers() {
  return getRepository(User).find();
}

export async function createUser() {
  return getRepository(User).save({ email: "a@b.c" });
}
