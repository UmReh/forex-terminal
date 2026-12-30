# Design notes

## The API comes first

The contract in `openapi.json` and `websocket.md` was written before the server. The terminal has no private route into the server, and the `place-trade` scripts use the same API. A mobile app could do the same without server changes. A test compares the server's code with `openapi.json`, so the two cannot drift apart.

## Money is never a float

Prices, volumes and money are decimal strings in the API, `rust_decimal` in the server, `NUMERIC` in the database and `decimal.js` in the terminal. The server refuses a volume sent as a JSON number. The P&L and margin tests in the server and the terminal expect the same numbers.

## Positions use hedging mode

Each filled order opens its own position. A sell does not reduce an existing buy on the same symbol; both stay open until each is closed with `POST /positions/{id}/close`. This keeps every position tied to one opening price, so its P&L is easy to follow. The alternative, netting, keeps one combined position per symbol.

## Reconnecting uses a snapshot, not a replay

After a dropped connection the terminal retries after 1, 2, 4 and up to 30 seconds. It sends the last `seq` it saw, and the server answers with a full snapshot. A snapshot is simpler than a replay and cannot leave a gap. The terminal also reloads candle history, because the snapshot only holds current prices.

## One server crate, split into modules

The assignment suggests several crates. The server is one crate whose modules follow the same lines: `domain`, `lp`, `prices`, `trading` and `api`. One crate is quicker to build and easier to follow at this size. The modules can become crates later, because `domain` and `lp` do not depend on `api`.

## Sessions use two tokens

The access token is a JWT that lasts 15 minutes. The server checks it without asking the database, so it cannot be taken back early, which is why it is short. The refresh token lasts 30 days, works once, and is stored only as a hash. If a used one comes back, someone probably copied it, so the server ends all of that user's sessions. Logging out deletes the refresh token on the server.

The terminal gets new tokens a minute before the old one expires, and reconnects its WebSocket with the new one. If a request still gets a 401, it refreshes once and sends the same request again, with the same `Idempotency-Key`. Requests that fail together share one refresh, because a refresh token used twice would end the session.

## Prices

A liquidity provider sits behind the `LiquidityProvider` trait. The only one today is a simulator, which invents prices and never contacts a market. A real provider would be a second implementation of the trait, with no change to the rest of the server.

`prices.rs` takes the highest bid and lowest ask among providers that are still quoting, then adds our markup to both sides. It drops quotes that are older than 2 seconds, have a bid at or above the ask, or jump more than 0.5% from the last price. The jump rule only compares with a fresh price. After a pause in the feed the new level is accepted, otherwise a real market gap would block a symbol forever.

Candles are kept in memory. The first 120 are invented at startup, so history changes when the server restarts.

## Orders

- **Saved before sending.** An order is stored as `sent` before it goes to the provider. If the server stops in between, the order is still there to check.
- **Never sent twice.** After 5 seconds without an answer an order becomes `unknown`. The server then asks the provider what happened, every second, until it knows. It does not send the order again, because the first one may have filled.
- **Idempotency.** The key is stored with the order in one transaction. The same key and request returns the first order. The same key with a different request is refused.
- **One lock per account.** Every change locks the account row first. Two orders cannot use the same margin, and a position cannot be closed twice. Orders on their way already count against margin, since a filled order cannot be refused.
- **Slippage.** `max_slippage_points` becomes a limit price for the provider, which rejects the order if the market moved further.
- **No stored balance.** The balance is the sum of the `ledger` table. The server's database user may add rows to `ledger` and `audit_log` but not change or delete them. It owns the tables and could give that right back to itself, so this prevents mistakes, not an attacker.

One gap with a real provider: if an order is slow to arrive, the provider may answer "unknown order" while it is still on its way. The server would mark it `rejected`, and a later fill would be refused and only logged. The simulator receives orders at once, so this cannot happen here. A real provider needs a waiting time before "unknown order" counts as final.

Not built yet: `stop_loss` and `take_profit` are saved but do not close a position, partial fills are refused, and there is no stop-out when margin runs out.

## What is simulated

- Prices, candle history and fills come from the simulator. No market is contacted.
- The simulator fills the whole order after a short delay, at its current price. It has no depth, so a large order gets the same price as a small one.
- It forgets its orders when the server stops. An order caught by a restart is therefore reported as never received, and becomes `rejected`. A real provider would remember it, and the same check would find the fill.
- There are two demo users, each with a made-up deposit.

## Open questions

- **Which liquidity provider?** This decides the symbols, the minimum size, whether partial fills happen, and how long an order may stay unanswered. The 5 seconds used here is a guess.
- **Which FIX engine?** Most providers use the FIX protocol. The choice is between a Rust library and a separate process running an established engine such as QuickFIX. Either would sit behind `LiquidityProvider`. It needs stored sequence numbers and a tested reconnect.
- **How are missed fills found?** A daily comparison of our executions with the provider's statement should exist before real money does.
- **Is it allowed in India?** RBI rules limit who may offer forex trading to residents, on which platforms and in which currency pairs. EURUSD, GBPUSD and USDJPY for retail clients may not be allowed in this form. A lawyer has to answer this first. Until then the server should keep a hard block on live trading, separate from any setting a developer can change.
- **Who takes the risk?** Passing every order to a provider and keeping some of them ourselves need different risk checks and different licences.
