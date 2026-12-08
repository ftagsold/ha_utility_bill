import { defineConfig } from "vite";

// one file, embedded into the service
export default defineConfig({
  build: {
    target: "es2022",
    lib: { entry: "src/panel.ts", formats: ["es"], fileName: () => "panel.js" },
  },
});
