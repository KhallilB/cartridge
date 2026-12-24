import react from "@vitejs/plugin-react";
import { defineConfig } from "vitest/config";

export default defineConfig({
  plugins: [react()],
  clearScreen: false,
  server: {
    port: 1420,
    strictPort: true,
  },
  test: {
    setupFiles: ["src/testing/setup.ts"],
    // Styles are left out of tests, but for the ones a test reads itself.
    css: { include: /\.css\?raw$/ },
  },
});
