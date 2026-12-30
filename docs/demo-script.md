# Demo script

## The video

[demo.mp4](demo.mp4) is 1.5 minutes long and has no sound.

| Time | What happens |
|---|---|
| 0:00 | Log in to the demo account, which starts with 10,000.00 USD |
| 0:14 | Prices change live. Choosing USDJPY, GBPUSD and EURUSD changes the chart and the order ticket |
| 0:32 | Buy 0.10 EURUSD and sell 0.10 GBPUSD. Both start with a small loss, the spread, and then follow the price |
| 0:57 | Close the EURUSD position. Its result moves into the balance |
| 1:02 | The server tests pass |
| 1:13 | The terminal tests pass |

The steps below are not in the video, apart from a few traces: the server tests start with three open positions and a rejected order, left over from trying them.

## Before you start

Start the server and the terminal as described in the [README](../README.md#run-it) and log in with `demo@example.com`. Run the commands below in PowerShell, in the project folder.

## A trade without the app

```
powershell -ExecutionPolicy Bypass -File scripts\place-trade.ps1 -Side buy
```

The position appears in the terminal by itself. The script uses the same public API as the terminal.

## The same order sent twice

```
$key = [guid]::NewGuid()
powershell -ExecutionPolicy Bypass -File scripts\place-trade.ps1 -Side sell -Key $key
powershell -ExecutionPolicy Bypass -File scripts\place-trade.ps1 -Side sell -Key $key
```

Both replies show the same order number, and only one position opens.

## The server stops in the middle of an order

1. Stop the server with Ctrl+C and start it again with slow fills, from the `server` folder:

   ```
   $env:SIM_FILL_DELAY_MS = "4000"
   cargo run
   ```

2. Send an order in the terminal. While it says "sent, waiting for the fill", stop the server from another window:

   ```
   Stop-Process -Name forex-server -Force
   ```

3. The terminal shows "Connection lost, retrying". Go back to normal fills and start the server again:

   ```
   Remove-Item Env:SIM_FILL_DELAY_MS
   cargo run
   ```

4. The terminal reconnects by itself. A few seconds later the order is rejected, and the number of positions has not changed.

The order was saved before it was sent, so it is not lost. The server asks the simulator what happened and does not send the order again, so it cannot be doubled. The simulator forgets its orders when it stops, so the answer is that the order never arrived.

To return to 10,000.00 USD, stop the server and run `cargo run -- reset-demo` in the `server` folder.
