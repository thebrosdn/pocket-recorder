// The LLM's notes JSON (see core/src/recipes.rs) as Markdown for the editor.

interface Timed {
  text: string;
  at: string;
}
interface Point extends Timed {
  /** point | definition | example | formula | important | exam; absent in older notes. */
  kind?: string;
}
export interface Notes {
  title: string;
  summary: string;
  tags: string[];
  sections: { heading: string; points: Point[] }[];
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

/** Markdown has no highlight; keep the words, drop the markers. */
function plain(t: string): string {
  return esc(t).replace(/==(.+?)==/g, "$1");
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
    for (const p of s.points ?? []) out.push(`- ${plain(p.text)}${stamp(p.at)}`);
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

// ---------------------------------------------------------------- colour-coded blocks

type Color = "default" | "gray" | "brown" | "red" | "orange" | "yellow" | "green" | "blue" | "purple" | "pink";
interface Styles {
  bold?: boolean;
  italic?: boolean;
  textColor?: Color;
  backgroundColor?: Color;
}
type Inline =
  | { type: "text"; text: string; styles: Styles }
  | { type: "link"; href: string; content: { type: "text"; text: string; styles: Styles }[] };
export interface SeedBlock {
  type: "paragraph" | "heading" | "bulletListItem" | "quote";
  props?: Record<string, string | number>;
  content: Inline[];
}

/** What each kind of point looks like: a coloured label, and colours for the text. */
const KINDS: Record<string, { label: string; color: Color; text?: Styles }> = {
  definition: { label: "Definition", color: "blue" },
  example: { label: "Example", color: "green" },
  formula: { label: "Formula", color: "purple", text: { textColor: "purple" } },
  important: { label: "Key idea", color: "red", text: { bold: true } },
  exam: { label: "Exam", color: "orange", text: { backgroundColor: "orange" } },
};

/** "**term**" becomes bold blue, "==phrase==" gets a yellow highlight. */
function inline(text: string, base: Styles = {}): Inline[] {
  const out: Inline[] = [];
  const re = /\*\*(.+?)\*\*|==(.+?)==/g;
  let last = 0;
  let m: RegExpExecArray | null;
  const t = esc(text);
  while ((m = re.exec(t))) {
    if (m.index > last) out.push({ type: "text", text: t.slice(last, m.index), styles: { ...base } });
    if (m[1]) out.push({ type: "text", text: m[1], styles: { ...base, bold: true, textColor: "blue" } });
    else out.push({ type: "text", text: m[2], styles: { ...base, backgroundColor: "yellow" } });
    last = re.lastIndex;
  }
  if (last < t.length) out.push({ type: "text", text: t.slice(last), styles: { ...base } });
  return out;
}

function stampInline(at: string): Inline[] {
  const s = atToSeconds(at);
  if (s == null) return [];
  return [
    { type: "text", text: " ", styles: {} },
    { type: "link", href: `#t=${s}`, content: [{ type: "text", text: at.replace(/[[\]]/g, "").trim(), styles: {} }] },
  ];
}

/** The generated notes as editor blocks, colour-coded by kind of point. */
export function notesToBlocks(json: string | null): SeedBlock[] | null {
  if (!json) return null;
  let n: Notes;
  try {
    n = JSON.parse(json);
  } catch {
    return null;
  }
  const out: SeedBlock[] = [];
  const heading = (text: string, color?: Color): SeedBlock => ({
    type: "heading",
    props: { level: 3, ...(color ? { textColor: color } : {}) },
    content: [{ type: "text", text: esc(text), styles: {} }],
  });
  if (n.summary) out.push({ type: "quote", content: inline(n.summary, { italic: true }) });
  for (const s of n.sections ?? []) {
    out.push(heading(s.heading));
    for (const p of s.points ?? []) {
      const k = p.kind ? KINDS[p.kind] : undefined;
      const label: Inline[] = k ? [{ type: "text", text: `${k.label}: `, styles: { bold: true, textColor: k.color } }] : [];
      out.push({ type: "bulletListItem", content: [...label, ...inline(p.text, k?.text), ...stampInline(p.at)] });
    }
  }
  if (n.decisions?.length) {
    out.push(heading("Decisions", "green"));
    for (const d of n.decisions)
      out.push({
        type: "bulletListItem",
        content: [{ type: "text", text: "✓ ", styles: { bold: true, textColor: "green" } }, ...inline(d.text), ...stampInline(d.at)],
      });
  }
  if (n.key_terms?.length) {
    out.push(heading("Key terms", "blue"));
    for (const k of n.key_terms)
      out.push({
        type: "bulletListItem",
        content: [{ type: "text", text: esc(k.term), styles: { bold: true, textColor: "blue" } }, { type: "text", text: ": ", styles: {} }, ...inline(k.definition)],
      });
  }
  return out;
}
