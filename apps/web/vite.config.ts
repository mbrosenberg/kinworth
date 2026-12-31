import { readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { gzipSync } from "node:zlib";

import react from "@vitejs/plugin-react";
import tailwindcss from "@tailwindcss/vite";
import { defineConfig, type Plugin } from "vite";

/** Write a `.gz` file beside each script and style sheet. The server sends it as is. */
function gzipAssets(): Plugin {
  return {
    name: "gzip-assets",
    apply: "build",
    writeBundle(options, bundle) {
      for (const name of Object.keys(bundle)) {
        if (options.dir && /\.(js|css)$/.test(name)) {
          const file = join(options.dir, name);
          writeFileSync(`${file}.gz`, gzipSync(readFileSync(file), { level: 9 }));
        }
      }
    },
  };
}

export default defineConfig({
  plugins: [react(), tailwindcss(), gzipAssets()],
  server: {
    host: "127.0.0.1",
    proxy: {
      // Keep the `Host` header. The server compares it with the origin of the page.
      "/api": { target: "http://127.0.0.1:8080", changeOrigin: false },
    },
  },
});
