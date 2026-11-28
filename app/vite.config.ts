import { defineConfig } from "vite";
import react from "@vitejs/plugin-react";
import tailwindcss from "@tailwindcss/vite";
import sourceTagPlugin from "./dev/sourceTagPlugin.js";

// @ts-expect-error process is a nodejs global
const host = process.env.TAURI_DEV_HOST;

// https://vite.dev/config/
export default defineConfig(async ({ command }) => ({
  plugins: [
    // Dev server only: tag DOM elements with their source line for the
    // Alt+click inspector (src/components/DevInspector.tsx).
    react(command === "serve" ? { babel: { plugins: [sourceTagPlugin] } } : {}),
    tailwindcss(),
  ],

  // Vite options tailored for Tauri development and only applied in `tauri dev` or `tauri build`
  //
  // 1. prevent Vite from obscuring rust errors
  clearScreen: false,
  // 2. tauri expects a fixed port, fail if that port is not available
  server: {
    port: 1420,
    strictPort: true,
    // 127.0.0.1 explicitly, not "localhost": Node binds localhost to [::1]
    // only on some machines, and WebView2 151 mis-handles the resulting
    // IPv6/IPv4 fallback race for the dev URL (it rendered a garbled response
    // as the page). Pinning both sides to IPv4 loopback removes the race;
    // tauri.conf.json's devUrl matches this.
    host: host || "127.0.0.1",
    hmr: host
      ? {
          protocol: "ws",
          host,
          port: 1421,
        }
      : undefined,
    watch: {
      // 3. tell Vite to ignore watching `src-tauri`
      ignored: ["**/src-tauri/**"],
    },
  },
}));
