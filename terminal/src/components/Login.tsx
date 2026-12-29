import { useState } from "react";
import type { FormEvent } from "react";
import { useMock } from "../api/api";
import { RequestError } from "../api/types";
import { useStore } from "../lib/store";

export function Login() {
  const login = useStore((state) => state.login);
  const notice = useStore((state) => state.notice);
  const [error, setError] = useState("");
  const [busy, setBusy] = useState(false);

  async function submit(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    const form = new FormData(event.currentTarget);
    setBusy(true);
    setError("");
    try {
      await login(String(form.get("email")), String(form.get("password")));
    } catch (cause) {
      setError(cause instanceof RequestError ? cause.message : "Cannot reach the server");
      setBusy(false);
    }
  }

  return (
    <main className="login">
      <form onSubmit={submit}>
        <h1>
          Forex Terminal <span className="demo">DEMO</span>
        </h1>
        {notice && <p role="status">{notice}</p>}
        <label>
          Email
          <input name="email" type="email" autoComplete="username" required autoFocus />
        </label>
        <label>
          Password
          <input name="password" type="password" autoComplete="current-password" required />
        </label>
        {error && <p className="error" role="alert">{error}</p>}
        <button disabled={busy}>{busy ? "Logging in" : "Log in"}</button>
        {useMock && <p className="hint">Use demo@example.com and demo-password</p>}
        <p className="credit">
          Charts: Lightweight Charts™, copyright TradingView, Inc.{" "}
          <a href="https://www.tradingview.com/" target="_blank" rel="noreferrer">
            www.tradingview.com
          </a>
        </p>
      </form>
    </main>
  );
}
