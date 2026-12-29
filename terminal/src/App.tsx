import { Login } from "./components/Login";
import { MarketWatch } from "./components/MarketWatch";
import { Navbar } from "./components/Navbar";
import { OrderTicket } from "./components/OrderTicket";
import { Positions } from "./components/Positions";
import { PriceChart } from "./components/PriceChart";
import { useStore } from "./lib/store";

function App() {
  const token = useStore((state) => state.token);
  if (!token) return <Login />;

  return (
    <div className="terminal">
      <Navbar />
      <MarketWatch />
      <PriceChart />
      <OrderTicket />
      <Positions />
    </div>
  );
}

export default App;
