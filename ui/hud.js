import { $, connect, invoke, planner, visibleText } from "./shared.js";

const modes = {
  "dry-run": "Simula le azioni senza usare mouse e tastiera.",
  guide: "Mostra indicazioni sullo schermo senza eseguire azioni.",
  drive: "Drive automatico usa mouse e tastiera. Chiede conferma per azioni sensibili o dubbie.",
  background: "Invia azioni all’app privata dopo la tua conferma."
};
const modeButtons = [...$("modeSelect").querySelectorAll("button")];
const phases = {
  idle: "Pronto", listening: "In ascolto", thinking: "Analisi…",
  working: "Esecuzione", "waiting-confirm": "In attesa", paused: "Fermo",
  error: "Errore", done: "Completato"
};
let status;
let phase = "idle";
let sending = false;
let switching = false;
let startingLive = false;
let prompt = null;
let toastTimer;
let hold;
let submitted;

function render() {
  if (!status) return;
  const { mode, ptt_active: ptt, live_active: live, busy, private_app, config } = status;
  const locked = busy || live || ptt || !!prompt;
  const acting = mode === "drive" || mode === "background";
  const micEnabled = config.stt_model && config.stt_model !== "off";
  const hotkeys = status.monitor_available;
  $("phase").textContent = prompt ? "Conferma" : ptt ? phases.listening
    : locked ? (phase === "idle" ? "Avvio…" : phases[phase]) : phase === "paused" ? "Fermo" : "Pronto";
  $("phase").dataset.busy = locked;
  $("scope").textContent = private_app ? visibleText(private_app) : "Schermo " + config.display_id;
  $("cloud").textContent = config.allow_cloud ? "Cloud attivo" : "Solo locale";
  $("cloud").dataset.tone = config.allow_cloud ? "warning" : "success";
  $("scope").closest(".context").title = $("scope").textContent + " · " + $("cloud").textContent;
  $("cmdInput").placeholder = live ? "Scrivi nella sessione Live…" :
    locked ? "Richiesta in corso…" : "Chiedi a Kestrel…";
  $("cmdInput").disabled = !!prompt || (!live && locked) || switching;
  $("cmdInput").title = "Modello · " + planner(config);
  $("sendBtn").disabled = $("cmdInput").disabled || sending || !$("cmdInput").value.trim();
  $("modeSelect").dataset.acting = acting;
  for (const button of modeButtons) {
    button.disabled = locked || startingLive || sending;
    button.setAttribute("aria-disabled", String(button.disabled || switching));
    button.setAttribute("aria-pressed", String(button.value === mode));
    button.tabIndex = button.value === mode ? 0 : -1;
  }
  $("liveBtn").disabled = !!prompt || startingLive || switching || sending || (!live && locked);
  $("liveBtn").setAttribute("aria-pressed", String(live));
  $("liveBtn").title = live ? "Termina Gemini Live" : "Condividi microfono e schermo con Gemini Live";
  $("pttBtn").disabled = !!prompt || live || switching || startingLive || sending || (busy && !ptt && !hold);
  $("pttBtn").setAttribute("aria-pressed", String(ptt));
  $("pttBtn").title = micEnabled ? "Tieni premuto per parlare" + (hotkeys ? " (Ctrl+Spazio)" : "")
    : "Configura la trascrizione in Impostazioni";
  $("stopBtn").title = "Ferma tutto" + (hotkeys ? " (Esc × 2)" : "");
  $("hideBtn").disabled = locked;
  $("settingsBtn").disabled = !!prompt;
}

const set = (key) => (value) => {
  if (status) {
    status[key] = value;
    render();
  }
};

let hudHeight = 108;
function fit() {
  // The native window is bottom-anchored. Keep transparent hit area minimal.
  const height = prompt ? 300 : $("message").hidden ? 108 :
    128 + Math.max(28, Math.min(162, $("toast").scrollHeight));
  const next = Math.min(height, 300);
  if (hudHeight === next) return;
  hudHeight = next;
  invoke("resize_hud", { height: next }).catch((error) => {
    $("phase").textContent = "Errore finestra";
    $("phase").title = String(error);
  });
}

function dismiss() {
  clearTimeout(toastTimer);
  $("message").hidden = true;
  fit();
}

function show(text, tone = "") {
  if (prompt) {
    if (tone === "error") $("confirmError").textContent = String(text);
    return;
  }
  clearTimeout(toastTimer);
  $("toast").textContent = String(text);
  $("toast").scrollTop = 0;
  $("message").dataset.tone = tone;
  $("message").hidden = false;
  fit();
  if (tone !== "error") toastTimer = setTimeout(dismiss, Math.max(9000, String(text).length * 60));
}
const fail = (error) => show(error, "error");

async function submit(event) {
  event.preventDefault();
  const text = $("cmdInput").value.trim();
  if (!text || $("sendBtn").disabled) return;
  const request = { text };
  submitted = status.live_active ? null : request;
  sending = true;
  dismiss();
  render();
  try {
    await invoke("submit_text", { text });
    if ($("cmdInput").value.trim() === text && !request.failed) $("cmdInput").value = "";
  } catch (error) {
    submitted = null;
    fail(error);
  } finally {
    sending = false;
    render();
  }
}

async function changeMode(button) {
  if (switching || button.disabled || !status) return;
  if (button.value === status.mode) {
    show(modes[status.mode]);
    return;
  }
  switching = true;
  render();
  try {
    status.mode = await invoke("set_mode", { mode: button.value });
    show(modes[status.mode]);
  } catch (error) {
    fail(error);
    if (button === document.activeElement) {
      modeButtons.find((b) => b.value === status.mode)?.focus({ preventScroll: true });
    }
  } finally {
    switching = false;
    render();
  }
}

async function toggleLive() {
  if ($("liveBtn").disabled) return;
  startingLive = true;
  render();
  dismiss();
  try {
    // The backend emits live-state on startup, failure, and teardown.
    await invoke("toggle_live");
  } catch (error) {
    fail(error);
  } finally {
    startingLive = false;
    render();
  }
}

function startHold(pointerId) {
  if (hold || $("pttBtn").disabled || status.ptt_active) return;
  if (status.config.stt_model === "off" || !status.config.stt_model) {
    show("Per parlare, imposta un modello di trascrizione in Impostazioni → Modelli e voce.");
    return;
  }
  if (pointerId !== null) $("pttBtn").setPointerCapture(pointerId);
  dismiss();
  const current = { pointerId, ready: invoke("start_ptt") };
  hold = current;
  current.ready.catch((error) => {
    if (hold === current) hold = null;
    fail(error);
    render();
  });
}

async function endHold(pointerId) {
  if (!hold || (pointerId !== undefined && hold.pointerId !== pointerId)) return;
  const current = hold;
  hold = null;
  // A fast click may finish before start_ptt resolves or the first ptt event arrives.
  try { await current.ready; } catch { return; }
  await invoke("stop_ptt").catch(fail);
}

function closePrompt(id) {
  if (prompt?.id !== id) return;
  clearInterval(prompt.timer);
  prompt = null;
  $("confirmCard").hidden = true;
  $("confirmCmd").textContent = "";
  $("confirmReason").textContent = "";
  fit();
  render();
}

// On a long confirmation, keep approval disabled until the entire command
// and its explanation have been available for review.
function checkDetail() {
  if (!prompt) return;
  const detail = $("detail");
  const unread = detail.clientHeight === 0 ||
    detail.scrollTop + detail.clientHeight + 1 < detail.scrollHeight;
  $("scrollHint").hidden = !unread;
  $("approveBtn").disabled = unread || prompt.responding || performance.now() >= prompt.expires;
}

$("detail").addEventListener("scroll", checkDetail);
new ResizeObserver(checkDetail).observe($("detail"));

async function respond(approved) {
  if (!prompt || prompt.responding || (approved && $("approveBtn").disabled)) return;
  const current = prompt;
  current.responding = true;
  $("approveBtn").disabled = $("denyBtn").disabled = true;
  try {
    await invoke("respond_confirm", {
      id: current.id,
      approved: approved && performance.now() < current.expires
    });
    closePrompt(current.id);
  } catch (error) {
    if (prompt !== current) return;
    $("confirmError").textContent = String(error);
    current.responding = false;
    $("denyBtn").disabled = false;
    checkDetail();
  }
}

function requestConfirmation(req) {
  if (prompt) {
    // A concurrent request must never replace a command under the pointer.
    if (prompt.id !== req.id) invoke("respond_confirm", { id: req.id, approved: false }).catch(fail);
    return;
  }
  clearTimeout(toastTimer);
  $("message").hidden = true;
  const expires = performance.now() + req.countdown_s * 1000;
  const tick = () => {
    const secs = Math.max(0, Math.ceil((expires - performance.now()) / 1000));
    $("confirmTimer").textContent = secs + " s";
    if (secs === 0) {
      clearInterval(prompt.timer);
      $("approveBtn").disabled = true;
      respond(false);
    }
  };
  prompt = { id: req.id, expires, timer: setInterval(tick, 250) };
  $("confirmCmd").textContent = visibleText(req.command);
  $("confirmReason").textContent = visibleText(req.reason) +
    (typeof req.risk === "number" ? " · Rischio stimato " + Math.round(req.risk * 100) + "%" : "");
  $("confirmError").textContent = "";
  const selected = modeButtons.find((button) => button.value === status.mode);
  $("confirmTarget").textContent = selected.textContent.trim() + " · " + $("scope").textContent;
  $("denyBtn").disabled = false;
  $("confirmCard").hidden = false;
  $("detail").scrollTop = 0;
  checkDetail();
  tick();
  render();
  fit();
  $("denyBtn").focus({ preventScroll: true });
}

$("command").addEventListener("submit", submit);
$("cmdInput").addEventListener("input", render);
for (const [index, button] of modeButtons.entries()) {
  button.title = modes[button.value];
  button.setAttribute("aria-description", button.title);
  button.addEventListener("click", () => changeMode(button));
  // Browsing the toolbar with arrows must never enable desktop control.
  button.addEventListener("keydown", (event) => {
    const last = modeButtons.length - 1;
    const next = {
      ArrowLeft: index === 0 ? last : index - 1,
      ArrowRight: index === last ? 0 : index + 1,
      Home: 0,
      End: last
    }[event.key];
    if (!Number.isInteger(next)) return;
    event.preventDefault();
    modeButtons.forEach((b, i) => { b.tabIndex = i === next ? 0 : -1; });
    modeButtons[next].focus({ preventScroll: true });
  });
}
$("liveBtn").addEventListener("click", toggleLive);
$("settingsBtn").addEventListener("click", () => invoke("open_settings").catch(fail));
$("hideBtn").addEventListener("click", () => window.__TAURI__.window.getCurrentWindow().hide().catch(fail));
$("stopBtn").addEventListener("click", () => {
  hold = null;
  invoke("stop_all").catch(fail);
});
$("clearBtn").addEventListener("click", () => invoke("clear_overlay").catch(fail));
$("dismiss").addEventListener("click", dismiss);
$("denyBtn").addEventListener("click", () => respond(false));
$("approveBtn").addEventListener("click", () => respond(true));
document.addEventListener("keydown", (e) => {
  if (e.key !== "Escape" || e.isComposing || e.repeat) return;
  if (prompt) respond(false);
  else dismiss();
});

$("pttBtn").addEventListener("pointerdown", (e) => {
  if (e.button === 0 && e.isPrimary) startHold(e.pointerId);
});
for (const name of ["pointerup", "pointercancel", "lostpointercapture"]) {
  $("pttBtn").addEventListener(name, (e) => endHold(e.pointerId));
}
$("pttBtn").addEventListener("keydown", (e) => {
  if ((e.key === " " || e.key === "Enter") && !e.ctrlKey && !e.repeat) {
    e.preventDefault();
    startHold(null);
  }
});
window.addEventListener("keyup", (e) => {
  if (e.key === " " || e.key === "Enter") endHold(null);
});
window.addEventListener("blur", () => endHold());
document.addEventListener("visibilitychange", () => { if (document.hidden) endHold(); });

connect({
  mode: set("mode"),
  "private-app": set("private_app"),
  busy: (busy) => {
    if (busy) phase = "idle";
    else submitted = null;
    set("busy")(busy);
  },
  "live-state": set("live_active"),
  ptt: (ptt) => {
    if (!ptt) hold = null;
    set("ptt_active")(ptt);
  },
  "avatar-state": (value) => { phase = value; render(); },
  "trigger-live": toggleLive,
  "overlay-mark": (mark) => { $("clearBtn").hidden = !mark || mark.kind === "clear"; },
  "settings-changed": () => invoke("get_status").then(applyStatus).catch(fail),
  say: (text) => show(text),
  done: (text) => show(text, "success"),
  error: (error) => {
    if (submitted) {
      submitted.failed = true;
      if (!$("cmdInput").value) $("cmdInput").value = submitted.text;
    }
    fail(error);
  },
  transcript: (text) => show(text),
  "confirm-request": requestConfirmation,
  "confirm-closed": closePrompt
}, applyStatus).catch(fail);

function applyStatus(snapshot) {
  status = snapshot;
  render();
  if (status.startup_error) fail(status.startup_error);
  else if (!status.monitor_available) fail("Scorciatoie globali non disponibili. Usa Stop sulla barra.");
  else dismiss();
}
