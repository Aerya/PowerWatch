"use strict";
const test = require("node:test");
const assert = require("node:assert/strict");
const { browser, chromium, read, script } = require("./helpers/browser.cjs");
const page = read("powerwatch-web/static/index.html");
const functions = page.slice(page.indexOf("let suggestionCommands ="), page.indexOf("async function loadHistory("));

test("suggestion confirmation uses its own command and token, dismissal updates the cards", { skip: !chromium }, () => {
  const html = page.replace(/<script\b[^>]*>[\s\S]*?<\/script>/gi, "");
  const result = browser(html + '<pre id="result"></pre>' + script(`
const calls = [];
const t = key => key === "suggestion.dismiss" ? "Ignorer la suggestion" : key;
const PWI18n = { suggestion: value => value };
let proposals = [
  {id: 1, token: "first-token", command: "powerprofilesctl set power-saver", suggestion: {message: "Total élevé", severity: "Warning", action: {label: "Switch to power saver"}}},
  {id: 2, token: "second-token", command: "powerprofilesctl set balanced", suggestion: {message: "Autre profil", severity: "Info", action: {label: "Switch to balanced"}}}
];
let rejectDismiss = false;
async function refreshSuggestions() { renderSuggestions(proposals); }
window.fetch = async (url, options) => {
  const body = JSON.parse(options.body); calls.push({url, body});
  if (rejectDismiss) return {ok:false,status:403,text:async()=>"Forbidden"};
  proposals = proposals.filter(p => url.endsWith("dismiss") ? p.id !== body.id : p.token !== body.token);
  return {ok:true,status:200,json:async()=>({success:true})};
};
`)+script(functions)+script(`
(async () => {
  renderSuggestions(proposals);
  const label = document.querySelector(".dismiss-suggestion").getAttribute("aria-label");
  document.querySelectorAll(".apply-btn")[1].click();
  const command = document.querySelector("#confirm-command").textContent;
  closeConfirmModal();
  await confirmApplyAction();
  const cancelRunsNothing = calls.length === 0;
  document.querySelectorAll(".apply-btn")[1].click();
  await confirmApplyAction();
  const afterApply = document.querySelectorAll(".suggestion-card").length;
  rejectDismiss = true;
  await dismissSuggestion(1);
  const errorShown = document.querySelector("#error-modal").classList.contains("active");
  const errorKeepsCard = document.querySelectorAll(".suggestion-card").length === 1;
  rejectDismiss = false;
  closeErrorModal();
  await dismissSuggestion(1);
  document.querySelector("#result").textContent = JSON.stringify({label,command,cancelRunsNothing,calls,afterApply,errorShown,errorKeepsCard,hidden:document.querySelector("#suggestions-section").style.display === "none"});
})();
`));
  assert.equal(result.label, "Ignorer la suggestion");
  assert.equal(result.command, "powerprofilesctl set balanced");
  assert.equal(result.cancelRunsNothing, true);
  assert.deepEqual(result.calls, [
    {url: "/api/suggestions/apply", body: {token: "second-token"}},
    {url: "/api/suggestions/dismiss", body: {id: 1}},
    {url: "/api/suggestions/dismiss", body: {id: 1}},
  ]);
  assert.equal(result.afterApply, 1);
  assert.equal(result.errorShown, true);
  assert.equal(result.errorKeepsCard, true);
  assert.equal(result.hidden, true);
});
