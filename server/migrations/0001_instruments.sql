CREATE TABLE instruments (
    symbol         TEXT PRIMARY KEY,
    base_currency  TEXT NOT NULL,
    quote_currency TEXT NOT NULL,
    digits         INTEGER NOT NULL,
    contract_size  NUMERIC NOT NULL,
    min_volume     NUMERIC NOT NULL,
    max_volume     NUMERIC NOT NULL,
    volume_step    NUMERIC NOT NULL
);

INSERT INTO instruments VALUES
    ('EURUSD', 'EUR', 'USD', 5, 100000, 0.01, 50.00, 0.01),
    ('GBPUSD', 'GBP', 'USD', 5, 100000, 0.01, 50.00, 0.01),
    ('USDJPY', 'USD', 'JPY', 3, 100000, 0.01, 50.00, 0.01);
