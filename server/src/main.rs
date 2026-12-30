// A panic while handling money could leave work half done, so handle every error
#![cfg_attr(not(test), deny(clippy::unwrap_used, clippy::expect_used))]

mod api;
mod config;
mod db;
mod domain;
mod error;
mod lp;
mod prices;
mod trading;

use std::error::Error;
use std::io::ErrorKind;
use std::sync::Arc;
use std::time::Duration;

use tokio::net::TcpListener;
use tokio::time::sleep;

use crate::api::AppState;
use crate::api::auth::JwtKeys;
use crate::config::Config;
use crate::domain::types::{Instrument, Symbol};
use crate::lp::LiquidityProvider;
use crate::lp::sim::{self, SimulatorLp};
use crate::prices::Prices;
use crate::trading::Trading;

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
    match std::env::args().nth(1).as_deref() {
        None => {}
        Some("reset-demo") => {
            db::reset_demo(&db).await?;
            tracing::info!("Both demo accounts reset to 10000.00 USD. Log in again to see it.");
            return Ok(());
        }
        Some(other) => return Err(format!("Unknown command {other}. Try reset-demo.").into()),
    }

    let instruments: Vec<Instrument> = sqlx::query_as("SELECT * FROM instruments")
        .fetch_all(&db)
        .await?;
    let symbols: Vec<Symbol> = instruments.iter().map(|i| i.symbol.clone()).collect();

    let prices = Arc::new(Prices::new(config.price_rules, &instruments));
    for symbol in &symbols {
        prices.add_history(symbol, sim::history(symbol, 120)).await;
    }

    let lp = Arc::new(SimulatorLp::new(config.fill_delay));
    let (follower, events) = (prices.clone(), lp.events());
    tokio::spawn(async move { follower.follow(events).await });
    lp.connect().await?;
    lp.subscribe(&symbols).await?;
    tracing::info!("Receiving prices from {}", lp.id());
    // Open positions cannot be valued without a price. The first ones take about a second.
    while !prices.all_known().await {
        sleep(Duration::from_millis(50)).await;
    }

    let trading = Arc::new(Trading::new(
        db.clone(),
        prices.clone(),
        lp.clone(),
        &instruments,
    ));
    let (follower, watcher, events) = (trading.clone(), trading.clone(), lp.events());
    tokio::spawn(async move { follower.follow(events).await });
    tokio::spawn(async move { watcher.watch().await });

    let state = AppState {
        db,
        jwt: JwtKeys::new(&config.jwt_secret)?,
        prices,
        trading,
        last_seq: Arc::default(),
    };

    let listener = listen(config.port).await?;
    tracing::info!("Listening on http://{}", listener.local_addr()?);
    axum::serve(listener, api::router(state)).await?;
    Ok(())
}

// This machine only: the demo is not meant to be reachable from the network
async fn listen(port: u16) -> Result<TcpListener, String> {
    TcpListener::bind(("127.0.0.1", port))
        .await
        .map_err(|error| match error.kind() {
            ErrorKind::AddrInUse => format!(
                "Port {port} is already in use. Stop the other program or change PORT in server/.env."
            ),
            _ => format!("Cannot listen on port {port}: {error}"),
        })
}
