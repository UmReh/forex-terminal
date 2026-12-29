import { useState } from "react";
import Decimal from "decimal.js";

// Turns green or red for a moment on change. The two digits traders watch, the pips, are drawn larger.
export function Price({ value }: { value: string }) {
  const [shown, setShown] = useState({ value, flash: "" });

  if (value !== shown.value) {
    setShown({ value, flash: new Decimal(value).greaterThan(shown.value) ? "up" : "down" });
  }

  // A new key makes React replace the element, which restarts the CSS animation
  return (
    <span key={shown.value} className={`price ${shown.flash}`}>
      {shown.value.slice(0, -3)}
      <b>{shown.value.slice(-3, -1)}</b>
      {shown.value.slice(-1)}
    </span>
  );
}
