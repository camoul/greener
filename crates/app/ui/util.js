// Utilitaires partagés par le popover et les réglages.

/** Échappe une valeur avant de l'insérer dans du HTML. */
function esc(s) {
  return String(s).replace(/[&<>"']/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" }[c]));
}
