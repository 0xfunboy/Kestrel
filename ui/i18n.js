// Keep localized labels separate from command values, user data and model output.
export function setLanguage(code) {
  document.documentElement.lang = code === "it" ? "it" : "en";
}

export const language = () => document.documentElement.lang === "it" ? "it" : "en";
export const t = (en, it) => language() === "it" ? it : en;

// Capture the English UI once, before inserting provider results or user data.
// Localize only marked text and attributes. Never replace controls or their values.
const labels = [...document.querySelectorAll("[data-it]")].map(node => [node, node.textContent]);
const attributes = ["aria-label", "title", "placeholder", "data-empty"].flatMap(name =>
  [...document.querySelectorAll("[data-it-" + name + "]")].map(node =>
    [node, name, node.getAttribute(name), node.getAttribute("data-it-" + name)]
  )
);

export function localize(code) {
  setLanguage(code);
  for (const [node, en] of labels) node.textContent = t(en, node.dataset.it);
  for (const [node, name, en, it] of attributes) node.setAttribute(name, t(en, it));
}
