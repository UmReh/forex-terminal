use std::time::Duration;

use sqlx::postgres::PgPoolOptions;
use sqlx::{Connection, PgConnection, PgPool};
use uuid::Uuid;

pub async fn connect(url: &str) -> Result<PgPool, String> {
    // A single connection first: unlike the pool, it reports why it failed
    let mut first = PgConnection::connect(url)
        .await
        .map_err(|error| format!("Cannot connect to the database: {error}"))?;
    sqlx::migrate!()
        .run(&mut first)
        .await
        .map_err(|error| format!("Cannot update the database tables: {error}"))?;
    first.close().await.ok();

    PgPoolOptions::new()
        .acquire_timeout(Duration::from_secs(5))
        .connect(url)
        .await
        .map_err(|error| format!("Cannot connect to the database: {error}"))
}

// Wipes the trading history of the two demo users, and of nobody else. The ledger and audit log are
// append-only, so the right to change them exists only inside this transaction.
pub async fn reset_demo(db: &PgPool) -> Result<(), sqlx::Error> {
    let mut tx = db.begin().await?;
    let account_ids: Vec<Uuid> = sqlx::query_scalar(
        "SELECT account_id FROM accounts JOIN users USING (user_id)
         WHERE email IN ('demo@example.com', 'demo2@example.com') FOR UPDATE",
    )
    .fetch_all(&mut *tx)
    .await?;

    sqlx::query("GRANT UPDATE, DELETE ON ledger, audit_log TO CURRENT_USER")
        .execute(&mut *tx)
        .await?;
    // Rows that point at others go first
    for step in [
        "DELETE FROM audit_log WHERE order_id IN (SELECT order_id FROM orders WHERE account_id = ANY($1))",
        "DELETE FROM executions WHERE order_id IN (SELECT order_id FROM orders WHERE account_id = ANY($1))",
        "DELETE FROM idempotency_keys WHERE account_id = ANY($1)",
        "DELETE FROM ledger WHERE account_id = ANY($1)",
        "DELETE FROM orders WHERE account_id = ANY($1)",
        "DELETE FROM positions WHERE account_id = ANY($1)",
        "INSERT INTO ledger (account_id, amount, reason) SELECT unnest($1), 10000.00, 'deposit'",
    ] {
        sqlx::query(step)
            .bind(&account_ids)
            .execute(&mut *tx)
            .await?;
    }
    sqlx::query("REVOKE UPDATE, DELETE ON ledger, audit_log FROM CURRENT_USER")
        .execute(&mut *tx)
        .await?;
    tx.commit().await
}

// Puts every table in PostgreSQL's temporary schema, which vanishes with the connection. Tests
// cannot disturb each other or the demo data, and the limited database user is enough.
#[cfg(test)]
pub async fn test_database() -> PgPool {
    use std::str::FromStr;

    use sqlx::postgres::PgConnectOptions;

    dotenvy::dotenv().ok();
    let url = std::env::var("DATABASE_URL").expect("tests need DATABASE_URL, see .env.example");
    let options = PgConnectOptions::from_str(&url)
        .unwrap()
        .options([("search_path", "pg_temp"), ("synchronous_commit", "off")]);
    // Only the connection that made a temporary table can see it, so keep exactly one
    let pool = PgPoolOptions::new()
        .max_connections(1)
        .idle_timeout(None)
        .max_lifetime(None)
        .connect_with(options)
        .await
        .unwrap();
    // The lock is for servers sharing tables. Here it would only make tests wait in line.
    let mut migrator = sqlx::migrate!();
    migrator.set_locking(false);
    migrator.run(&pool).await.unwrap();
    pool
}
