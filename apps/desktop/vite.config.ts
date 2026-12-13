import react from "@vitejs/plugin-react";
import { defineConfig } from "vite";

export default defineConfig({
  plugins: [react()],
  clearScreen: false,
  server: {
    host: "127.0.0.1",
    port: 1420,
    strictPort: true,
    // Used only when running in a normal browser; the desktop app uses IPC.
    proxy: { "/api": { target: "http://127.0.0.1:14747", changeOrigin: true } },
  },
});
