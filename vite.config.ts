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
    dir: "src",
    setupFiles: ["src/testing/setup.ts"],
    // Tests of the whole app wait several times, up to 4 s each (see setup.ts).
    testTimeout: 15_000,
    // Styles are left out of tests, but for the ones a test reads itself.
    css: { include: /\.css\?raw$/ },
  },
});
