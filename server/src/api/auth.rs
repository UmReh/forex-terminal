use argon2::Argon2;
use argon2::password_hash::PasswordVerifier;
use argon2::password_hash::phc::PasswordHash;
use axum::Json;
use axum::extract::{FromRequestParts, State};
use axum::http::StatusCode;
use axum::http::header::AUTHORIZATION;
use axum::http::request::Parts;
use jsonwebtoken::{DecodingKey, EncodingKey, Header, Validation, get_current_timestamp};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use sqlx::PgConnection;
use utoipa::ToSchema;
use uuid::Uuid;

use super::AppState;
use crate::error::{ApiJson, AppError, ErrorBody};

const ACCESS_TOKEN_SECONDS: u64 = 15 * 60;
// Belongs to no user, see login
const UNKNOWN_USER_HASH: &str = "$argon2id$v=19$m=19456,t=2,p=1$qJkH+lcnKVah2DnHw4Jneg$GsHrBRAJmOLucE4G7FF6m/rPCRC2KNaK4JDhfBhPVOc";

#[derive(Deserialize, ToSchema)]
pub struct LoginRequest {
    email: String,
    password: String,
}

#[derive(Deserialize, ToSchema)]
pub struct RefreshRequest {
    refresh_token: String,
}

#[derive(Serialize, ToSchema)]
pub struct Tokens {
    access_token: String,
    refresh_token: String,
    expires_in: u64,
}

#[derive(Serialize, Deserialize)]
pub struct Claims {
    pub sub: Uuid,
    pub exp: u64,
}

#[derive(Clone)]
pub struct JwtKeys {
    encoding: EncodingKey,
    decoding: DecodingKey,
}

impl JwtKeys {
    pub fn new(secret: &str) -> Result<Self, jsonwebtoken::errors::Error> {
        Ok(Self {
            encoding: EncodingKey::from_secret(secret.as_bytes())?,
            decoding: DecodingKey::from_secret(secret.as_bytes())?,
        })
    }

    fn sign(&self, claims: &Claims) -> Result<String, AppError> {
        jsonwebtoken::encode(&Header::default(), claims, &self.encoding)
            .map_err(|error| AppError::Internal(error.to_string()))
    }

    pub fn verify(&self, token: &str) -> Result<Claims, AppError> {
        let rules = Validation {
            // The default accepts tokens for a minute after they expire
            leeway: 0,
            ..Validation::default()
        };
        jsonwebtoken::decode::<Claims>(token, &self.decoding, &rules)
            .map(|token| token.claims)
            .map_err(|_| AppError::Unauthorized)
    }
}

// A handler that takes an AuthUser only runs for requests with a valid access token
pub struct AuthUser(pub Uuid);

impl FromRequestParts<AppState> for AuthUser {
    type Rejection = AppError;

    async fn from_request_parts(parts: &mut Parts, state: &AppState) -> Result<Self, AppError> {
        let header = parts
            .headers
            .get(AUTHORIZATION)
            .and_then(|value| value.to_str().ok());
        let token = header
            .and_then(|value| value.strip_prefix("Bearer "))
            .ok_or(AppError::Unauthorized)?;
        state.jwt.verify(token).map(|claims| AuthUser(claims.sub))
    }
}

#[utoipa::path(post, path = "/auth/login", request_body = LoginRequest, responses(
    (status = 200, body = Tokens),
    (status = 400, body = ErrorBody),
    (status = 401, body = ErrorBody),
    (status = 500, body = ErrorBody),
))]
pub async fn login(
    State(state): State<AppState>,
    ApiJson(request): ApiJson<LoginRequest>,
) -> Result<Json<Tokens>, AppError> {
    let user: Option<(Uuid, String)> =
        sqlx::query_as("SELECT user_id, password_hash FROM users WHERE email = lower($1)")
            .bind(&request.email)
            .fetch_optional(&state.db)
            .await?;

    // Check a password even for an unknown email. Otherwise a fast reply would reveal
    // which emails have an account.
    let (user_id, hash) = match user {
        Some((user_id, hash)) => (Some(user_id), hash),
        None => (None, UNKNOWN_USER_HASH.to_string()),
    };
    let correct = check_password(request.password, hash).await?;

    match user_id {
        Some(user_id) if correct => {
            let mut db = state.db.acquire().await?;
            issue_tokens(&state.jwt, &mut db, user_id).await.map(Json)
        }
        _ => Err(AppError::InvalidCredentials),
    }
}

#[utoipa::path(post, path = "/auth/refresh", request_body = RefreshRequest, responses(
    (status = 200, body = Tokens),
    (status = 400, body = ErrorBody),
    (status = 401, body = ErrorBody),
    (status = 500, body = ErrorBody),
))]
pub async fn refresh(
    State(state): State<AppState>,
    ApiJson(request): ApiJson<RefreshRequest>,
) -> Result<Json<Tokens>, AppError> {
    let token_hash = hash_token(&request.refresh_token);
    let mut transaction = state.db.begin().await?;

    // One statement, so two requests with the same token cannot both succeed
    let user_id: Option<Uuid> = sqlx::query_scalar(
        "UPDATE refresh_tokens SET used_at = now()
         WHERE token_hash = $1 AND used_at IS NULL AND expires_at > now()
         RETURNING user_id",
    )
    .bind(&token_hash)
    .fetch_optional(&mut *transaction)
    .await?;

    let Some(user_id) = user_id else {
        // A used token that comes back was probably stolen, so end all sessions of its owner
        sqlx::query(
            "DELETE FROM refresh_tokens WHERE user_id =
             (SELECT user_id FROM refresh_tokens WHERE token_hash = $1 AND used_at IS NOT NULL)",
        )
        .bind(&token_hash)
        .execute(&mut *transaction)
        .await?;
        transaction.commit().await?;
        return Err(AppError::Unauthorized);
    };

    let tokens = issue_tokens(&state.jwt, &mut transaction, user_id).await?;
    transaction.commit().await?;
    Ok(Json(tokens))
}

// The access token cannot be taken back, so it keeps working until it expires
#[utoipa::path(post, path = "/auth/logout", request_body = RefreshRequest, responses(
    (status = 204),
    (status = 400, body = ErrorBody),
    (status = 401, body = ErrorBody),
    (status = 500, body = ErrorBody),
))]
pub async fn logout(
    State(state): State<AppState>,
    AuthUser(user_id): AuthUser,
    ApiJson(request): ApiJson<RefreshRequest>,
) -> Result<StatusCode, AppError> {
    sqlx::query("DELETE FROM refresh_tokens WHERE token_hash = $1 AND user_id = $2")
        .bind(hash_token(&request.refresh_token))
        .bind(user_id)
        .execute(&state.db)
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn issue_tokens(
    jwt: &JwtKeys,
    db: &mut PgConnection,
    user_id: Uuid,
) -> Result<Tokens, AppError> {
    let exp = get_current_timestamp() + ACCESS_TOKEN_SECONDS;
    let access_token = jwt.sign(&Claims { sub: user_id, exp })?;
    // Two random UUIDs hold 244 random bits, far too many to guess
    let refresh_token = format!("{}{}", Uuid::new_v4().simple(), Uuid::new_v4().simple());

    sqlx::query("DELETE FROM refresh_tokens WHERE user_id = $1 AND expires_at < now()")
        .bind(user_id)
        .execute(&mut *db)
        .await?;
    sqlx::query("INSERT INTO refresh_tokens VALUES ($1, $2, now() + interval '30 days')")
        .bind(hash_token(&refresh_token))
        .bind(user_id)
        .execute(&mut *db)
        .await?;
    Ok(Tokens {
        access_token,
        refresh_token,
        expires_in: ACCESS_TOKEN_SECONDS,
    })
}

// A fast hash is enough here: unlike a password, the token is random and cannot be guessed
fn hash_token(token: &str) -> Vec<u8> {
    Sha256::digest(token).to_vec()
}

// Argon2 is slow on purpose, so run it where it does not block other requests
async fn check_password(password: String, hash: String) -> Result<bool, AppError> {
    tokio::task::spawn_blocking(move || {
        let hash =
            PasswordHash::new(&hash).map_err(|error| AppError::Internal(error.to_string()))?;
        Ok(Argon2::default()
            .verify_password(password.as_bytes(), &hash)
            .is_ok())
    })
    .await
    .map_err(|error| AppError::Internal(error.to_string()))?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn access_tokens_expire_and_need_our_secret() {
        let keys = JwtKeys::new("one secret, long enough for the check").unwrap();
        let other_keys = JwtKeys::new("another secret, long enough as well").unwrap();
        let sub = Uuid::new_v4();
        let token = |keys: &JwtKeys, exp| keys.sign(&Claims { sub, exp }).unwrap();
        let now = get_current_timestamp();

        assert_eq!(keys.verify(&token(&keys, now + 60)).unwrap().sub, sub);
        assert!(keys.verify(&token(&keys, now - 1)).is_err());
        assert!(keys.verify(&token(&other_keys, now + 60)).is_err());
        assert!(keys.verify("not a token").is_err());
    }
}
