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

// Regroupement de la liste « À revoir », mémorisé dans ce webview.
const GROUP_KEY = "greener.groupBy";
let groupBy = "repo";
try { groupBy = localStorage.getItem(GROUP_KEY) || "repo"; } catch {}

// Groupes repliés, par mode de regroupement (« repo:owner/name », « author:login »…).
const COLLAPSED_KEY = "greener.collapsed";
let collapsed = new Set();
try { collapsed = new Set(JSON.parse(localStorage.getItem(COLLAPSED_KEY) || "[]")); } catch {}
function toggleGroup(id) {
  if (!collapsed.delete(id)) collapsed.add(id);
  try { localStorage.setItem(COLLAPSED_KEY, JSON.stringify([...collapsed])); } catch {}
  renderList();
}

/** Groupes [{ key, label, mono, prs }] dans l'ordre d'affichage. */
function groups(prs) {
  if (groupBy === "reason") {
    // Ordre fixe des raisons ; les PRs arrivent déjà triées par le backend.
    const order = ["ReviewRequested", "Mentioned", "Favorite"];
    return order
      .map((r) => ({ key: r, label: REASON_LABEL[r], mono: false, prs: prs.filter((p) => p.reasons[0] === r) }))
      .filter((g) => g.prs.length);
  }
  const keyOf = groupBy === "author" ? (p) => p.author : (p) => p.repo;
  const map = new Map();
  for (const p of prs) {
    const k = keyOf(p);
    if (!map.has(k)) map.set(k, []);
    map.get(k).push(p);
  }
  return [...map.entries()]
    .sort(([a], [b]) => a.localeCompare(b, "fr", { sensitivity: "base" }))
    .map(([k, list]) => ({
      key: k,
      label: groupBy === "author" ? `@${k}` : k,
      mono: true,
      prs: list.sort((a, b) => new Date(b.created_at) - new Date(a.created_at)),
    }));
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
        <span class="repo" data-ref="${esc(pr.repo)}#${pr.number}">${!muted && groupBy === "repo" ? "" : esc(pr.repo)}#${pr.number}</span>${reasons}
        ${!muted && groupBy === "author" ? "" : `<span>@${esc(pr.author)}</span>`}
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
  list.innerHTML = groups(snap.visible)
    .map((g) => {
      const id = `${groupBy}:${g.key}`;
      const closed = collapsed.has(id);
      return `<button type="button" class="group-label${g.mono ? " mono" : ""}" data-group-id="${esc(id)}" aria-expanded="${!closed}">` +
        `<span class="chev" aria-hidden="true">▾</span>${esc(g.label)}<span class="count">${g.prs.length}</span></button>` +
        (closed ? "" : g.prs.map((p) => row(p, false)).join(""));
    })
    .join("");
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
  document.querySelectorAll("[data-group]").forEach((b) => b.setAttribute("aria-pressed", b.dataset.group === groupBy));
  document.querySelector(".group-by").hidden = tab !== "todo";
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
  const groupId = e.target.closest("[data-group-id]")?.dataset.groupId;
  if (groupId) { toggleGroup(groupId); return; }
  const rowEl = e.target.closest(".pr");
  if (!rowEl) return;
  const id = rowEl.dataset.id;
  const act = e.target.closest("button[data-act]")?.dataset.act;
  if (act === "approve") {
    await invoke("approve", { id });
  } else if (act === "mute") {
    const ref = rowEl.querySelector(".repo").dataset.ref;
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

document.querySelector(".group-by").addEventListener("click", (e) => {
  const g = e.target.closest("[data-group]")?.dataset.group;
  if (!g) return;
  groupBy = g;
  try { localStorage.setItem(GROUP_KEY, g); } catch {}
  render();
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
