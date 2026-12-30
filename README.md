# Forex Terminal

A demo desktop trading terminal for EURUSD, GBPUSD and USDJPY. All prices are simulated and no real money is involved.

![The terminal with open positions](docs/screenshot.png)

A React and Tauri terminal talks to a Rust server through a public REST and WebSocket API. The server keeps orders, positions and money in PostgreSQL.

## Run

You need Node, pnpm, Rust and PostgreSQL 18, and on Windows the Visual Studio C++ Build Tools.

### 1. Database

Create a limited user and its own database. `createuser` asks for a password for the new user, then both commands ask for the password of `postgres`. On Windows these programs are in `C:\Program Files\PostgreSQL\18\bin`.

```
createuser -U postgres --pwprompt forex_app
createdb -U postgres --owner forex_app forex_terminal
```

### 2. Server

```
cd server
cp .env.example .env
```

Fill in the password and a secret in `.env`, then start the server. It creates its tables on the first start.

```
cargo run
```

It is ready when it prints `Listening on http://127.0.0.1:8080`. If port 8080 is taken, change `PORT` in `server/.env`, and set `VITE_API_URL` in `terminal/.env` to the same port.

### 3. Terminal

In a second window:

```
cd terminal
pnpm install
pnpm dev
```

Open http://localhost:1420 and log in with `demo@example.com` and `demo-password`. A second account, `demo2@example.com`, has the same password. For the desktop window, run `pnpm tauri dev` instead. Its first run compiles for several minutes.

To build an installer, run `pnpm tauri build`. It ends up in `terminal/src-tauri/target/release/bundle`.

### Trade without the terminal

With the server running, from the main folder:

```
sh scripts/place-trade.sh buy 0.10 EURUSD
powershell -ExecutionPolicy Bypass -File scripts\place-trade.ps1 -Side buy -Volume 0.10 -Symbol EURUSD
```

Both accept an idempotency key as well: the fourth argument, or `-Key`. Sending the same key twice places one order.

### Start again with 10,000.00 USD

```
cd server
cargo run -- reset-demo
```

This deletes the orders, positions, ledger and audit log of both demo accounts.

## Use

- Click a symbol in the market watch to switch the chart and the order ticket.
- Pick Sell or Buy, set the volume and send. Enter sends the order, Esc clears the ticket.
- The ticket shows the margin an order needs before you send it.
- Close a position from the table at the bottom.

## Demo video

`forex-terminal-demo.mp4` (3 minutes, no sound) is sent separately, because videos are not kept in this repo.

| Time | Scene |
|---|---|
| 0:00 | Login |
| 0:14 | Live prices, and the chart follows the chosen symbol |
| 0:32 | Buy EURUSD and sell GBPUSD, with live P&L and free margin |
| 0:57 | Close a position, and the balance changes |
| 1:02 | A trade from a PowerShell script appears in the app |
| 1:11 | The same order sent twice with one `Idempotency-Key` opens one position |
| 1:32 | The server restarts with 4-second fills and is killed in the middle of an order |
| 2:04 | After a restart the app reconnects, and the order is not lost or doubled |
| 2:24 | The endpoints in `docs/openapi.json` |
| 2:33 | Server tests |
| 2:45 | Terminal tests |

## Settings

Copy `terminal/.env.example` to `terminal/.env` to change these.

| Setting | Default | Meaning |
|---|---|---|
| `VITE_USE_MOCK` | `0` | `1` runs the terminal without a server, on a mock inside the frontend |
| `VITE_API_URL` | `http://localhost:8080` | Server address |
| `VITE_STALE_MS` | `2000` | Age at which a price is marked as old |

The server reads `server/.env`.

| Setting | Default | Meaning |
|---|---|---|
| `DATABASE_URL`, `JWT_SECRET`, `PORT` | none | Required |
| `MARKUP_POINTS` | `1` | Points added to each side of the price |
| `MAX_QUOTE_AGE_MS` | `2000` | Older quotes are dropped |
| `MAX_JUMP_PERCENT` | `0.5` | Quotes that jump further are dropped |
| `SIM_FILL_DELAY_MS` | `300` | How long the simulator takes to fill an order |

## Test

```
cd terminal
pnpm test
pnpm build

cd ../server
cargo test
```

The server tests need `server/.env`. They use temporary tables and leave the demo data alone.

## Layout

| Path | Contents |
|---|---|
| `docs/openapi.json`, `docs/websocket.md` | The API contract |
| `docs/design-notes.md` | Design decisions and open questions |
| `docs/demo-script.md` | Script for the demo video |
| `server/src/api` | REST and WebSocket endpoints |
| `server/src/domain` | Order states and money maths |
| `server/src/lp` | Liquidity provider trait and simulator |
| `server/src/prices.rs`, `server/src/trading` | Price rules, orders and positions |
| `server/migrations` | Database tables |
| `terminal/src/api` | Server and mock clients behind one interface |
| `terminal/src/lib` | Money maths, candles and the store |
| `terminal/src/components` | The screens |
| `terminal/src-tauri` | The desktop window |

## Known limits

- Stop loss and take profit are saved with the order but do not close a position.
- Positions are not closed automatically when margin runs out.
- The session is kept in memory, so reloading the terminal asks for a login again.
- Login attempts are not limited, and the server only listens on this computer.
- Candles are kept in memory and start again with the server.
