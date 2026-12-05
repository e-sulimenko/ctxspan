export async function listEmails(prisma) {
  return prisma.user.findMany({ select: { email: true } });
}

export async function searchByEmail(prisma) {
  return prisma.user.findMany({ where: { email: { contains: "@" } } });
}

export async function sortUsers(prisma) {
  return prisma.user.findMany({ orderBy: { name: "asc" } });
}

export async function listStatus(prisma) {
  return prisma.user.findMany({ select: { status: true } });
}

export async function createUser(prisma) {
  return prisma.user.create({ data: { email: "a@b.c", name: "A" } });
}

export async function updateEmail(prisma, id, email) {
  return prisma.user.update({ where: { id }, data: { email } });
}

export async function upsertUser(prisma) {
  return prisma.user.upsert({
    where: { id: 1 },
    create: { email: "a@b.c", name: "A" },
    update: { name: "B" },
  });
}

export async function listWithPosts(prisma) {
  return prisma.user.findMany({
    select: { email: true, posts: { select: { title: true } } },
  });
}

export async function listByOr(prisma) {
  return prisma.user.findMany({ where: { OR: [{ email: "a" }, { name: "b" }] } });
}

export async function deleteByEmail(prisma, email) {
  return prisma.user.deleteMany({ where: { email } });
}

// ---- negatives: table edges stay, no column edges ----

export async function dynamicSelect(prisma, fields) {
  return prisma.user.findMany({ select: fields });
}

export async function spreadData(prisma, dto) {
  return prisma.user.create({ data: { ...dto } });
}

export async function computedKey(prisma, key) {
  return prisma.user.create({ data: { [key]: 1 } });
}

export async function unknownField(prisma) {
  return prisma.user.findMany({ select: { nope: true } });
}

export async function undefinedEmail(prisma) {
  return prisma.user.findMany({ where: { email: undefined } });
}

export async function dynamicData(prisma, dto) {
  return prisma.user.create({ data: dto });
}
