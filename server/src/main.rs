// A panic while handling money could leave work half done, so handle every error
#![cfg_attr(not(test), deny(clippy::unwrap_used, clippy::expect_used))]

mod api;
mod config;
mod db;
mod domain;
mod error;
mod lp;
mod prices;

use std::error::Error;
use std::sync::Arc;

use tokio::net::TcpListener;

use crate::api::AppState;
use crate::api::auth::JwtKeys;
use crate::config::Config;
use crate::domain::types::{Instrument, Symbol};
use crate::lp::LiquidityProvider;
use crate::lp::sim::{self, SimulatorLp};
use crate::prices::Prices;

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

    let instruments: Vec<Instrument> = sqlx::query_as("SELECT * FROM instruments")
        .fetch_all(&db)
        .await?;
    let symbols: Vec<Symbol> = instruments.iter().map(|i| i.symbol.clone()).collect();

    let prices = Arc::new(Prices::new(config.price_rules, &instruments));
    for symbol in &symbols {
        prices.add_history(symbol, sim::history(symbol, 120)).await;
    }

    let lp = SimulatorLp::new();
    let (follower, events) = (prices.clone(), lp.events());
    tokio::spawn(async move { follower.follow(events).await });
    lp.connect().await?;
    lp.subscribe(&symbols).await?;
    tracing::info!("Receiving prices from {}", lp.id());

    let state = AppState {
        db,
        jwt: JwtKeys::new(&config.jwt_secret)?,
        prices,
        last_seq: Arc::default(),
    };

    // This machine only: the demo is not meant to be reachable from the network
    let listener = TcpListener::bind(("127.0.0.1", config.port)).await?;
    tracing::info!("Listening on http://{}", listener.local_addr()?);
    axum::serve(listener, api::router(state)).await?;
    Ok(())
}
