# Demo video script

About 5 minutes. Say the text in quotes in your own words.

## Before recording

Use three PowerShell windows in the project folder.

| Window | Commands |
|---|---|
| Server | `cd server`, `cargo run -- reset-demo`, `cargo run` |
| Terminal | `cd terminal`, `pnpm dev`, then keep it out of sight |
| Scripts | Stays in the project folder |

Open http://localhost:1420 and stay on the login screen. Place the browser and the Scripts window side by side.

## 0:00 Login

1. Log in with `demo@example.com` and `demo-password`.
2. Point at the DEMO label, the 10,000.00 balance and the green Connected dot.

"This is a forex terminal in React and Tauri with a Rust server. Prices are simulated, and the DEMO label is always visible."

## 0:30 Live prices

1. Point at the changing prices and the spread.
2. Click USDJPY, then EURUSD again, to change the chart.

"The server takes the best price, adds our markup and drops prices that are old or look wrong. They arrive over a WebSocket."

## 1:00 Buy, sell and live P&L

1. Choose Buy, volume 0.10. Point at Margin required, then send.
2. Choose Sell and send.
3. Point at the two positions, the lines on the chart and the moving P&L.

"A buy pays the higher price and a sell gets the lower one, so both start with a small loss. Each order is its own position. The server's P&L is the one that counts."

## 1:45 Close

1. Close both positions.
2. Point at the balance.

"The result moves into the balance. The balance is the sum of a ledger that is only ever added to."

## 2:15 A trade without the app

In the Scripts window:

```
powershell -ExecutionPolicy Bypass -File scripts\place-trade.ps1 -Side buy
```

The position appears in the terminal at the same moment.

"The script uses the same public API as the terminal. A mobile app could do this too."

## 2:50 The same order sent twice

```
$key = [guid]::NewGuid()
powershell -ExecutionPolicy Bypass -File scripts\place-trade.ps1 -Side sell -Key $key
powershell -ExecutionPolicy Bypass -File scripts\place-trade.ps1 -Side sell -Key $key
```

Point at the two identical order numbers, and at the single new position in the terminal.

"If a reply gets lost, the app can safely send again. The key tells the server it is the same order."

## 3:30 The server dies in the middle of an order

1. In the Server window press Ctrl+C, then start it with slow fills:

   ```
   $env:SIM_FILL_DELAY_MS = "4000"
   cargo run
   ```

2. In the Scripts window type this, but do not press Enter yet:

   ```
   Stop-Process -Name forex-server -Force
   ```

3. When the terminal shows Connected, count the open positions out loud. Send a Buy.
4. While it says "sent, waiting for the fill", press Enter in the Scripts window. You have 4 seconds.
5. Point at "Connection lost, retrying". Run `cargo run` again in the Server window.
6. The terminal reconnects by itself. A few seconds later the order says "rejected", and the number of positions has not changed.

"The order was saved before it was sent, so it is not lost. After the restart the server asks the provider what happened instead of sending again, so it cannot be doubled. The simulator had not filled it, so it is rejected. If it had filled, we would record the fill."

If the order fills before you stop the server, send another one and try again.

## 4:30 Close

"Stop loss, take profit and partial fills are not built yet. The big open questions are the real liquidity provider, the FIX connection, and whether RBI rules allow this product. They are in the design notes."

## After recording

Close the Server window, or run `Remove-Item Env:SIM_FILL_DELAY_MS`, so that fills are fast again.
