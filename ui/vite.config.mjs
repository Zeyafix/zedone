import { defineConfig } from "vite";
import vue from "@vitejs/plugin-vue";
import { readFileSync } from "node:fs";
import { checkSources } from "../scripts/source-comments.mjs";

checkSources();
const channel = process.env.ZEDONE_PACKAGE_CHANNEL;
const channels = JSON.parse(readFileSync(new URL("../packaging/windows/channels.json", import.meta.url), "utf8"));
if (channel && !Object.hasOwn(channels, channel)) throw new Error("Unknown package channel");

export default defineConfig({
  root: import.meta.dirname,
  plugins: [vue(), {name: "installation-title", transformIndexHtml(html) {
    return html.replace("<title>ZeDone</title>", `<title>${channel ? channels[channel].name : "ZeDone"}</title>`);
  }}],
  build: {
    target: "chrome101",
    cssTarget: "chrome101",
    rollupOptions: { output: { entryFileNames: "app.js", assetFileNames: "[name][extname]", codeSplitting: false } },
  },
});
