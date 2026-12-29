import { defineConfig } from "vite";
import react from "@vitejs/plugin-react";

export default defineConfig({
  plugins: [react()],
  // Keep Rust compiler errors visible in the terminal
  clearScreen: false,
  server: {
    // Must match devUrl in src-tauri/tauri.conf.json
    port: 1420,
    strictPort: true,
    // Cargo rebuilds these files, so Vite should not reload for them
    watch: { ignored: ["**/src-tauri/**"] },
  },
});
