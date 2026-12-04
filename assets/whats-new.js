(() => {
  "use strict";
  const release = "2026-12-offpeak-schedules";
  const storageKey = "powerwatch:whats-new:" + release;
  const copy = {
    fr: {
      button: "Nouveautés", title: "Nouveautés PowerWatch", date: "Décembre 2026",
      heading: "Heures creuses datées",
      description: "Vos horaires d’heures creuses peuvent désormais changer à une date précise, sans modifier les prix ni les relevés passés.",
      detail: "Dans Tarifs → Mon contrat, indiquez la date d’effet et toutes les nouvelles plages d’heures creuses. Pour une alternance été/hiver, ajoutez chaque date de bascule confirmée par votre fournisseur.",
      link: "Configurer les horaires", close: "Compris"
    },
    en: {
      button: "What's new", title: "What's new in PowerWatch", date: "December 2026",
      heading: "Dated off-peak hours",
      description: "Off-peak hours can now change on a specific date without changing rates or past readings.",
      detail: "In Tariffs → My contract, enter the effective date and every new off-peak window. For summer/winter schedules, add each switch date confirmed by your provider.",
      link: "Configure schedules", close: "Got it"
    }
  };

  function init() {
    const tariffs = document.getElementById("tariffs-control");
    if (!tariffs) return;
    const style = document.createElement("style");
    style.textContent = `
      .pw-news-trigger{background:transparent;color:var(--text);border:1px solid var(--border);border-radius:4px;padding:4px 8px;font:inherit;font-size:.78rem;cursor:pointer;white-space:nowrap}
      .pw-news-trigger:hover,.pw-news-trigger:focus-visible{border-color:var(--measured)}
      .pw-news-overlay[hidden]{display:none}
      .pw-news-overlay{position:fixed;inset:0;z-index:2000;background:#000a;display:grid;place-items:center;padding:16px}
      .pw-news-card{width:min(100%,520px);max-height:min(90vh,700px);overflow:auto;background:var(--panel);color:var(--text);border:1px solid var(--border);border-radius:10px;padding:24px;box-shadow:0 16px 48px #0008;line-height:1.55}
      .pw-news-eyebrow{color:var(--muted);font-size:.76rem;margin:0 0 7px}
      .pw-news-card h2{font-size:1.25rem;margin:0 0 16px;color:var(--text)}
      .pw-news-card h3{font-size:1rem;margin:0 0 8px;color:var(--text)}
      .pw-news-card p{margin:0 0 12px;font-size:.88rem}
      .pw-news-actions{display:flex;align-items:center;justify-content:space-between;gap:12px;flex-wrap:wrap;margin-top:20px}
      .pw-news-actions a{color:var(--measured)}
      .pw-news-close{background:var(--bg);color:var(--text);border:1px solid var(--border);border-radius:5px;padding:7px 12px;font:inherit;cursor:pointer}
      .pw-news-close:hover,.pw-news-close:focus-visible{border-color:var(--measured)}
    `;
    document.head.append(style);
    const trigger = document.createElement("button");
    trigger.type = "button";
    trigger.className = "pw-news-trigger";
    trigger.id = "pw-news-trigger";
    tariffs.after(trigger);
    const overlay = document.createElement("div");
    overlay.className = "pw-news-overlay";
    overlay.hidden = true;
    overlay.innerHTML = `<section class="pw-news-card" role="dialog" aria-modal="true" aria-labelledby="pw-news-title">
      <p class="pw-news-eyebrow" id="pw-news-date"></p><h2 id="pw-news-title"></h2>
      <h3 id="pw-news-heading"></h3><p id="pw-news-description"></p><p id="pw-news-detail"></p>
      <div class="pw-news-actions"><a href="/tariffs" id="pw-news-link"></a><button type="button" class="pw-news-close" id="pw-news-close"></button></div>
    </section>`;
    document.body.append(overlay);
    const close = overlay.querySelector("#pw-news-close");
    let previousFocus = null;
    const language = () => document.documentElement.lang === "en" ? "en" : "fr";
    function render() {
      const current = copy[language()];
      trigger.textContent = current.button;
      for (const id of ["date", "title", "heading", "description", "detail", "link", "close"])
        overlay.querySelector("#pw-news-" + id).textContent = current[id];
      trigger.setAttribute("aria-label", current.title);
    }
    function open() {
      previousFocus = document.activeElement;
      render();
      overlay.hidden = false;
      close.focus();
    }
    function dismiss() {
      overlay.hidden = true;
      try { localStorage.setItem(storageKey, "seen"); } catch (_) { /* Private browsing can block storage. */ }
      if (previousFocus && typeof previousFocus.focus === "function") previousFocus.focus();
    }
    trigger.addEventListener("click", open);
    close.addEventListener("click", dismiss);
    overlay.addEventListener("click", event => { if (event.target === overlay) dismiss(); });
    document.addEventListener("keydown", event => {
      if (overlay.hidden) return;
      if (event.key === "Escape") dismiss();
      if (event.key === "Tab") { event.preventDefault(); (document.activeElement === close ? overlay.querySelector("#pw-news-link") : close).focus(); }
    });
    new MutationObserver(render).observe(document.documentElement, { attributes: true, attributeFilter: ["lang"] });
    render();
    try { if (localStorage.getItem(storageKey) !== "seen") open(); } catch (_) { /* Keep manual access available. */ }
  }
  if (document.readyState === "loading") document.addEventListener("DOMContentLoaded", init);
  else init();
})();
