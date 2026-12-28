use ensambria_event_bus::{jetstream::Context, publish_confirmed};
use serde_json::Value;
use sqlx::{PgPool, types::Json};
use std::{env, error::Error, time::Duration};
use uuid::Uuid;

const MAX_ATTEMPTS: i32 = 12;
const LEASE_SECONDS: i32 = 45;

#[derive(Debug)]
struct ClaimedEvent {
    event_id: Uuid,
    event_type: String,
    aggregate_version: i64,
    payload: Json<Value>,
    attempt_count: i32,
}

pub async fn publish_pending_once(
    pool: &PgPool,
    jetstream: &Context,
    relay_id: &str,
    batch_size: i64,
) -> Result<usize, Box<dyn Error + Send + Sync>> {
    let mut transaction = pool.begin().await?;
    let rows = sqlx::query_as::<_, (Uuid, String, i64, Json<Value>, i32)>(
        "WITH candidates AS (
            SELECT event_id FROM platform_saas_subscriptions.saas_subscription_outbox
             WHERE (status IN ('pending', 'retry_wait') AND available_at <= clock_timestamp())
                OR (status='leased' AND lease_until < clock_timestamp())
             ORDER BY occurred_at, event_id LIMIT $2 FOR UPDATE SKIP LOCKED
         )
         UPDATE platform_saas_subscriptions.saas_subscription_outbox o
            SET status='leased', lease_owner=$1,
                lease_until=clock_timestamp()+make_interval(secs=>$3),
                attempts=o.attempts+1
           FROM candidates c WHERE o.event_id=c.event_id
         RETURNING o.event_id, o.event_type, o.aggregate_version,
                   o.payload, o.attempts",
    )
    .bind(relay_id)
    .bind(batch_size.clamp(1, 100))
    .bind(configured_lease_seconds())
    .fetch_all(&mut *transaction)
    .await?;
    transaction.commit().await?;

    let mut published = 0;
    for row in rows {
        let event = ClaimedEvent {
            event_id: row.0,
            event_type: row.1,
            aggregate_version: row.2,
            payload: row.3,
            attempt_count: row.4,
        };
        let subject = match event.event_type.as_str() {
            "platform.saas-subscription.created.v1" => {
                "ensambria.platform.saas-subscription.created.v1"
            }
            "platform.saas-subscription.changed.v1" => {
                "ensambria.platform.saas-subscription.changed.v1"
            }
            _ => {
                mark_failed(pool, relay_id, event.event_id, event.attempt_count, true).await?;
                continue;
            }
        };
        let bytes = serde_json::to_vec(&event.payload.0)?;
        match publish_confirmed(jetstream, subject, &event.event_id.to_string(), bytes).await {
            Ok(()) => {
                let changed = sqlx::query(
                    "UPDATE platform_saas_subscriptions.saas_subscription_outbox
                        SET status='published', published_at=clock_timestamp(),
                            lease_owner=NULL, lease_until=NULL, last_error_code=NULL
                      WHERE event_id=$1 AND status='leased' AND lease_owner=$2",
                )
                .bind(event.event_id)
                .bind(relay_id)
                .execute(pool)
                .await?
                .rows_affected();
                if changed == 1 {
                    published += 1;
                }
            }
            Err(error) => {
                mark_failed(
                    pool,
                    relay_id,
                    event.event_id,
                    event.attempt_count,
                    event.attempt_count >= MAX_ATTEMPTS,
                )
                .await?;
                tracing::warn!(
                    event_id = %event.event_id,
                    aggregate_version = event.aggregate_version,
                    attempt = event.attempt_count,
                    error = %error,
                    "PLATFORM SaaS subscription Outbox publish failed"
                );
            }
        }
    }
    Ok(published)
}

async fn mark_failed(
    pool: &PgPool,
    relay_id: &str,
    event_id: Uuid,
    attempt_count: i32,
    terminal: bool,
) -> Result<(), Box<dyn Error + Send + Sync>> {
    let base_delay = (1_i64 << attempt_count.min(8)).min(299) as f64;
    let jitter_millis = f64::from(event_id.as_bytes()[0]) * 1000.0 / 255.0;
    let delay_seconds = base_delay + jitter_millis / 1000.0;
    sqlx::query(
        "UPDATE platform_saas_subscriptions.saas_subscription_outbox
            SET status=CASE WHEN $3 THEN 'quarantined' ELSE 'retry_wait' END,
                available_at=clock_timestamp()+make_interval(secs=>$4),
                lease_owner=NULL, lease_until=NULL,
                last_error_code='JETSTREAM_PUBLISH_FAILED'
          WHERE event_id=$1 AND status='leased' AND lease_owner=$2",
    )
    .bind(event_id)
    .bind(relay_id)
    .bind(terminal)
    .bind(delay_seconds)
    .execute(pool)
    .await?;
    Ok(())
}

pub async fn run(
    pool: PgPool,
    jetstream: Context,
    relay_id: String,
) -> Result<(), Box<dyn Error + Send + Sync>> {
    let mut interval = tokio::time::interval(Duration::from_millis(750));
    loop {
        interval.tick().await;
        if let Err(error) = publish_pending_once(&pool, &jetstream, &relay_id, 25).await {
            tracing::error!(error = %error, "PLATFORM SaaS subscription relay iteration failed");
        }
    }
}

fn configured_lease_seconds() -> i32 {
    env::var("PLATFORM_SAAS_SUBSCRIPTION_LEASE_SECONDS")
        .ok()
        .and_then(|value| value.parse::<i32>().ok())
        .filter(|value| (1..=600).contains(value))
        .unwrap_or(LEASE_SECONDS)
}
