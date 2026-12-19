import { $, connect, invoke, planner, visibleText } from "./shared.js";

const fields = {
  geminiBase: "gemini_base_url", openaiBase: "openai_compat_base_url",
  allowCloud: "allow_cloud", allowedHosts: "allowed_hosts",
  plannerFallbacks: "planner_fallbacks", useAdv: "use_advanced_planner",
  advModel: "advanced_planner_model", advFallbacks: "advanced_fallbacks",
  sttModel: "stt_model", sttLang: "stt_language", sttFallbacks: "stt_fallbacks",
  liveModel: "live_model", liveFallbacks: "live_fallbacks", speakReplies: "speak_replies",
  grounderModel: "grounder_model", grounderFallbacks: "grounder_fallbacks",
  deciderModel: "decider_model", deciderFallbacks: "decider_fallbacks",
  displayId: "display_id", maxEdge: "max_edge", jpegQuality: "jpeg_quality", maxTurns: "max_turns",
  riskThreshold: "risk_threshold", riskFastPath: "risk_fast_path",
  avatarFollow: "avatar_follow_cursor", clearClip: "clear_clipboard_on_exit"
};
const vendors = new Map([
  ["ollama", "Avvia Ollama sul PC con un modello visivo. La porta predefinita è 11434."],
  ["lmstudio", "Carica un modello visivo e avvia il server locale di LM Studio sulla porta 1234."],
  ["vllm", "Avvia il server vLLM locale sulla porta 8000 con un modello visivo."],
  ["openai-compatible", "Inserisci l’URL base del servizio compatibile con OpenAI e, se richiesta, la chiave."],
  ["openai", "Usa api.openai.com. Abilita il cloud e inserisci la chiave OpenAI."],
  ["openrouter", "Usa openrouter.ai. Abilita il cloud e inserisci la chiave OpenRouter."]
]);
const keys = [
  ["geminiKey", "forgetGemini", "has_gemini_key"],
  ["openaiKey", "forgetOpenai", "has_openai_key"]
];
const pages = document.querySelectorAll("nav button");
const main = document.querySelector("main");
let saved;
let notes;
let windows = [];
let dirty = false;
let pending = false;
let active = false;
let windowRequest = 0;
let microphoneRequest = 0;
let setupRequired = false;
let startupError = "";

function message(text, tone = "") {
  $("statusGlyph").setAttribute("d", tone === "success" ? "m8 12 3 3 5-6" :
    tone === "warning" || tone === "error" ? "M12 7v5M12 16v.4" : "M12 11v5M12 7v.4");
  $("testResult").dataset.tone = tone;
  $("testResult").textContent = text;
  $("testResult").scrollTop = 0;
}
const fail = (error) => message(String(error), "error");

function buttons() {
  $("controls").disabled = pending || !saved;
  $("controls").setAttribute("aria-busy", String(pending));
  $("saveBtn").disabled = !saved || pending || active || (!dirty && !setupRequired);
  $("discard").hidden = !dirty;
  $("discard").disabled = pending;
  $("testBtn").disabled = !saved || pending || dirty || active;
  $("testVision").disabled = $("testBtn").disabled;
  $("importGrBtn").disabled = active;
  const changedMic = $("microphoneDevice").value !== (saved?.microphone_device ?? "");
  $("microphoneHint").hidden = !changedMic;
  $("testSpeaker").disabled = active || pending || !saved;
  $("testMicrophone").disabled = $("testSpeaker").disabled;
  $("setTargetBtn").disabled = active || !$("windowSelect").value;
  $("clearTargetBtn").disabled = active;
}

async function perform(text, task) {
  if (pending) return;
  pending = true;
  buttons();
  message(text);
  try {
    await task();
  } catch (error) {
    fail(error);
  } finally {
    pending = false;
    buttons();
  }
}

function hints() {
  const primary = $("provider").value;
  const needCloud = !$("allowCloud").checked && (
    ["openai", "openrouter"].includes(primary) ||
    (["gemini", "google", "gemini-computer-use"].includes(primary) &&
      $("geminiBase").value.startsWith("https://"))
  );
  $("providerHint").textContent = needCloud
    ? "Per un servizio remoto, abilita il cloud e inserisci la chiave API."
    : vendors.get(primary) || "Usa il test di connessione per scegliere un modello dal catalogo Gemini.";
  $("advancedHint").hidden = !$("useAdv").checked;
  $("hostsRow").hidden = !$("allowCloud").checked;
  $("cloudState").textContent = $("allowCloud").checked ? "Attivo" : "Disattivato";
  const provider = $("useAdv").checked ? $("advModel").value.split(":")[0].trim() : $("provider").value;
  const destination = provider === "openai" ? "https://api.openai.com/v1"
    : provider === "openrouter" ? "https://openrouter.ai/api/v1" : $("openaiBase").value.trim();
  $("openaiDestination").textContent = "Chiave associata a " + visibleText(destination);
}

function markDirty() {
  const draft = collect();
  dirty = !!startupError || draft.gemini_api_key !== null || draft.openai_compat_api_key !== null ||
    JSON.stringify(draft.config) !== JSON.stringify(saved);
  $("catalog").hidden = true;
  hints();
  buttons();
  idleMessage();
}

function idleMessage() {
  if (pending) return;
  if (startupError) return fail(startupError + " Salva per sostituire il file con la configurazione mostrata.");
  if (dirty) return message(active ? "Ferma la sessione prima di salvare." : "Modifiche non salvate.", "warning");
  if (active) return message("Sessione in corso. Fermala per salvare o eseguire le prove.");
  if (setupRequired) return message("Scegli un modello visivo e salva oppure importa GemRouter.");
  if (!$("connection").hidden) return message("Il test di connessione legge il catalogo senza inviare schermate.");
  if (!$("activity").hidden) return message("Gli eventi restano in memoria fino alla chiusura di Kestrel.");
  message("Le impostazioni sono aggiornate.");
}

function renderNotes() {
  $("notesList").replaceChildren();
  for (const [app, note] of notes) {
    const row = document.createElement("div");
    row.className = "row";
    const text = document.createElement("span");
    text.textContent = visibleText(app) + " · " + visibleText(note);
    const remove = document.createElement("button");
    remove.textContent = "Rimuovi";
    remove.addEventListener("click", () => {
      notes.delete(app);
      renderNotes();
      markDirty();
    });
    row.append(text, remove);
    $("notesList").append(row);
  }
}

function clearDraftKeys() {
  for (const [key, forget] of keys) {
    $(key).value = "";
    $(key).disabled = false;
    $(forget).checked = false;
  }
}

function updateTarget(snapshot) {
  $("privateStatus").textContent = snapshot.private_app
    ? visibleText(snapshot.private_app) + " · PID " + snapshot.private_pid
    : "Schermo intero";
  $("clearTargetBtn").hidden = !snapshot.private_app;
}

function fill(snapshot) {
  const c = snapshot.config;
  saved = c;
  active = snapshot.busy;
  setupRequired = !!snapshot.setup_required;
  startupError = snapshot.startup_error;
  dirty = !!startupError;
  $("currentModel").textContent = visibleText(planner(c));
  $("currentModel").title = $("currentModel").textContent;
  $("cloudBadge").textContent = c.allow_cloud ? "Cloud abilitato" : "Solo locale";
  $("cloudBadge").dataset.tone = c.allow_cloud ? "warning" : "success";
  $("monitorStatus").textContent = snapshot.monitor_available
    ? "Esc due volte per fermare tutto." + (snapshot.ptt_available ? " Ctrl+Spazio per parlare." : " Configura trascrizione e modello per attivare Ctrl+Spazio.")
    : "Scorciatoie globali non disponibili. Usa Stop sulla barra.";
  $("catalog").hidden = true;
  const separator = c.planner_model.indexOf(":");
  $("provider").value = c.planner_model.slice(0, separator).trim();
  $("plannerModel").value = c.planner_model.slice(separator + 1).trim();
  $("displayId").replaceChildren(new Option("Schermo " + c.display_id, c.display_id));
  microphoneRequest++;
  microphoneOptions([], c.microphone_device ?? "", false);
  $("audioFeedback").hidden = true;
  for (const [id, prop] of Object.entries(fields)) {
    const value = c[prop];
    if (typeof value === "boolean") $(id).checked = value;
    else $(id).value = Array.isArray(value) ? value.join(", ") : value;
  }
  clearDraftKeys();
  for (const [key, forget, hasKey] of keys) {
    $(key).placeholder = snapshot[hasKey] ? "Lascia vuoto per mantenere la chiave" : "Inserisci chiave API";
    $(forget).parentElement.hidden = !snapshot[hasKey];
  }
  $("keyBadge").textContent = snapshot.has_gemini_key ? "Chiave Gemini salvata" : "Nessuna chiave Gemini";
  $("keyBadge").dataset.tone = snapshot.has_gemini_key ? "success" : "";
  $("noteApp").value = $("noteText").value = "";
  notes = new Map(Object.entries(c.app_notes));
  renderNotes();
  updateTarget(snapshot);
  $("logBox").replaceChildren();
  snapshot.logs.slice(-200).forEach(addLog);
  hints();
  buttons();
  if (!$("privacy").hidden) refreshTargets().catch(fail);
  if (!$("models").hidden) refreshMicrophones();
}

function collect() {
  const config = {
    ...saved,
    planner_model: $("provider").value + ":" + $("plannerModel").value.trim(),
    app_notes: Object.fromEntries(notes)
  };
  // Keep the OS device identifier byte-for-byte, including whitespace.
  if ("microphone_device" in saved) config.microphone_device = $("microphoneDevice").value;
  for (const [id, prop] of Object.entries(fields)) {
    const value = $(id).value.trim();
    if (typeof saved[prop] === "boolean") config[prop] = $(id).checked;
    else if (typeof saved[prop] === "number") config[prop] = Number(value);
    else if (Array.isArray(saved[prop])) config[prop] = value.split(",").map((s) => s.trim()).filter(Boolean);
    else config[prop] = value;
  }
  const key = (name, forget) => $(forget).checked ? "" : $(name).value.trim() || null;
  return {
    config,
    gemini_api_key: key("geminiKey", "forgetGemini"),
    openai_compat_api_key: key("openaiKey", "forgetOpenai")
  };
}

function save() {
  const invalid = $("controls").querySelector("input:invalid, select:invalid");
  if (invalid) {
    showPanel(invalid.closest("section").id);
    invalid.reportValidity();
    return;
  }
  perform("Salvataggio…", async () => {
    await invoke("save_settings", { payload: collect() });
    clearDraftKeys();
    fill(await invoke("get_status"));
    message("Impostazioni salvate. Modalità ripristinata a Dry-Run.", "success");
  });
}

function testConnection() {
  showPanel("connection");
  $("catalog").hidden = true;
  perform("Lettura del catalogo modelli…", async () => {
    const models = await invoke("test_connection");
    if (!models.length) {
      message("Connessione riuscita. Il servizio non riporta modelli disponibili.", "warning");
      return;
    }
    const model = planner(saved);
    const id = model.slice(model.indexOf(":") + 1).trim().replace(/^models\//, "");
    const current = models.find((name) => name === id || name === "models/" + id);
    $("modelList").replaceChildren(...models.map((name) => new Option(visibleText(name), name)));
    if (current) $("modelList").value = current;
    $("catalogLabel").textContent = saved.use_advanced_planner ? "Modello avanzato" : "Modello principale";
    $("catalog").hidden = false;
    message(current
      ? "Connessione riuscita. Modello in catalogo. Il test non verifica la capacità visiva."
      : "Servizio raggiungibile. Scegli un modello dal catalogo e salva.",
      current ? "success" : "warning");
  });
}

function microphoneOptions(devices, selected, loaded = true) {
  const select = $("microphoneDevice");
  const names = new Set(devices.filter(Boolean));
  select.replaceChildren(new Option("Predefinito di Windows", ""));
  for (const name of names) select.add(new Option(visibleText(name), name));
  if (selected && !names.has(selected)) {
    const suffix = loaded ? "Non disponibile · " : "";
    select.add(new Option(suffix + visibleText(selected), selected));
  }
  select.value = selected;
  select.title = select.selectedOptions[0].textContent;
}

async function refreshMicrophones() {
  const request = ++microphoneRequest;
  try {
    const list = await invoke("list_microphones");
    if (request === microphoneRequest) {
      microphoneOptions(list, $("microphoneDevice").value);
      buttons();
    }
  } catch (error) {
    if (request === microphoneRequest) fail(error);
  }
}

function showMicLevel(value) {
  const meter = $("micPeak");
  // Keep the numeric peak linear, but draw a -72 to 0 dBFS meter so
  // quieter headsets are readable during a live check.
  meter.value = value > 0 ? Math.max(0, 1 + 20 * Math.log10(value) / 72) : 0;
  meter.setAttribute("aria-valuetext", value > 0 ? Math.round(20 * Math.log10(value)) + " dBFS" : "Silenzio");
}

async function testDevice(microphone) {
  if (active || pending || !saved) return;
  const result = $("audioStatus");
  const panel = $("audioFeedback");
  const meter = $("micPeak");
  const pendingText = microphone ? "Parla per 3 secondi…" : "Riproduzione del suono di prova…";
  panel.hidden = false;
  panel.dataset.recording = String(microphone);
  result.dataset.tone = "";
  result.textContent = pendingText;
  showMicLevel(0);
  meter.hidden = !microphone;
  await perform(pendingText, async () => {
    try {
      const value = microphone
        ? await invoke("test_microphone", { device: $("microphoneDevice").value })
        : await invoke("test_speaker");
      let text = "Suono di prova inviato all’uscita predefinita.";
      let tone = "success";
      if (microphone) {
        if (!Number.isFinite(value) || value < 0 || value > 1) throw new Error("Livello del microfono non valido.");
        const percent = new Intl.NumberFormat("it-IT", {style: "percent", maximumFractionDigits: 1});
        showMicLevel(value);
        meter.hidden = false;
        if (value === 0) {
          text = "Nessun segnale. Controlla che il microfono sia attivo o scegline un altro.";
          tone = "warning";
        } else if (value < 0.005) {
          text = "Segnale debole. Parla vicino al microfono e riprova.";
          tone = "warning";
        } else {
          text = "Segnale rilevato. Picco del " + percent.format(value) + ".";
        }
      }
      result.dataset.tone = tone;
      result.textContent = text;
      if ($("models").hidden) message(text, tone);
    } catch (error) {
      meter.hidden = true;
      result.textContent = String(error);
      result.dataset.tone = "error";
      throw error;
    } finally {
      panel.dataset.recording = "false";
    }
  });
  if (!$("models").hidden) idleMessage();
}

function addLog(line) {
  const box = $("logBox");
  const atEnd = box.scrollTop + box.clientHeight >= box.scrollHeight - 8;
  const row = document.createElement("div");
  row.textContent = visibleText(line);
  if (/^(?:\[[\d:.]+Z\] )?Errore|· rifiutato ·/i.test(line)) row.dataset.tone = "error";
  box.append(row);
  while (box.childElementCount > 200) box.firstElementChild.remove();
  if (atEnd) box.scrollTop = box.scrollHeight;
}

function clearWindows() {
  windowRequest++;
  windows = [];
  $("windowSelect").replaceChildren(new Option("Scegli un’app visibile", ""));
  buttons();
}

async function refreshTargets() {
  clearWindows();
  const id = windowRequest;
  const [displays, list] = await Promise.all([invoke("list_displays"), invoke("list_windows")]);
  if (id !== windowRequest) return;
  const selected = $("displayId").value;
  const display = $("displayId");
  display.replaceChildren(...displays.map((d) => new Option(
    (d.primary ? "Principale" : "Schermo " + d.id) + " · " + d.width + " × " + d.height, d.id
  )));
  if (!displays.some((d) => String(d.id) === selected)) {
    display.add(new Option("Schermo " + selected + " · Non disponibile", selected));
  }
  display.value = selected;
  // Privacy is scoped by process. Never round-trip FILETIME through a JS number.
  const seen = new Set();
  for (const w of list) {
    if (seen.has(w.pid)) continue;
    seen.add(w.pid);
    const protectedApp = w.sensitive || typeof w.start_time !== "string" || w.start_time === "0";
    const label = visibleText(w.exe_name) + " · PID " + w.pid + " · " +
      (protectedApp ? "Protetta" : visibleText(w.title).slice(0, 100));
    const option = new Option(label, String(windows.push(w) - 1));
    option.disabled = protectedApp;
    $("windowSelect").add(option);
  }
}

function applyTarget(target) {
  perform("Aggiornamento app privata…", async () => {
    await invoke("set_private_target", {
      pid: target?.pid ?? null, startTime: target?.start_time ?? null
    });
    updateTarget(await invoke("get_status"));
    $("windowSelect").value = "";
    message(target ? "App privata impostata per la sessione. Dry-Run attivo." : "La cattura interessa ora lo schermo intero. Dry-Run attivo.",
      target ? "success" : "warning");
  });
}

function showPanel(name) {
  for (const page of pages) {
    const current = page.dataset.panel === name;
    $(page.dataset.panel).hidden = !current;
    if (current) page.setAttribute("aria-current", "page");
    else page.removeAttribute("aria-current");
  }
  main.scrollTop = 0;
  if (name === "privacy" && saved) refreshTargets().catch(fail);
  else clearWindows();
  if (name === "models" && saved) refreshMicrophones();
  else microphoneRequest++;
  if (name === "activity") $("logBox").scrollTop = $("logBox").scrollHeight;
  idleMessage();
}

$("refreshMicrophones").addEventListener("click", () => {
  $("audioFeedback").hidden = true;
  idleMessage();
  refreshMicrophones();
});
$("microphoneDevice").addEventListener("change", (event) => {
  $("audioFeedback").hidden = true;
  event.target.title = event.target.selectedOptions[0].textContent;
});
$("testMicrophone").addEventListener("click", () => testDevice(true));
$("testSpeaker").addEventListener("click", () => testDevice(false));
for (const page of pages) page.addEventListener("click", () => showPanel(page.dataset.panel));
for (const input of document.querySelectorAll("input")) {
  input.autocomplete = "off";
  input.spellcheck = false;
}
$("controls").addEventListener("input", (event) => {
  const id = event.target.id;
  if (["noteApp", "noteText", "windowSelect", "modelList"].includes(id)) return;
  for (const [key, forget] of keys) {
    if (id === forget) {
      $(key).disabled = $(forget).checked;
      if ($(forget).checked) $(key).value = "";
    }
  }
  markDirty();
});
$("saveBtn").addEventListener("click", save);
$("testBtn").addEventListener("click", testConnection);
$("testVision").addEventListener("click", () => {
  perform("Verifica del modello su una figura sintetica…", async () => {
    const latency = await invoke("test_vision");
    message("Il modello ha individuato il bersaglio in " + latency + " ms. Nessuna azione eseguita.", "success");
  });
});
$("discard").addEventListener("click", () => perform("Ripristino…", async () => {
  fill(await invoke("get_status"));
  message("Modifiche annullate.");
}));
$("useModel").addEventListener("click", () => {
  const value = $("modelList").value;
  if (saved.use_advanced_planner) {
    $("advModel").value = saved.advanced_planner_model.split(":")[0] + ":" + value;
    showPanel("models");
  } else {
    $("plannerModel").value = value;
  }
  markDirty();
});
$("importGrBtn").addEventListener("click", () => $("importDialog").showModal());
$("cancelImport").addEventListener("click", () => $("importDialog").close());
$("confirmImport").addEventListener("click", () => {
  $("importDialog").close();
  perform("Importazione…", async () => {
    await invoke("import_gemrouter");
    fill(await invoke("get_status"));
    message("Profilo GemRouter importato. Cloud abilitato.", "warning");
  });
});
$("refreshWinsBtn").addEventListener("click", () => refreshTargets().catch(fail));
$("windowSelect").addEventListener("change", buttons);
$("setTargetBtn").addEventListener("click", () => {
  const target = windows[$("windowSelect").value];
  if (target) applyTarget(target);
});
$("clearTargetBtn").addEventListener("click", () => applyTarget(null));
$("addNoteBtn").addEventListener("click", () => {
  const app = $("noteApp").value.trim().toLowerCase();
  const text = $("noteText").value.trim();
  if (!app || !text) return fail("Inserisci il nome dell’app e un’istruzione.");
  for (const name of notes.keys()) if (name.toLowerCase() === app) notes.delete(name);
  notes.set(app, text);
  $("noteApp").value = $("noteText").value = "";
  renderNotes();
  markDirty();
});

connect({
  log: addLog,
  "microphone-meter": value => {
    if ($("audioFeedback").dataset.recording === "true" && Number.isFinite(value)) showMicLevel(value);
  },
  busy: (busy) => { active = busy; buttons(); idleMessage(); },
  "settings-hidden": () => {
    $("importDialog").close();
    clearDraftKeys();
    clearWindows();
    microphoneRequest++;
  },
  "settings-opened": () => {
    if (dirty) message("Modifiche non salvate. Reinserisci eventuali nuove chiavi.", "warning");
    if (saved && !$("privacy").hidden) refreshTargets().catch(fail);
    if (saved && !$("models").hidden) refreshMicrophones();
  }
}, (snapshot) => {
  fill(snapshot);
  idleMessage();
}).catch(fail);
