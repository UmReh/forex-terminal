use std::time::Duration;

use sqlx::postgres::PgPoolOptions;
use sqlx::{Connection, PgConnection, PgPool};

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
