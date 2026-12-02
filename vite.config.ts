import { defineConfig } from "vite";
import { resolve } from "node:path";

export default defineConfig({
  clearScreen: false,
  server: { port: 1420, strictPort: true, host: false },
  build: {
    target: "safari14",
    rollupOptions: {
      input: {
        console: resolve(__dirname, "console.html"),
        tv: resolve(__dirname, "tv.html"),
      },
    },
  },
});
