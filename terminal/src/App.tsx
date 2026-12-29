import { Login } from "./components/Login";
import { Navbar } from "./components/Navbar";
import { useStore } from "./lib/store";

function App() {
  const token = useStore((state) => state.token);
  if (!token) return <Login />;

  return (
    <div className="terminal">
      <Navbar />
      <section className="market-watch">
        <h2>Market watch</h2>
      </section>
      <section className="chart">
        <h2>Chart</h2>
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
