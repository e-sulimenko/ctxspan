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
