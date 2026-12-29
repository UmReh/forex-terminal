# Forex Terminal

A demo desktop trading terminal for EURUSD, GBPUSD and USDJPY. All prices are simulated and no real money is involved.

![The terminal with open positions](docs/screenshot.png)

The backend is not built yet. Until then the terminal runs against a mock server inside the frontend, which follows the same API contract.

## Run

Needs Node, pnpm, Rust, and on Windows the Visual Studio C++ Build Tools.

```
cd terminal
pnpm install
pnpm tauri dev
```

The first run compiles the desktop shell and takes several minutes. To work on the UI in a browser instead, run `pnpm dev` and open http://localhost:1420.

Log in with `demo@example.com` and `demo-password`.

## Use

- Click a symbol in the market watch to switch the chart and the order ticket.
- Pick Sell or Buy, set the volume and send. Enter sends the order, Esc clears the ticket.
- The ticket shows the margin an order needs before you send it.
- Close a position from the table at the bottom.

## Settings

Copy `terminal/.env.example` to `terminal/.env` to change these.

| Setting | Default | Meaning |
|---|---|---|
| `VITE_USE_MOCK` | `1` | `0` connects to a real server |
| `VITE_API_URL` | `http://localhost:8080` | Server address |
| `VITE_STALE_MS` | `2000` | Age at which a price is marked as old |

## Test

```
cd terminal
pnpm test
pnpm build
```

## Layout

| Path | Contents |
|---|---|
| `docs/openapi.json`, `docs/websocket.md` | The API contract |
| `docs/design-notes.md` | Design decisions |
| `terminal/src/api` | Server and mock clients behind one interface |
| `terminal/src/lib` | Money maths, candles and the store |
| `terminal/src/components` | The screens |
| `terminal/src-tauri` | The desktop window |

## Known limits

- Stop loss, take profit and max slippage are saved with the order but not enforced.
- The mock keeps everything in memory, so a restart resets the account.
- An expired session returns to the login screen. Refreshing the token comes with the backend.

## Credits

Charts use [Lightweight Charts](https://github.com/tradingview/lightweight-charts)™. Copyright TradingView, Inc. https://www.tradingview.com/
