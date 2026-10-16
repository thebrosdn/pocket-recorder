// Recordings live in IndexedDB on the phone: metadata in "recs", audio in "audio".

export interface Segment {
  start: number;
  end: number;
  text: string;
}

export interface Notes {
  title: string;
  summary: string;
  key_points: string[];
  action_items: string[];
}

export type Status = "new" | "working" | "done" | "error";

export interface Rec {
  id: string; // content fingerprint, so re-importing the same file is a no-op
  name: string; // REC0007.WAV
  importedAt: number;
  size: number;
  duration: number; // seconds
  status: Status;
  progress?: string;
  error?: string;
  segments?: Segment[];
  notes?: Notes;
  checked?: boolean[]; // action items ticked off
}

const DB_NAME = "pocketrec";
let dbPromise: Promise<IDBDatabase> | null = null;

function open(): Promise<IDBDatabase> {
  dbPromise ??= new Promise((resolve, reject) => {
    const req = indexedDB.open(DB_NAME, 1);
    req.onupgradeneeded = () => {
      req.result.createObjectStore("recs", { keyPath: "id" });
      req.result.createObjectStore("audio");
    };
    req.onsuccess = () => resolve(req.result);
    req.onerror = () => reject(req.error);
  });
  return dbPromise;
}

async function run<T>(store: string, mode: IDBTransactionMode, fn: (s: IDBObjectStore) => IDBRequest<T>): Promise<T> {
  const db = await open();
  return new Promise((resolve, reject) => {
    const tx = db.transaction(store, mode);
    const req = fn(tx.objectStore(store));
    tx.oncomplete = () => resolve(req.result);
    tx.onerror = () => reject(tx.error);
    tx.onabort = () => reject(tx.error ?? new Error("storage transaction aborted"));
  });
}

export const listRecs = () => run<Rec[]>("recs", "readonly", (s) => s.getAll());
export const getRec = (id: string) => run<Rec | undefined>("recs", "readonly", (s) => s.get(id));
export const putRec = (rec: Rec) => run("recs", "readwrite", (s) => s.put(rec));
export const getAudio = (id: string) => run<Blob | undefined>("audio", "readonly", (s) => s.get(id));
export const putAudio = (id: string, blob: Blob) => run("audio", "readwrite", (s) => s.put(blob, id));

export async function deleteRec(id: string): Promise<void> {
  await run("recs", "readwrite", (s) => s.delete(id));
  await run("audio", "readwrite", (s) => s.delete(id));
}

export async function updateRec(id: string, patch: Partial<Rec>): Promise<Rec | undefined> {
  const rec = await getRec(id);
  if (!rec) return undefined;
  const next = { ...rec, ...patch };
  await putRec(next);
  return next;
}
