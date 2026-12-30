import { api } from "./api";
import { RequestError } from "./types";
import type { Tokens } from "./types";

const RENEW_BEFORE_EXPIRY_MS = 60_000;
const RENEW_RETRY_MS = 5000;

interface Hooks {
  getToken(): string | null;
  setToken(token: string): void;
  onRenewed(): void;
  onEnded(): void;
}

// The user is logged out here even if the server cannot be reached
const endOnServer = (token: string, refreshToken: string) =>
  void api.logout(token, refreshToken).catch(() => {});

// Keeps the user logged in by getting new tokens before, or right after, the old ones expire
export function createSession({ getToken, setToken, onRenewed, onEnded }: Hooks) {
  let refreshToken: string | null = null;
  let renewTimer: number | undefined;
  let renewing: Promise<boolean> | null = null;

  function saveTokens(tokens: Tokens) {
    refreshToken = tokens.refresh_token;
    setToken(tokens.access_token);
    clearTimeout(renewTimer);
    renewTimer = setTimeout(renewSoon, tokens.expires_in * 1000 - RENEW_BEFORE_EXPIRY_MS);
  }

  // Returns whether we have a new token
  async function requestTokens(oldToken: string): Promise<boolean> {
    try {
      const tokens = await api.refresh(oldToken);
      if (refreshToken !== oldToken) {
        endOnServer(tokens.access_token, tokens.refresh_token); // Logged out meanwhile
        return false;
      }
      saveTokens(tokens);
      onRenewed();
      return true;
    } catch (cause) {
      if (refreshToken !== oldToken) return false;
      if (cause instanceof RequestError && cause.code === "UNAUTHORIZED") {
        onEnded();
      } else {
        clearTimeout(renewTimer);
        renewTimer = setTimeout(renewSoon, RENEW_RETRY_MS);
      }
      return false;
    }
  }

  // A refresh token works once, and using it twice ends the session. So everyone who needs a
  // new token at the same time waits for the same request.
  function renew(): Promise<boolean> {
    if (!refreshToken) return Promise.resolve(false);
    renewing ??= requestTokens(refreshToken).finally(() => (renewing = null));
    return renewing;
  }

  const renewSoon = () => void renew();

  // After a 401, gets a new token and tries once more
  async function withToken<T>(call: (token: string) => Promise<T>): Promise<T> {
    const token = getToken() ?? "";
    try {
      return await call(token);
    } catch (cause) {
      const expired = cause instanceof RequestError && cause.code === "UNAUTHORIZED";
      if (!expired) throw cause;
      // Another request may have renewed it already
      const renewed = getToken() !== token || (await renew());
      const newToken = getToken();
      if (!renewed || !newToken) throw cause;
      return call(newToken);
    }
  }

  function end() {
    const token = getToken();
    if (token && refreshToken) endOnServer(token, refreshToken);
    clearTimeout(renewTimer);
    refreshToken = null;
    renewing = null;
  }

  return { saveTokens, renewSoon, withToken, end };
}
