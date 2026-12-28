import process from "node:process";
import react from "@vitejs/plugin-react";
import { defineConfig } from "vite";

const host = process.env.TAURI_DEV_HOST;

export default defineConfig({
  plugins: [react()],
  clearScreen: false,
  build: { target: ["es2022", "safari16"] },
  server: { port: 1430, strictPort: true, host: host || false, watch: { ignored: ["**/src-tauri/**", "**/crates/**", "**/target/**"] } },
});
