"use strict";
const test = require("node:test");
const assert = require("node:assert/strict");
const fs = require("node:fs");
const os = require("node:os");
const path = require("node:path");
const { execFileSync } = require("node:child_process");

const chromium = ["/usr/bin/chromium", "/usr/bin/google-chrome"].find(fs.existsSync);
const script = fs.readFileSync(path.join(__dirname, "../assets/whats-new.js"), "utf8");

test("news opens once, can be reopened, and follows the language", { skip: !chromium }, () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), "powerwatch-news-"));
  try {
    const html = `<!doctype html><html lang="fr"><body><a id="tariffs-control" href="/tariffs">Tarifs</a><pre id="result"></pre>
<script>${script.replace(/<\/script/gi, "<\\/script")}</script><script>
document.addEventListener("DOMContentLoaded", () => {
  const overlay = document.querySelector(".pw-news-overlay");
  const firstOpen = !overlay.hidden;
  document.querySelector("#pw-news-close").click();
  const dismissed = overlay.hidden;
  document.querySelector("#pw-news-trigger").click();
  const reopened = !overlay.hidden;
  document.documentElement.lang = "en";
  setTimeout(() => {
    const translated = document.querySelector("#pw-news-heading").textContent;
    document.querySelector("#pw-news-close").click();
    document.querySelector("#result").textContent = JSON.stringify({firstOpen,dismissed,reopened,translated,stored:localStorage.getItem("powerwatch:whats-new:2026-12-offpeak-schedules")});
  }, 50);
});</script></body></html>`;
    const file = path.join(dir, "index.html");
    fs.writeFileSync(file, html);
    const output = execFileSync(chromium, ["--headless", "--no-sandbox", "--disable-gpu", "--disable-dev-shm-usage", "--disable-background-networking", "--no-first-run", "--virtual-time-budget=1000", "--dump-dom", "file://" + file], { encoding: "utf8", timeout: 60000, stdio: ["ignore", "pipe", "ignore"] });
    const match = output.match(/<pre id="result">([^<]+)<\/pre>/);
    assert.ok(match);
    const result = JSON.parse(match[1].replaceAll("&quot;", '"'));
    assert.deepEqual(result, {firstOpen:true,dismissed:true,reopened:true,translated:"Dated off-peak hours",stored:"seen"});
  } finally { fs.rmSync(dir, {recursive:true, force:true}); }
});
