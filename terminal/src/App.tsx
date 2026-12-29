import { Login } from "./components/Login";
import { MarketWatch } from "./components/MarketWatch";
import { Navbar } from "./components/Navbar";
import { useStore } from "./lib/store";

function App() {
  const token = useStore((state) => state.token);
  const symbol = useStore((state) => state.symbol);
  if (!token) return <Login />;

  return (
    <div className="terminal">
      <Navbar />
      <MarketWatch />
      <section className="chart">
        <h2>{symbol} chart</h2>
      </section>
      <section className="order">
        <h2>New order</h2>
      </section>
      <section className="positions">
        <h2>Positions</h2>
      </section>
    </div>
  );
}

export default App;
