# Design notes

## Positions use hedging mode

Each filled order opens its own position. A sell does not reduce an existing buy on the same symbol; both stay open until each is closed with `POST /positions/{id}/close`. This keeps every position tied to one opening price, so its P&L is easy to follow. The alternative, netting, keeps one combined position per symbol.
