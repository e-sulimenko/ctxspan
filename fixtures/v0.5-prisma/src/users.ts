export async function listUsers(prisma) {
  return prisma.user.findMany();
}

export async function createUser(prisma) {
  return prisma.user.create({ data: { email: "a@b.c" } });
}
