import { formatMoney } from "../lib/money";
import { useStore } from "../lib/store";

const statusText = { open: "Connected", connecting: "Connecting", closed: "Connection lost, retrying" };

export function Navbar() {
  const account = useStore((state) => state.account);
  const status = useStore((state) => state.status);
  const logout = useStore((state) => state.logout);

  return (
    <header className="navbar">
      <h1>Forex Terminal</h1>
      <span className="demo">DEMO</span>
      {!account && <span className="hint">Loading account</span>}
      {account && (
        <dl>
          <div>
            <dt>Balance</dt>
            <dd>{formatMoney(account.balance)} {account.currency}</dd>
          </div>
          <div>
            <dt>Equity</dt>
            <dd>{formatMoney(account.equity)} {account.currency}</dd>
          </div>
          <div>
            <dt>Free margin</dt>
            <dd>{formatMoney(account.free_margin)} {account.currency}</dd>
          </div>
        </dl>
      )}
      <span className={`status ${status}`} role="status">{statusText[status]}</span>
      <button onClick={logout}>Log out</button>
    </header>
  );
}
