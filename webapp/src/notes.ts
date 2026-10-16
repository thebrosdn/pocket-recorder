// Notes from a transcript with Claude, called directly from the browser with
// the user's own key (this is a single-user app on their own phone).

import Anthropic from "@anthropic-ai/sdk";
import type { Notes } from "./db";

const MODEL = "claude-opus-5-5";

const SYSTEM_PROMPT = `You write notes from recordings made on a pocket voice recorder: lectures and classes heard from a few metres away, meetings, and close conversations.

The transcript was produced by Whisper from a small microphone, so expect mis-heard words, missing punctuation and occasional nonsense during noise. Read through those errors to what was meant, but never add facts that are not in the recording. Write the notes in the language the transcript is in.

- title: short and specific, under 10 words
- summary: 3 to 5 lines of plain prose
- key_points: the ideas, facts, decisions and numbers worth keeping
- action_items: tasks, deadlines, homework or follow-ups that were mentioned, with who and when if stated. Empty list if there are none.`;

const NOTES_SCHEMA = {
  type: "object",
  properties: {
    title: { type: "string" },
    summary: { type: "string" },
    key_points: { type: "array", items: { type: "string" } },
    action_items: { type: "array", items: { type: "string" } },
  },
  required: ["title", "summary", "key_points", "action_items"],
  additionalProperties: false,
} as const;

export async function writeNotes(transcript: string, apiKey: string): Promise<Notes> {
  const client = new Anthropic({ apiKey, dangerouslyAllowBrowser: true });
  try {
    const response = await client.beta.messages.create({
      model: MODEL,
      max_tokens: 16000,
      system: SYSTEM_PROMPT,
      messages: [{ role: "user", content: `<transcript>\n${transcript}\n</transcript>` }],
      output_config: { effort: "medium", format: { type: "json_schema", schema: NOTES_SCHEMA } },
      // If the model declines (rare for this content), the API retries on a
      // fallback model within the same call.
      betas: ["server-side-fallback-2026-07-01"],
      fallbacks: "default",
    });
    if (response.stop_reason === "refusal") throw new Error("Claude declined to write notes for this recording.");
    if (response.stop_reason === "max_tokens") throw new Error("The notes were cut off. Try again.");
    const text = response.content.find((b) => b.type === "text");
    if (!text || text.type !== "text") throw new Error("Claude returned no notes.");
    return JSON.parse(text.text) as Notes;
  } catch (e) {
    if (e instanceof Anthropic.AuthenticationError) throw new Error("Anthropic rejected the API key. Check it in Settings.");
    if (e instanceof Anthropic.RateLimitError) throw new Error("Anthropic rate limit hit. Wait a minute and try again.");
    if (e instanceof Anthropic.APIConnectionError) throw new Error("Could not reach Anthropic. Are you online?");
    throw e;
  }
}
