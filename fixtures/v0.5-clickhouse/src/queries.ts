export async function insertEvent(client, row) {
  await client.insert({
    table: "analytics.events",
    values: [row],
    format: "JSONEachRow",
  });
}

export async function listEvents(client) {
  return client.query({
    query: "SELECT user_id FROM analytics.events",
    format: "JSONEachRow",
  });
}

export class AnalyticsRepo {
  constructor(private _connection) {}

  async listViaMember() {
    return this._connection.query({
      query: "SELECT user_id FROM analytics.events",
      format: "JSONEachRow",
    });
  }

  async createExtra() {
    return this._connection.command({
      query:
        "CREATE TABLE analytics.extra (id UInt32) ENGINE = MergeTree ORDER BY id",
    });
  }
}

export async function skipIdent(client, name, sql) {
  client.insert({ table: name });
  client.query({ query: sql });
}

export async function skipInterp(client, table, schema) {
  client.query({ query: `CREATE TABLE ${table} ${schema}` });
  client.command({ query: `CREATE TABLE ${table} ${schema}` });
}

export async function skipPgCreate(client) {
  client.command({
    query: "CREATE TABLE users (id INT, email TEXT)",
  });
}
