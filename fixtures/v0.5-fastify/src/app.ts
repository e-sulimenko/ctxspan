export async function health() {}

export async function listUsers() {}

export async function createUser() {}

export async function build(fastify) {
  fastify.get("/health", health);
  fastify.route({ method: "GET", url: "/ready", handler: health });
  await fastify.register(
    async function users(app) {
      app.get("/users", listUsers);
      app.post("/users", createUser);
    },
    { prefix: "/api" },
  );
}
