// Réglages Greener : chaque modification est enregistrée aussitôt.
const { invoke } = window.__TAURI__.core;
const { listen } = window.__TAURI__.event;

/** Auteurs automatiques proposés en un clic (syntaxe de recherche GitHub). */
const BOT_PRESETS = [
  { label: "Dependabot", author: "app/dependabot" },
  { label: "Renovate", author: "app/renovate" },
  { label: "GitHub Actions", author: "app/github-actions" },
];

let view = null; // SettingsView renvoyée par le backend
const $ = (id) => document.getElementById(id);

function esc(s) {
  return String(s).replace(/[&<>"']/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" }[c]));
}

function getKey(obj, path) { return path.split(".").reduce((o, k) => o[k], obj); }
function setKey(obj, path, v) {
  const keys = path.split(".");
  const last = keys.pop();
  keys.reduce((o, k) => o[k], obj)[last] = v;
}

// --- enregistrement ---------------------------------------------------------

let savedTimer = null;
async function save(mutate) {
  const next = structuredClone(view.config);
  mutate(next);
  try {
    view.config = await invoke("save_settings", { config: next });
    $("saved").hidden = false;
    clearTimeout(savedTimer);
    savedTimer = setTimeout(() => { $("saved").hidden = true; }, 1500);
    return null;
  } catch (e) {
    return String(e);
  } finally {
    render();
  }
}

// --- rendu ------------------------------------------------------------------

function renderGeneral() {
  $("login").textContent = view.login ?? (view.token_error ? "Non connecté" : "…");
  const src = view.token_source;
  $("tokenSource").textContent = !src ? "" : src.kind === "gh_cli" ? "Token lu via le CLI gh" : `Token lu dans la variable ${src.name}`;
  const ok = !view.token_error;
  $("acctStatus").textContent = ok ? "Connecté" : "Déconnecté";
  $("acctStatus").classList.toggle("bad", !ok);
  $("tokenError").hidden = ok;
  $("tokenError").textContent = view.token_error ?? "";
  $("autostart").checked = view.autostart;
  const iv = $("interval");
  const val = String(view.config.poll_interval_secs);
  if (![...iv.options].some((o) => o.value === val)) iv.add(new Option(`${Math.round(view.config.poll_interval_secs / 60)} min`, val));
  iv.value = val;
  $("configPath").textContent = view.config_path;
}

function renderSwitches() {
  document.querySelectorAll("input[data-key]").forEach((el) => { el.checked = !!getKey(view.config, el.dataset.key); });
}

function renderList(el, items, kind) {
  el.innerHTML = items.map((x) => {
    const label = kind === "fav"
      ? `<a href="#" data-open="https://github.com/${esc(x)}/pulls">${esc(x)}</a>`
      : `<span>${esc(x)}</span>`;
    return `<div class="item">${label}<button type="button" class="remove" data-remove-${kind}="${esc(x)}" title="Retirer" aria-label="Retirer ${esc(x)}">×</button></div>`;
  }).join("");
}

function renderSources() {
  renderList($("favorites"), view.config.favorites, "fav");
  const disabled = !view.config.sources.favorites;
  $("favorites").style.opacity = disabled ? ".55" : "";
}

function renderFilters() {
  const authors = view.config.filters.skip_authors;
  $("botPresets").innerHTML = BOT_PRESETS.map((b) => {
    const on = authors.some((a) => a.toLowerCase() === b.author);
    return `<button type="button" class="chip" aria-pressed="${on}" data-preset="${b.author}">${b.label}</button>`;
  }).join("");
  const presets = new Set(BOT_PRESETS.map((b) => b.author));
  renderList($("authors"), authors.filter((a) => !presets.has(a.toLowerCase())), "author");
}

function renderNotifications() {
  const el = $("notifStatus");
  const p = view.notifications;
  const map = {
    granted: ["ok", "Notifications autorisées.", false],
    denied: ["bad", "Notifications désactivées pour Greener dans les réglages du système.", true],
    unavailable: ["bad", "Notifications indisponibles : l'app ne tourne pas depuis son bundle (mode dev).", false],
    unknown: ["", "Autorisation des notifications en attente.", true],
  };
  const [cls, text, button] = map[p] ?? map.unknown;
  el.className = `notif-status ${cls}`;
  el.innerHTML = `<span>${text}</span>${button ? `<button type="button" class="btn" id="openNotif">Ouvrir les réglages du système</button>` : ""}`;
  if (document.activeElement !== $("approveComment")) $("approveComment").value = view.config.approve_comment ?? "";
}

function render() {
  if (!view) return;
  renderGeneral();
  renderSwitches();
  renderSources();
  renderFilters();
  renderNotifications();
}

// --- navigation -------------------------------------------------------------

document.querySelector(".side").addEventListener("click", (e) => {
  const b = e.target.closest(".nav");
  if (!b) return;
  document.querySelectorAll(".nav").forEach((n) => n.classList.toggle("on", n === b));
  document.querySelectorAll(".pane").forEach((p) => { p.hidden = p.id !== `pane-${b.dataset.pane}`; });
});

// --- interactions -------------------------------------------------------------

document.addEventListener("change", (e) => {
  const key = e.target.dataset?.key;
  if (key) save((c) => setKey(c, key, e.target.checked));
});

$("interval").addEventListener("change", (e) => save((c) => { c.poll_interval_secs = Number(e.target.value); }));

$("autostart").addEventListener("change", async (e) => {
  try { view.autostart = await invoke("set_autostart", { enabled: e.target.checked }); }
  catch (err) { view.autostart = !e.target.checked; alertInline("tokenError", `Lancement au démarrage : ${err}`); }
  render();
});

$("reconnect").addEventListener("click", async (e) => {
  e.target.disabled = true;
  try { view = await invoke("reconnect"); render(); } finally { e.target.disabled = false; }
});

$("favForm").addEventListener("submit", async (e) => {
  e.preventDefault();
  const input = $("favInput"), btn = $("favAdd"), err = $("favError");
  const raw = input.value.trim();
  if (!raw) return;
  btn.disabled = true; btn.textContent = "Vérification…"; err.hidden = true;
  try {
    const exact = await invoke("check_repo", { repo: raw });
    if (view.config.favorites.some((f) => f.toLowerCase() === exact.toLowerCase())) {
      alertInline("favError", `${exact} est déjà dans les favoris.`);
    } else {
      const problem = await save((c) => c.favorites.push(exact));
      if (problem) alertInline("favError", problem); else input.value = "";
    }
  } catch (ex) {
    alertInline("favError", String(ex));
  } finally {
    btn.disabled = false; btn.textContent = "Ajouter";
  }
});

$("favorites").addEventListener("click", (e) => {
  const rm = e.target.closest("[data-remove-fav]")?.dataset.removeFav;
  if (rm) save((c) => { c.favorites = c.favorites.filter((f) => f !== rm); });
  const open = e.target.closest("[data-open]")?.dataset.open;
  if (open) { e.preventDefault(); invoke("open_url", { url: open }); }
});

$("botPresets").addEventListener("click", (e) => {
  const author = e.target.closest("[data-preset]")?.dataset.preset;
  if (!author) return;
  save((c) => {
    const list = c.filters.skip_authors;
    const i = list.findIndex((a) => a.toLowerCase() === author);
    if (i >= 0) list.splice(i, 1); else list.push(author);
  });
});

$("authors").addEventListener("click", (e) => {
  const rm = e.target.closest("[data-remove-author]")?.dataset.removeAuthor;
  if (rm) save((c) => { c.filters.skip_authors = c.filters.skip_authors.filter((a) => a !== rm); });
});

$("authorForm").addEventListener("submit", (e) => {
  e.preventDefault();
  const v = $("authorInput").value.trim();
  if (!v) return;
  save((c) => c.filters.skip_authors.push(v)).then(() => { $("authorInput").value = ""; });
});

$("approveComment").addEventListener("change", (e) => save((c) => { c.approve_comment = e.target.value; }));

document.addEventListener("click", (e) => {
  if (e.target.id === "openNotif") invoke("open_notification_settings");
});

function alertInline(id, msg) {
  const el = $(id);
  el.textContent = msg;
  el.hidden = false;
}

// Mises à jour venant du reste de l'app (login, autorisation des notifications).
listen("snapshot", (e) => {
  if (!view) return;
  view.login = e.payload.login ?? view.login;
  view.notifications = e.payload.notifications;
  renderGeneral();
  renderNotifications();
});

invoke("get_settings").then((v) => { view = v; render(); });
