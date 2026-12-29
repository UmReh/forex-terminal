mod api;
mod config;
mod db;
mod domain;
mod error;

use std::error::Error;

use tokio::net::TcpListener;

use crate::api::AppState;
use crate::api::auth::JwtKeys;
use crate::config::Config;

#[tokio::main]
async fn main() {
    tracing_subscriber::fmt().init();
    if let Err(error) = run().await {
        tracing::error!("{error}");
        std::process::exit(1);
    }
}

async fn run() -> Result<(), Box<dyn Error>> {
    let config = Config::load()?;
    let db = db::connect(&config.database_url).await?;

    let state = AppState {
        db,
        jwt: JwtKeys::new(&config.jwt_secret)?,
    };

    // This machine only: the demo is not meant to be reachable from the network
    let listener = TcpListener::bind(("127.0.0.1", config.port)).await?;
    tracing::info!("Listening on http://{}", listener.local_addr()?);
    axum::serve(listener, api::router(state)).await?;
    Ok(())
}
