CREATE TABLE users (
    user_id       UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    email         TEXT NOT NULL UNIQUE CHECK (email = lower(email)),
    password_hash TEXT NOT NULL
);

-- Only the SHA-256 of a refresh token is stored, so a leaked table cannot be used to log in.
-- Used tokens stay until they expire: seeing one again means it was copied.
CREATE TABLE refresh_tokens (
    token_hash BYTEA PRIMARY KEY,
    user_id    UUID NOT NULL REFERENCES users,
    expires_at TIMESTAMPTZ NOT NULL,
    used_at    TIMESTAMPTZ
);

-- Demo user only. The password is demo-password.
INSERT INTO users (email, password_hash) VALUES
    ('demo@example.com', '$argon2id$v=19$m=19456,t=2,p=1$5Kfn44twYG2AdA4RxaU97A$4XL4MRRerz6L0s/dh4Sef3h6+DLwhPo8vWyyUEt4trU');
