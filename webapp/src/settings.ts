// API keys and preferences, kept in this browser's localStorage only.

const KEY = "pocketrec.settings";

export interface Settings {
  openaiKey: string;
  anthropicKey: string;
  language: string; // "" = auto detect
}

export function loadSettings(): Settings {
  const blank: Settings = { openaiKey: "", anthropicKey: "", language: "" };
  try {
    return { ...blank, ...JSON.parse(localStorage.getItem(KEY) ?? "{}") };
  } catch {
    return blank;
  }
}

export function saveSettings(s: Settings): void {
  localStorage.setItem(KEY, JSON.stringify(s));
}

export const hasKeys = (s: Settings) => Boolean(s.openaiKey && s.anthropicKey);
