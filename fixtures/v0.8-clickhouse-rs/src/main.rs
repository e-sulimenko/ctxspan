use clickhouse::Client;

async fn list_events(client: Client) {
  client
    .query("SELECT user_id FROM analytics.events")
    .fetch_all()
    .await;
}

async fn migrate(client: Client) {
  client
    .query("CREATE TABLE analytics.extra (id UInt64) ENGINE = MergeTree ORDER BY id")
    .execute()
    .await;
}

fn main() {}
