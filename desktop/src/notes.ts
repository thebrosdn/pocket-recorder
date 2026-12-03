// The LLM's notes JSON (see core/src/recipes.rs) as Markdown for the editor.

interface Timed {
  text: string;
  at: string;
}
export interface Notes {
  title: string;
  summary: string;
  tags: string[];
  sections: { heading: string; points: Timed[] }[];
  key_terms: { term: string; definition: string }[];
  decisions: Timed[];
}

export function atToSeconds(at: string): number | null {
  const parts = at.replace(/[[\]]/g, "").trim().split(":");
  if (!parts[0]) return null;
  let s = 0;
  for (const p of parts) {
    const n = Number(p);
    if (Number.isNaN(n)) return null;
    s = s * 60 + n;
  }
  return Math.floor(s);
}

function stamp(at: string): string {
  const s = atToSeconds(at);
  return s == null ? "" : ` [${at.replace(/[[\]]/g, "").trim()}](#t=${s})`;
}

function esc(t: string): string {
  return t.replace(/\n+/g, " ").trim();
}

export function notesToMarkdown(json: string | null): string | null {
  if (!json) return null;
  let n: Notes;
  try {
    n = JSON.parse(json);
  } catch {
    return null;
  }
  const out: string[] = [];
  if (n.summary) out.push(`> ${esc(n.summary)}`, "");
  for (const s of n.sections ?? []) {
    out.push(`### ${esc(s.heading)}`, "");
    for (const p of s.points ?? []) out.push(`- ${esc(p.text)}${stamp(p.at)}`);
    out.push("");
  }
  if (n.decisions?.length) {
    out.push("### Decisions", "");
    for (const d of n.decisions) out.push(`- ${esc(d.text)}${stamp(d.at)}`);
    out.push("");
  }
  if (n.key_terms?.length) {
    out.push("### Key terms", "");
    for (const k of n.key_terms) out.push(`- **${esc(k.term)}**: ${esc(k.definition)}`);
    out.push("");
  }
  return out.join("\n");
}
