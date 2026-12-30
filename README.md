# Forex Terminal

A demo desktop trading terminal for EURUSD, GBPUSD and USDJPY, with a React and Tauri app and a Rust server.

![Tauri 2](https://img.shields.io/badge/Tauri-2-24C8DB?logo=tauri&logoColor=white)
![React 19](https://img.shields.io/badge/React-19-20232A?logo=react)
![TypeScript](https://img.shields.io/badge/TypeScript-strict-3178C6?logo=typescript&logoColor=white)
![Rust](https://img.shields.io/badge/Rust-Axum-000000?logo=rust)
![PostgreSQL 18](https://img.shields.io/badge/PostgreSQL-18-4169E1?logo=postgresql&logoColor=white)

> **Demo only.** All prices are simulated and no real money is involved.

[![Preview of the terminal at three times normal speed](docs/demo.gif)](docs/demo.mp4)

**[Watch the demo video](docs/demo.mp4)** (1.5 minutes, no sound)

[Features](#features) | [Screenshots](#screenshots) | [How it works](#how-it-works) | [Run it](#run-it) | [Tests](#tests) | [Documentation](#documentation)

## Features

- **Live prices** over a WebSocket, with a one-minute candle chart for each symbol
- **Market orders** that show the margin they need before you send them
- **Live P&L**, equity and free margin, updated with every price
- **No double orders.** Each order carries an `Idempotency-Key`, so sending it again after a lost reply is safe
- **Survives a crash.** An order is saved before it is sent. After a restart the server asks what happened to it and never sends it again
- **Reconnects by itself** and loads a fresh snapshot
- **Exact money.** Prices and money are decimals everywhere, never floats
- **Separate accounts.** One user cannot see or close another user's orders and positions
- **One public API.** The app has no private route into the server, and a script can trade without it

## Screenshots

**Two open positions, with live P&L**

![Market watch, GBPUSD chart, order ticket and two open positions](docs/screenshot.png)

| Order filled, with its price on the chart | Login |
|---|---|
| ![A filled EURUSD buy order](docs/order.png) | ![Login screen](docs/login.png) |

## How it works

```mermaid
flowchart TB
    app["Desktop app<br/>React + Tauri"] -->|"REST and WebSocket"| api
    script["place-trade script"] -->|REST| api
    subgraph server["Rust server"]
        api["api"] --> trading["trading<br/>orders, margin, P&L"]
        api --> prices["prices<br/>markup, stale and jump checks"]
        trading --> lp["lp<br/>price simulator"]
        lp --> prices
    end
    trading --> db[("PostgreSQL")]
```

1. The simulator sends raw prices. The server drops old or strange ones, adds a markup and streams the rest to the app.
2. An order is checked against the free margin, saved, and only then sent to the simulator.
3. The fill opens or closes a position. The balance is the sum of a ledger that is only ever added to.

The reasons behind these choices are in the [design notes](docs/design-notes.md).

## Run it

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

## Use

- Click a symbol in the market watch to switch the chart and the order ticket.
- Pick Sell or Buy, set the volume and send. Enter sends the order, Esc clears the ticket.
- The ticket shows the margin an order needs before you send it.
- Close a position from the table at the bottom.

## Trade without the terminal

With the server running, from the main folder:

```
sh scripts/place-trade.sh buy 0.10 EURUSD
powershell -ExecutionPolicy Bypass -File scripts\place-trade.ps1 -Side buy -Volume 0.10 -Symbol EURUSD
```

Both accept an idempotency key as well: the fourth argument, or `-Key`. Sending the same key twice places one order.

## Start again with 10,000.00 USD

```
cd server
cargo run -- reset-demo
```

This deletes the orders, positions, ledger and audit log of both demo accounts.

## Tests

```
cd terminal
pnpm test
pnpm build

cd ../server
cargo test
```

There are 48 server tests and 85 terminal tests. The server tests need `server/.env`. They use temporary tables and leave the demo data alone.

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

## Demo video

[docs/demo.mp4](docs/demo.mp4)

| Time | Scene |
|---|---|
| 0:00 | Login |
| 0:14 | Live prices, and the chart follows the chosen symbol |
| 0:32 | Buy EURUSD and sell GBPUSD, with live P&L and free margin |
| 0:57 | Close a position, and the balance changes |
| 1:02 | Server tests |
| 1:13 | Terminal tests |

## Documentation

| File | Contents |
|---|---|
| [docs/design-notes.md](docs/design-notes.md) | Design decisions and open questions |
| [docs/openapi.json](docs/openapi.json) | The REST API |
| [docs/websocket.md](docs/websocket.md) | The WebSocket messages |
| [docs/demo-script.md](docs/demo-script.md) | What the video shows, and steps to try the crash and the repeated order |

## Project layout

| Path | Contents |
|---|---|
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
