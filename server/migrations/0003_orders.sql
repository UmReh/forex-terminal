-- Every change to an account's orders or money first locks its row here
CREATE TABLE accounts (
    account_id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    user_id    UUID NOT NULL UNIQUE REFERENCES users,
    currency   TEXT NOT NULL CHECK (currency = 'USD'),
    leverage   INTEGER NOT NULL CHECK (leverage > 0)
);

CREATE TABLE positions (
    position_id UUID PRIMARY KEY,
    account_id  UUID NOT NULL REFERENCES accounts,
    symbol      TEXT NOT NULL REFERENCES instruments,
    side        TEXT NOT NULL CHECK (side IN ('buy', 'sell')),
    volume      NUMERIC NOT NULL CHECK (volume > 0),
    open_price  NUMERIC NOT NULL CHECK (open_price > 0),
    close_price NUMERIC,
    status      TEXT NOT NULL CHECK (status IN ('open', 'closed')),
    opened_at   TIMESTAMPTZ(3) NOT NULL DEFAULT now(),
    closed_at   TIMESTAMPTZ(3)
);
CREATE INDEX ON positions (account_id) WHERE status = 'open';

CREATE TABLE orders (
    order_id            UUID PRIMARY KEY,
    account_id          UUID NOT NULL REFERENCES accounts,
    symbol              TEXT NOT NULL REFERENCES instruments,
    side                TEXT NOT NULL CHECK (side IN ('buy', 'sell')),
    type                TEXT NOT NULL CHECK (type = 'market'),
    volume              NUMERIC NOT NULL CHECK (volume > 0),
    status              TEXT NOT NULL,
    filled_volume       NUMERIC NOT NULL DEFAULT 0.00,
    avg_price           NUMERIC,
    max_slippage_points INTEGER,
    stop_loss           NUMERIC,
    take_profit         NUMERIC,
    closes_position_id  UUID REFERENCES positions,
    created_at          TIMESTAMPTZ(3) NOT NULL DEFAULT now(),
    updated_at          TIMESTAMPTZ(3) NOT NULL DEFAULT now()
);
CREATE INDEX ON orders (account_id, created_at);
-- A position can only be closed once, but may be tried again after a rejection
CREATE UNIQUE INDEX ON orders (closes_position_id) WHERE status NOT IN ('rejected', 'cancelled');

-- lp_price is what the provider charged us, price is what the client got after our markup
CREATE TABLE executions (
    execution_id BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    order_id     UUID NOT NULL REFERENCES orders,
    volume       NUMERIC NOT NULL,
    price        NUMERIC NOT NULL,
    lp_price     NUMERIC NOT NULL,
    executed_at  TIMESTAMPTZ(3) NOT NULL DEFAULT now()
);

CREATE TABLE idempotency_keys (
    account_id UUID NOT NULL REFERENCES accounts,
    key        UUID NOT NULL,
    request    TEXT NOT NULL,
    order_id   UUID NOT NULL REFERENCES orders,
    PRIMARY KEY (account_id, key)
);

-- The balance is the sum of these rows, so there is no second number that could disagree
CREATE TABLE ledger (
    entry_id    BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    account_id  UUID NOT NULL REFERENCES accounts,
    amount      NUMERIC NOT NULL,
    reason      TEXT NOT NULL CHECK (reason IN ('deposit', 'trade')),
    position_id UUID UNIQUE REFERENCES positions,
    created_at  TIMESTAMPTZ(3) NOT NULL DEFAULT now()
);
CREATE INDEX ON ledger (account_id);

CREATE TABLE audit_log (
    entry_id   BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    order_id   UUID NOT NULL REFERENCES orders,
    status     TEXT NOT NULL,
    created_at TIMESTAMPTZ(3) NOT NULL DEFAULT now()
);

-- Append-only: the server itself cannot rewrite history
REVOKE UPDATE, DELETE, TRUNCATE ON ledger, audit_log FROM CURRENT_USER;

INSERT INTO accounts (user_id, currency, leverage)
SELECT user_id, 'USD', 100 FROM users WHERE email = 'demo@example.com';

INSERT INTO ledger (account_id, amount, reason)
SELECT account_id, 10000.00, 'deposit' FROM accounts;
