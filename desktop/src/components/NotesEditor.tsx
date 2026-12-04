import { useEffect, useRef } from "react";
import { useCreateBlockNote } from "@blocknote/react";
import { BlockNoteView } from "@blocknote/mantine";
import { isDarkTheme, storedTheme } from "../theme";
import { api } from "../api";

/**
 * The block editor for a page. Saves as you type. When a recording page has
 * no saved document yet, the generated notes (as Markdown) seed it.
 * Timestamp links (#t=<seconds>) inside the notes seek the audio player.
 */
export default function NotesEditor({
  pageId,
  content,
  seedMarkdown,
  onSeek,
  placeholder,
}: {
  pageId: string;
  content: string | null;
  seedMarkdown: string | null;
  onSeek?: (ms: number) => void;
  placeholder?: string;
}) {
  const editor = useCreateBlockNote({
    initialContent: parseContent(content),
    placeholders: placeholder ? { default: placeholder } : undefined,
  });
  const programmatic = useRef(false);
  const timer = useRef<number | undefined>(undefined);

  // First open of a freshly generated recording: fill from the notes.
  useEffect(() => {
    if (content || !seedMarkdown) return;
    programmatic.current = true;
    const blocks = editor.tryParseMarkdownToBlocks(seedMarkdown);
    editor.replaceBlocks(editor.document, blocks);
    programmatic.current = false;
    api.updatePageContent(pageId, JSON.stringify(editor.document), false).catch(() => {});
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  useEffect(() => () => window.clearTimeout(timer.current), []);

  function onChange() {
    if (programmatic.current) return;
    window.clearTimeout(timer.current);
    timer.current = window.setTimeout(() => {
      api.updatePageContent(pageId, JSON.stringify(editor.document), true).catch(() => {});
    }, 600);
  }

  function onClickCapture(e: React.MouseEvent) {
    const a = (e.target as HTMLElement).closest("a");
    const href = a?.getAttribute("href") ?? "";
    if (href.startsWith("#t=")) {
      e.preventDefault();
      e.stopPropagation();
      onSeek?.(Number(href.slice(3)) * 1000);
    }
  }

  return (
    <div className="notes-editor" onClickCapture={onClickCapture}>
      <BlockNoteView editor={editor} theme={isDarkTheme(storedTheme()) ? "dark" : "light"} onChange={onChange} />
    </div>
  );
}

function parseContent(content: string | null) {
  if (!content) return undefined;
  try {
    const blocks = JSON.parse(content);
    return Array.isArray(blocks) && blocks.length ? blocks : undefined;
  } catch {
    return undefined;
  }
}
