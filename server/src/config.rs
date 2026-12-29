use std::env;

pub struct Config {
    pub database_url: String,
    pub port: u16,
    pub jwt_secret: String,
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
        })
    }
}

fn required(name: &str) -> Result<String, String> {
    env::var(name)
        .map_err(|_| format!("{name} is not set. Copy .env.example to .env and fill it in."))
}
