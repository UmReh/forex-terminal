# WebSocket API

Address: `ws://localhost:8080/api/v1/ws` (use `wss://` in production).

Prices, volumes and money are decimal strings. Times are UTC ISO 8601. Clients must ignore unknown fields and unknown message types. `Order`, `Position` and `Account` below are the schemas in `openapi.json`.

## Connecting

1. Open the connection.
2. Send `auth` as the first message.
3. Send `subscribe`.
4. The server answers with one `snapshot`, then sends updates.

## Client messages

### auth

```json
{ "type": "auth", "data": { "access_token": "..." } }
```

The token goes in a message because browsers cannot set headers on a WebSocket, and a token in the URL can end up in logs.

### subscribe

```json
{ "type": "subscribe", "data": { "symbols": ["EURUSD", "USDJPY"], "rate_ms": 250, "last_seq": 48213 } }
```

| Field | Required | Meaning |
|---|---|---|
| `symbols` | yes | Symbols to receive quotes for. Replaces the previous list. |
| `rate_ms` | no | Shortest gap between quotes for one symbol. Default 250, minimum 100. Only the newest quote is sent. |
| `last_seq` | no | Last `seq` received before a disconnect. |

Order, position and account updates are always sent, whatever the symbols.

## Server messages

Every server message has the same outer shape:

```json
{
  "type": "order.updated",
  "seq": 48213,
  "ts": "2026-12-15T09:30:00.123Z",
  "data": { "order_id": "ord_1001", "status": "filled", "filled_volume": "0.10", "avg_price": "1.08452" }
}
```

`seq` always goes up within a connection but may skip numbers. `ts` is when the message was sent.

| Type | `data` | Sent when |
|---|---|---|
| `snapshot` | `{ quotes, orders, positions, account }` | After every `subscribe` |
| `quote` | `Quote` | A subscribed price changes |
| `order.updated` | `order_id`, `status`, `filled_volume`, `avg_price` | An order changes state |
| `position.updated` | `Position` | A position opens or closes (`status` is `closed`), and at most once per second while its price moves |
| `account.updated` | `Account` | The account changes, at most once per second for price moves |
| `error` | `code`, `message`, `request_id` | A client message is refused |

In a snapshot, `quotes` holds the subscribed symbols, `orders` the same list as `GET /orders`, and `positions` the open positions.

If `order.updated` names an order the client does not know, for example one placed from another device, the client loads it with `GET /orders/{order_id}`.

`current_price` and `unrealized_pnl` in a `Position` are calculated by the server from the latest quote and are the source of truth. A client may recalculate P&L from quotes between updates for a smoother display, but must take the server value whenever one arrives.

### Quote

```json
{
  "symbol": "EURUSD",
  "bid": "1.08440",
  "ask": "1.08452",
  "spread_points": 12,
  "high": "1.08710",
  "low": "1.08105",
  "ts": "2026-12-15T09:30:00.120Z"
}
```

`high` and `low` are the highest and lowest bid of the current UTC day. `ts` is when the price was made, so a client can tell when it is stale. A buy opens at `ask` and closes at `bid`. A sell opens at `bid` and closes at `ask`.

## Reconnecting

The client connects again, sends `auth`, then `subscribe` with `last_seq`. The server does not replay missed messages. It sends a fresh `snapshot`, and the client replaces its quotes, orders, positions and account with it, and continues from the snapshot's `seq`.

`last_seq` is accepted so that replay can be added later without changing the contract.

## Closing

The server closes the connection with code `4401` if `auth` is missing or invalid, or when the access token expires. The client gets a new token from `POST /auth/refresh` and reconnects.
