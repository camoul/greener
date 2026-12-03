// Popover Greener : rend le Snapshot envoyé par le backend Rust.
const { invoke } = window.__TAURI__.core;
const { listen } = window.__TAURI__.event;

const REASON_LABEL = { ReviewRequested: "Revue demandée", Mentioned: "Mentionné", Favorite: "Repos favoris" };
const REASON_BADGE = { ReviewRequested: "review", Mentioned: "@mention", Favorite: "favori" };
const CI_TITLE = { Success: "CI verte", Pending: "CI en cours", Failure: "CI rouge", None: "Pas de CI" };

let snap = null;
let tab = "todo";
let muteToasts = []; // { id, reference, until }

const $ = (id) => document.getElementById(id);

function esc(s) {
  return String(s).replace(/[&<>"']/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" }[c]));
}

function age(iso) {
  const mins = Math.max(0, Math.floor((Date.now() - new Date(iso)) / 60000));
  if (mins < 1) return "à l'instant";
  if (mins < 60) return `${mins} min`;
  if (mins < 1440) return `${Math.floor(mins / 60)} h`;
  return `${Math.floor(mins / 1440)} j`;
}

function since(iso) {
  if (!iso) return "jamais synchronisé";
  const s = Math.floor((Date.now() - new Date(iso)) / 1000);
  if (s < 60) return `synchro il y a ${s} s`;
  return `synchro il y a ${Math.floor(s / 60)} min`;
}

function row(pr, muted) {
  const reasons = pr.reasons.map((r) => `<span class="why ${r}">${REASON_BADGE[r]}</span>`).join("");
  const actions = muted
    ? `<button class="btn" data-act="unmute" type="button">Remettre</button>`
    : `<button class="btn ghost" data-act="mute" type="button" title="Masquer de ma liste">Mute</button>
       <button class="btn approve" data-act="approve" type="button">Approve</button>`;
  return `
    <div class="pr" data-id="${esc(pr.id)}" data-url="${esc(pr.url)}" title="${esc(pr.title)}">
      <span class="t">${esc(pr.title)}</span>
      <span class="meta">
        <span class="repo">${esc(pr.repo)}#${pr.number}</span>${reasons}
        <span>@${esc(pr.author)}</span>
        <span><span class="add">+${pr.additions}</span> <span class="del">−${pr.deletions}</span></span>
        <span title="${CI_TITLE[pr.ci]}"><i class="dot ${pr.ci}"></i>CI</span>
        <span>${age(pr.created_at)}</span>
      </span>
      <span class="actions">${actions}</span>
    </div>`;
}

function renderList() {
  const list = $("list");
  if (!snap) { list.innerHTML = `<div class="empty">Chargement…</div>`; return; }

  if (tab === "muted") {
    list.innerHTML = snap.muted.length
      ? snap.muted.map((p) => row(p, true)).join("")
      : `<div class="empty"><b>Aucune PR masquée</b><span>Une PR masquée revient seule si un nouveau commit est poussé.</span></div>`;
    return;
  }

  if (!snap.visible.length) {
    const first = !snap.last_sync;
    list.innerHTML = first && snap.error && !snap.syncing
      ? `<div class="empty"><b>Synchro impossible</b><span>Nouvel essai automatique au prochain cycle.</span></div>`
      : first
      ? `<div class="empty">Première synchro en cours…</div>`
      : `<div class="empty"><b>Rien à revoir</b><span>Tout est vert.${snap.favorites ? "" : " Ajoute des repos favoris dans les réglages pour suivre leurs PRs."}</span></div>`;
    return;
  }
  let html = "";
  let current = null;
  for (const pr of snap.visible) {
    const r = pr.reasons[0];
    if (r !== current) { html += `<div class="group-label">${REASON_LABEL[r]}</div>`; current = r; }
    html += row(pr, false);
  }
  list.innerHTML = html;
}

function renderBanners() {
  const out = [];
  if (snap?.error) {
    out.push(`<div class="banner error"><span class="msg">${esc(snap.error)}</span><button class="link" data-banner="retry" type="button">Réessayer</button></div>`);
  }
  if (snap?.notifications === "denied") {
    out.push(`<div class="banner warn"><span class="msg">Les notifications sont désactivées pour Greener.</span><button class="link" data-banner="notif" type="button">Activer</button></div>`);
  } else if (snap?.notifications === "unavailable") {
    out.push(`<div class="banner warn"><span class="msg">Notifications indisponibles en mode dev (app non empaquetée).</span></div>`);
  }
  $("banners").innerHTML = out.join("");
}

function renderToasts() {
  const now = Date.now();
  muteToasts = muteToasts.filter((t) => t.until > now);
  const parts = [];
  for (const p of snap?.pending ?? []) {
    const s = Math.max(0, Math.ceil((new Date(p.deadline) - now) / 1000));
    parts.push(`<div class="toast"><span class="msg">Approbation de ${esc(p.reference)} dans ${s} s</span><button class="link" data-cancel="${esc(p.id)}" type="button">Annuler</button></div>`);
  }
  for (const t of muteToasts) {
    parts.push(`<div class="toast"><span class="msg">Masquée : ${esc(t.reference)}</span><button class="link" data-unmute="${esc(t.id)}" type="button">Annuler</button></div>`);
  }
  $("toasts").innerHTML = parts.join("");
}

function renderHeader() {
  $("login").textContent = snap?.login ?? "…";
  $("cntTodo").textContent = snap?.visible.length ?? 0;
  $("cntMuted").textContent = snap?.muted.length ?? 0;
  $("syncLabel").textContent = snap?.syncing ? "synchro…" : since(snap?.last_sync);
  document.body.classList.toggle("syncing", !!snap?.syncing);
  $("tabTodo").setAttribute("aria-selected", tab === "todo");
  $("tabMuted").setAttribute("aria-selected", tab === "muted");
  $("footHint").textContent = tab === "todo" ? "Clic sur une ligne : ouvrir sur GitHub" : "Masquées localement, rien n'est envoyé à GitHub";
}

function render() {
  renderHeader();
  renderBanners();
  renderToasts();
  renderList();
}

// --- événements -------------------------------------------------------------

$("list").addEventListener("click", async (e) => {
  const rowEl = e.target.closest(".pr");
  if (!rowEl) return;
  const id = rowEl.dataset.id;
  const act = e.target.closest("button[data-act]")?.dataset.act;
  if (act === "approve") {
    await invoke("approve", { id });
  } else if (act === "mute") {
    const ref = rowEl.querySelector(".repo").textContent;
    muteToasts.push({ id, reference: ref, until: Date.now() + 5000 });
    await invoke("mute", { id });
  } else if (act === "unmute") {
    await invoke("unmute", { id });
  } else {
    await invoke("open_url", { url: rowEl.dataset.url });
  }
});

$("toasts").addEventListener("click", async (e) => {
  const cancel = e.target.closest("[data-cancel]")?.dataset.cancel;
  const unmute = e.target.closest("[data-unmute]")?.dataset.unmute;
  if (cancel) await invoke("cancel_approve", { id: cancel });
  if (unmute) {
    muteToasts = muteToasts.filter((t) => t.id !== unmute);
    await invoke("unmute", { id: unmute });
  }
});

$("banners").addEventListener("click", (e) => {
  const b = e.target.closest("[data-banner]")?.dataset.banner;
  if (b === "retry") invoke("refresh");
  if (b === "notif") invoke("open_notification_settings");
});

$("tabTodo").addEventListener("click", () => { tab = "todo"; render(); });
$("tabMuted").addEventListener("click", () => { tab = "muted"; render(); });
$("refresh").addEventListener("click", () => invoke("refresh"));
$("settings").addEventListener("click", () => invoke("open_settings"));
$("quit").addEventListener("click", () => invoke("quit"));
document.addEventListener("keydown", (e) => { if (e.key === "Escape") window.__TAURI__.window.getCurrentWindow().hide(); });

listen("snapshot", (e) => { snap = e.payload; render(); });
listen("popover-shown", () => { tab = "todo"; render(); });
invoke("snapshot").then((s) => { snap = s; render(); });

// Compte à rebours des toasts et âge « synchro il y a … »
setInterval(() => { if (snap) { renderHeader(); renderToasts(); } }, 1000);
