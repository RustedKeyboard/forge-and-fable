import { defineConfig } from "cf/config";

export default defineConfig({
  accountId: "06a6045d564431de945e83e8f6acdd54",
  worker: {
    name: "forge-and-fable",
    compatibilityDate: "2026-12-30",
    domains: ["forge.rustedkeyboard.com"],
    assets: {
      notFoundHandling: "single-page-application",
    },
  },
});
