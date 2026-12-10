// Rust 側のコマンド呼び出し
import { invoke } from "@tauri-apps/api/core";
import type { Issue } from "./lib/issues";

export interface Entry {
  path: string;
  name: string;
  is_dir: boolean;
}

export interface ImportSummary {
  notes: number;
  images: number;
  skipped: number;
  renamed: number;
  converted: number;
  errors: string[];
}

export interface SyncInfo {
  configured: boolean;
  bucket: string;
  prefix: string;
  last: string | null;
}

export interface SyncSummary {
  uploaded: number;
  downloaded: number;
  deleted_local: number;
  deleted_remote: number;
  conflicts: string[];
  retry: number;
  at: string;
}

export const api = {
  vaultOpen: (path: string) => invoke<string>("vault_open", { path }),
  vaultList: () => invoke<Entry[]>("vault_list"),
  vaultReadAll: () => invoke<{ path: string; content: string }[]>("vault_read_all"),
  noteRead: (path: string) => invoke<string>("note_read", { path }),
  noteWrite: (path: string, content: string) => invoke<void>("note_write", { path, content }),
  noteCreate: (path: string, content: string) => invoke<void>("note_create", { path, content }),
  folderCreate: (path: string) => invoke<void>("folder_create", { path }),
  entryRename: (from: string, to: string) => invoke<void>("entry_rename", { from, to }),
  entryDelete: (path: string) => invoke<void>("entry_delete", { path }),
  cryptProbe: (path: string) => invoke<"vault" | "empty" | "other">("crypt_probe", { path }),
  cryptCreate: (path: string) => invoke<string>("crypt_create", { path }),
  cryptOpen: (path: string) => invoke<string>("crypt_open", { path }),
  cryptUnlock: (path: string, secret: string) => invoke<string>("crypt_unlock", { path, secret }),
  cryptNewRecovery: () => invoke<string>("crypt_new_recovery"),
  cryptJoin: (path: string, code: string) => invoke<string>("crypt_join", { path, code }),
  syncInfo: () => invoke<SyncInfo>("sync_info"),
  syncSetup: (account: string, bucket: string, accessKey: string, secretKey: string, prefix: string) =>
    invoke<string>("sync_setup", { account, bucket, accessKey, secretKey, prefix }),
  syncJoin: (code: string) => invoke<SyncInfo>("sync_join", { code }),
  syncCode: () => invoke<string>("sync_code"),
  syncDisconnect: () => invoke<void>("sync_disconnect"),
  syncNow: () => invoke<SyncSummary | null>("sync_now"),
  importPaths: (paths: string[], dest: string) => invoke<ImportSummary>("import_paths", { paths, dest }),
  importInbox: () => invoke<ImportSummary | null>("import_inbox"),
  absPath: (path: string) => invoke<string>("abs_path", { path }),
  listDirs: (path: string) => invoke<{ path: string; parent: string | null; dirs: string[]; notes: number }>("list_dirs", { path }),
  platform: () => invoke<string>("platform"),
  openInDefaultApp: (path: string) => invoke<void>("open_in_default_app", { path }),
  workspaceLoad: () => invoke<string | null>("workspace_load"),
  workspaceSave: (json: string) => invoke<void>("workspace_save", { json }),
  settingsLoad: () => invoke<string | null>("settings_load"),
  settingsSave: (json: string) => invoke<void>("settings_save", { json }),
  attachmentImport: (path: string, shrink: boolean) => invoke<string>("attachment_import", { path, shrink }),
  attachmentSave: (name: string, dataBase64: string, shrink: boolean) => invoke<string>("attachment_save", { name, dataBase64, shrink }),
  secretSet: (provider: string, key: string) => invoke<void>("secret_set", { provider, key }),
  secretHas: (provider: string) => invoke<boolean>("secret_has", { provider }),
  secretDelete: (provider: string) => invoke<void>("secret_delete", { provider }),
  aiCheck: (req: { provider: string; model: string; base_url: string | null; text: string; mode: "typo" | "facts" }) =>
    invoke<Issue[]>("ai_check", { req }),
  aiChat: (req: {
    provider: string;
    model: string;
    base_url: string | null;
    messages: { role: "user" | "assistant"; content: string }[];
    note_name: string | null;
    note_text: string | null;
  }) => invoke<string>("ai_chat", { req }),
  aiListModels: (providerId: string, baseUrl: string | null) => invoke<string[]>("ai_list_models", { providerId, baseUrl }),
};

function rawError(e: unknown): string {
  return typeof e === "string" ? e : e instanceof Error ? e.message : JSON.stringify(e);
}

/** 通信そのものの失敗（ネットにつながらない等）か */
export function isOffline(e: unknown): boolean {
  return rawError(e).startsWith("OFFLINE:");
}

export function errorText(e: unknown): string {
  const t = rawError(e);
  return t.startsWith("OFFLINE:") ? t.slice(8) : t;
}

export async function fileToBase64(blob: Blob): Promise<string> {
  const buf = new Uint8Array(await blob.arrayBuffer());
  let bin = "";
  const chunk = 0x8000;
  for (let i = 0; i < buf.length; i += chunk) bin += String.fromCharCode(...buf.subarray(i, i + chunk));
  return btoa(bin);
}
