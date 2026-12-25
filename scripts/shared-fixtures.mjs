// Writes the numbers the iPhone shares with the desktop. Run it after changing a spring, scheme or key.
import { execFileSync } from "node:child_process";
import { readFileSync, writeFileSync } from "node:fs";
import { createRequire } from "node:module";
import { fileURLToPath } from "node:url";
import { createServer } from "vite";

process.chdir(fileURLToPath(new URL("..", import.meta.url)));
const defaults = "fixtures/shared/controller-defaults.json";
const { actions } = JSON.parse(readFileSync(defaults, "utf8"));
if (!actions) throw new Error(`${defaults} has no actions, and they are decided there`);

const vite = await createServer({
  server: { middlewareMode: true },
  appType: "custom",
  optimizeDeps: { noDiscovery: true },
});
const { sharedFixtures } = await vite.ssrLoadModule("/src/testing/sharedFixtures.ts");
const files = Object.entries(sharedFixtures(actions)).map(([name, value]) => [
  `fixtures/shared/${name}.json`,
  value,
]);
await vite.close();

files.push([
  "ios/CartridgeKit/Sources/CartridgeKit/Look/schemes.json",
  files.find(([path]) => path.endsWith("schemes.json"))[1],
]);
for (const [path, value] of files) writeFileSync(path, JSON.stringify(value));
// Windows can't start npx this way, so run Biome's own script.
const biome = createRequire(import.meta.url).resolve("@biomejs/biome/bin/biome");
execFileSync(process.execPath, [biome, "format", "--write", ...files.map(([path]) => path)], {
  stdio: "inherit",
});
