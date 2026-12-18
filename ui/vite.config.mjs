import { defineConfig } from "vite";
import vue from "@vitejs/plugin-vue";
import { readFileSync } from "node:fs";
import { checkSources } from "../scripts/source-comments.mjs";
import { verifyNotices } from "../scripts/package-notices.mjs";
import { fileURLToPath } from "node:url";

checkSources();
const channel = process.env.ZEDONE_PACKAGE_CHANNEL;
const platform = process.env.ZEDONE_PACKAGE_PLATFORM || "windows";
if (!["windows", "android"].includes(platform)) throw new Error("Unknown package platform");
const channels = JSON.parse(readFileSync(new URL(`../packaging/${platform}/channels.json`, import.meta.url), "utf8"));
if (channel && !Object.hasOwn(channels, channel)) throw new Error("Unknown package channel");

export default defineConfig({
  root: import.meta.dirname,
  plugins: [vue(), {name: "installation-title", transformIndexHtml(html) {
    return html.replace("<title>ZeDone</title>", `<title>${channel ? channels[channel].name : "ZeDone"}</title>`);
  }}, {name: "distribution-notices", generateBundle() {
    verifyNotices(fileURLToPath(new URL("../", import.meta.url)));
    for (const [source, name] of [["../LICENSE", "LICENSE.txt"], ["../packaging/legal/CC-BY-NC-SA-4.0.txt", "CC-BY-NC-SA-4.0.txt"], ["../packaging/legal/THIRD_PARTY_NOTICES.txt", "THIRD_PARTY_NOTICES.txt"], ["../packaging/legal/ANDROID-SERVICES.txt", "ANDROID-SERVICES.txt"]]) {
      this.emitFile({ type: "asset", fileName: `legal/${name}`, source: readFileSync(new URL(source, import.meta.url)) });
    }
  }}],
  build: {
    target: "chrome101",
    cssTarget: "chrome101",
    rollupOptions: { output: { entryFileNames: "app.js", assetFileNames: "[name][extname]", codeSplitting: false } },
  },
});
