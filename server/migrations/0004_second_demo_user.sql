-- Same password as the first demo user
INSERT INTO users (email, password_hash)
SELECT 'demo2@example.com', password_hash FROM users WHERE email = 'demo@example.com';

INSERT INTO accounts (user_id, currency, leverage)
SELECT user_id, 'USD', 100 FROM users WHERE email = 'demo2@example.com';

INSERT INTO ledger (account_id, amount, reason)
SELECT account_id, 10000.00, 'deposit'
FROM accounts JOIN users USING (user_id) WHERE email = 'demo2@example.com';
