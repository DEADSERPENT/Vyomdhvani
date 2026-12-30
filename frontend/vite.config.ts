import { defineConfig } from "vitest/config";
import react from "@vitejs/plugin-react";
import tailwindcss from "@tailwindcss/vite";

// Tauri expects a fixed dev port and must not clear the terminal.
export default defineConfig({
  plugins: [react(), tailwindcss()],
  clearScreen: false,
  server: { port: 1420, strictPort: true, host: "127.0.0.1", fs: { allow: [".", "../crates/session-model/src"] } },
  build: { target: "es2022", chunkSizeWarningLimit: 1400 },
  test: { css: { include: [/styles[\/]index\.css/] }, environment: "jsdom", include: ["src/**/*.test.{ts,tsx}"], testTimeout: 10000 },
});
