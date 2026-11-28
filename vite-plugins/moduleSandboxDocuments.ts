import { readFile } from "node:fs";
import { resolve } from "node:path";
import type { Plugin } from "vite";

const moduleDocument = /^\/src-tauri\/plugins\/[a-z0-9-]+\/dist\/frontend\/[a-z0-9-]+\.sandbox\.html$/;

/** Serve module document bytes without Vite's HTML or HMR injection. */
export function moduleSandboxDocuments(): Plugin {
  return {
    name: "taomni-module-sandbox-documents",
    configureServer(server) {
      server.middlewares.use((request, response, next) => {
        const path = request.url ?? "";
        if (request.method !== "GET" || !moduleDocument.test(path)) return next();
        readFile(resolve(server.config.root, `.${path}`), (error, bytes) => {
          if (error) {
            response.statusCode = 404;
            response.end();
            return;
          }
          response.setHeader("Content-Type", "text/html; charset=utf-8");
          response.setHeader("Content-Security-Policy", "sandbox allow-scripts");
          response.setHeader("X-Content-Type-Options", "nosniff");
          response.setHeader("Cache-Control", "no-store");
          response.end(bytes);
        });
      });
    },
  };
}
