import { setLanguage } from "./i18n.js";

export const $ = (id) => document.getElementById(id);
export const invoke = async (command, args) => window.__TAURI__.core.invoke(command, args);
export const planner = (config) =>
  config.use_advanced_planner ? config.advanced_planner_model : config.planner_model;

// Subscribe before taking the snapshot so the first task can't outrun the listeners.
export async function connect(handlers, initialize) {
  await Promise.all(Object.entries(handlers).map(([name, callback]) =>
    window.__TAURI__.event.listen("kestrel:" + name, ({ payload }) => callback(payload))
  ));
  const snapshot = await invoke("get_status");
  setLanguage(snapshot.config?.language);
  await initialize(snapshot);
  document.documentElement.dataset.ready = "true";
}

// Keep the entire value visible and reveal invisible direction/formatting characters.
export function visibleText(value) {
  return String(value).replace(/[\p{Cf}\p{Cc}]/gu, (c) =>
    "\\u{" + c.codePointAt(0).toString(16).padStart(4, "0") + "}"
  );
}
