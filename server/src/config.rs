use std::env;
use std::str::FromStr;
use std::time::Duration;

use chrono::TimeDelta;
use rust_decimal::dec;

use crate::prices::Rules;

pub struct Config {
    pub database_url: String,
    pub port: u16,
    pub jwt_secret: String,
    pub price_rules: Rules,
    pub fill_delay: Duration,
}

impl Config {
    pub fn load() -> Result<Self, String> {
        // A missing .env is fine: the settings may come from real environment variables
        dotenvy::dotenv().ok();
        let jwt_secret = required("JWT_SECRET")?;
        // Anyone who guesses the secret can log in as any user
        if jwt_secret.len() < 32 {
            return Err("JWT_SECRET must have at least 32 random characters".into());
        }
        Ok(Self {
            database_url: required("DATABASE_URL")?,
            port: required("PORT")?
                .parse()
                .map_err(|_| "PORT must be a number from 0 to 65535")?,
            jwt_secret,
            price_rules: Rules {
                markup_points: optional("MARKUP_POINTS", 1)?,
                max_age: TimeDelta::milliseconds(optional("MAX_QUOTE_AGE_MS", 2000)?),
                max_jump_percent: optional("MAX_JUMP_PERCENT", dec!(0.5))?,
            },
            fill_delay: Duration::from_millis(optional("SIM_FILL_DELAY_MS", 300)?),
        })
    }
}

fn required(name: &str) -> Result<String, String> {
    env::var(name)
        .map_err(|_| format!("{name} is not set. Copy .env.example to .env and fill it in."))
}

fn optional<T: FromStr>(name: &str, default: T) -> Result<T, String> {
    match env::var(name) {
        Ok(text) => text
            .parse()
            .map_err(|_| format!("{name} has an invalid value")),
        Err(_) => Ok(default),
    }
}
