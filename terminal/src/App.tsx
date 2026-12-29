import { Login } from "./components/Login";
import { MarketWatch } from "./components/MarketWatch";
import { Navbar } from "./components/Navbar";
import { OrderTicket } from "./components/OrderTicket";
import { Positions } from "./components/Positions";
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
      <OrderTicket />
      <Positions />
    </div>
  );
}

export default App;
