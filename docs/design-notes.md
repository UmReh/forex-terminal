# Design notes

## Positions use hedging mode

Each filled order opens its own position. A sell does not reduce an existing buy on the same symbol; both stay open until each is closed with `POST /positions/{id}/close`. This keeps every position tied to one opening price, so its P&L is easy to follow. The alternative, netting, keeps one combined position per symbol.

## Reconnecting uses a snapshot, not a replay

After a dropped connection the terminal retries after 1, 2, 4 and up to 30 seconds. It sends the last `seq` it saw, and the server answers with a full snapshot. A snapshot is simpler than a replay and cannot leave a gap. The terminal also reloads candle history, because the snapshot only holds current prices.

## One server crate, split into modules

The assignment suggests several crates. The server is one crate whose modules follow the same lines: `domain`, `lp`, `prices` and `api`. One crate is quicker to build and easier to follow at this size. The modules can become crates later, because `domain` and `lp` do not depend on `api`.

## Sessions use two tokens

The access token is a JWT that lasts 15 minutes. The server checks it without asking the database, so it cannot be taken back early, which is why it is short. The refresh token lasts 30 days, works once, and is stored only as a hash. If a used one comes back, someone probably copied it, so the server ends all of that user's sessions.

## Prices

A liquidity provider sits behind the `LiquidityProvider` trait. The only one today is a simulator, which invents prices and never contacts a market. A real provider would be a second implementation of the trait, with no change to the rest of the server.

`prices.rs` takes the highest bid and lowest ask among providers that are still quoting, then adds our markup to both sides. It drops quotes that are older than 2 seconds, have a bid at or above the ask, or jump more than 0.5% from the last price. The jump rule only compares with a fresh price. After a pause in the feed the new level is accepted, otherwise a real market gap would block a symbol forever.

Candles are kept in memory. The first 120 are invented at startup, so history changes when the server restarts.
