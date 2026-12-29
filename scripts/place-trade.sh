#!/bin/sh
# Places a demo trade through the public API, without the terminal.
# Usage: scripts/place-trade.sh [buy|sell] [volume] [symbol] [idempotency-key]
set -eu

# Git Bash on Windows has no uuidgen
new_uuid() {
  od -An -N16 -tx1 /dev/urandom | tr -d ' \n' |
    sed 's/\(.\{8\}\)\(.\{4\}\).\(.\{3\}\).\(.\{3\}\)/\1-\2-4\3-8\4-/'
}

api="${API_URL:-http://localhost:8080}/api/v1"
side="${1:-buy}"
volume="${2:-0.10}"
symbol="${3:-EURUSD}"
key="${4:-$(new_uuid)}"

# Prints one text field of a JSON reply
field() { sed -n "s/.*\"$1\":\"\([^\"]*\)\".*/\1/p"; }

login=$(curl -sS --fail-with-body "$api/auth/login" -H "Content-Type: application/json" \
  -d '{"email":"demo@example.com","password":"demo-password"}')
token=$(echo "$login" | field access_token)

echo "Sending $side $volume $symbol with Idempotency-Key $key"
reply=$(curl -sS "$api/orders" -H "Authorization: Bearer $token" \
  -H "Content-Type: application/json" -H "Idempotency-Key: $key" \
  -d "{\"symbol\":\"$symbol\",\"side\":\"$side\",\"type\":\"market\",\"volume\":\"$volume\"}")
echo "Reply:     $reply"
order_id=$(echo "$reply" | field order_id)
[ -n "$order_id" ] || exit 1

sleep 1
echo "Order:     $(curl -sS "$api/orders/$order_id" -H "Authorization: Bearer $token")"
echo "Positions: $(curl -sS "$api/positions" -H "Authorization: Bearer $token")"
