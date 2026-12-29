# Places a demo trade through the public API, without the terminal.
# Usage: scripts\place-trade.ps1 [-Side sell] [-Volume 0.10] [-Symbol EURUSD] [-Key <uuid>]
param(
    [ValidateSet("buy", "sell")] [string]$Side = "buy",
    [string]$Volume = "0.10",
    [string]$Symbol = "EURUSD",
    [string]$Key = [guid]::NewGuid(),
    # Not localhost: PowerShell tries IPv6 first there, which costs 2 seconds
    [string]$ApiUrl = "http://127.0.0.1:8080"
)
$ErrorActionPreference = "Stop"
$api = "$ApiUrl/api/v1"

function Send-Json($Path, $Body, $Headers = @{}) {
    try {
        Invoke-RestMethod "$api$Path" -Method Post -ContentType "application/json" `
            -Headers $Headers -Body ($Body | ConvertTo-Json)
    } catch {
        # The server's own message is more useful than "400 Bad Request"
        if (-not $_.ErrorDetails) { throw }
        Write-Host $_.ErrorDetails.Message -ForegroundColor Red
        exit 1
    }
}

$login = Send-Json "/auth/login" @{ email = "demo@example.com"; password = "demo-password" }
$auth = @{ Authorization = "Bearer $($login.access_token)" }

"Sending $Side $Volume $Symbol with Idempotency-Key $Key"
$order = @{ symbol = $Symbol; side = $Side; type = "market"; volume = $Volume }
$reply = Send-Json "/orders" $order ($auth + @{ "Idempotency-Key" = $Key })
"Reply: order $($reply.order_id) is $($reply.status)"

Start-Sleep -Seconds 1
Invoke-RestMethod "$api/orders/$($reply.order_id)" -Headers $auth |
    Format-Table order_id, symbol, side, volume, status, avg_price
"Open positions:"
(Invoke-RestMethod "$api/positions" -Headers $auth).positions |
    Format-Table symbol, side, volume, open_price, current_price, unrealized_pnl
