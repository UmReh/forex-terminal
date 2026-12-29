use std::env;

pub struct Config {
    pub database_url: String,
    pub port: u16,
}

impl Config {
    pub fn load() -> Result<Self, String> {
        // A missing .env is fine: the settings may come from real environment variables
        dotenvy::dotenv().ok();
        Ok(Self {
            database_url: required("DATABASE_URL")?,
            port: required("PORT")?
                .parse()
                .map_err(|_| "PORT must be a number from 0 to 65535")?,
        })
    }
}

fn required(name: &str) -> Result<String, String> {
    env::var(name)
        .map_err(|_| format!("{name} is not set. Copy .env.example to .env and fill it in."))
}
