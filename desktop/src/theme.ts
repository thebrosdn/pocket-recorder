/** Colour themes. Each one is a set of palette overrides in themes.css. */
export const THEMES = [
  { id: "system", label: "Match Windows", swatch: ["#ffffff", "#1c1b1a"] },
  { id: "light", label: "Light", swatch: ["#ffffff", "#e7e5e4"] },
  { id: "sepia", label: "Sepia", swatch: ["#f6efe2", "#d9cdb8"] },
  { id: "dark", label: "Dark", swatch: ["#1f1e1d", "#3a3938"] },
  { id: "midnight", label: "Midnight", swatch: ["#141a26", "#2a3346"] },
] as const;

export type ThemeId = (typeof THEMES)[number]["id"];

const KEY = "ui.theme";
const darkQuery = () => window.matchMedia("(prefers-color-scheme: dark)");

export function resolveTheme(id: string): Exclude<ThemeId, "system"> {
  if (id === "light" || id === "sepia" || id === "dark" || id === "midnight") return id;
  return darkQuery().matches ? "dark" : "light";
}

export function isDarkTheme(id: string) {
  const t = resolveTheme(id);
  return t === "dark" || t === "midnight";
}

/** Applies a theme and remembers it so the next start has no white flash. */
export function applyTheme(id: string) {
  const t = resolveTheme(id);
  if (t === "light") delete document.documentElement.dataset.theme;
  else document.documentElement.dataset.theme = t;
  try {
    localStorage.setItem(KEY, id);
  } catch {
    /* not remembered */
  }
}

export function storedTheme(): string {
  try {
    return localStorage.getItem(KEY) ?? "system";
  } catch {
    return "system";
  }
}

/** Calls back when Windows switches between light and dark. */
export function onSystemThemeChange(cb: () => void) {
  const q = darkQuery();
  q.addEventListener("change", cb);
  return () => q.removeEventListener("change", cb);
}
