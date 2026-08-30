CREATE TABLE IF NOT EXISTS analytics.events
(
    user_id UInt64,
    event String,
    ts DateTime
)
ENGINE = MergeTree()
ORDER BY (user_id, ts);

CREATE MATERIALIZED VIEW analytics.events_daily_mv
ENGINE = SummingMergeTree()
ORDER BY day
AS SELECT
    toDate(ts) AS day,
    count() AS cnt
FROM analytics.events
GROUP BY day;
