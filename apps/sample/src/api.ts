// The screens' link to the store: the app's commands inside Tauri, or the
// test bridge's two routes in a plain browser.
import { invoke } from "@tauri-apps/api/core";

export type Answer = { status: number; body: any };

type Raw = { status: number; body: string };

const inApp = "__TAURI_INTERNALS__" in window;

export async function request(method: string, path: string, body?: unknown): Promise<Answer> {
  const sent = body === undefined ? null : JSON.stringify(body);
  const raw: Raw = inApp
    ? await invoke<Raw>("request", { method, path, body: sent })
    : await (
        await fetch("/request", {
          method: "POST",
          headers: { "content-type": "application/json" },
          body: JSON.stringify({ method, path, body: sent }),
        })
      ).json();
  return { status: raw.status, body: raw.body ? JSON.parse(raw.body) : null };
}

export async function appTypes(): Promise<string[]> {
  return inApp ? invoke<string[]>("types") : (await fetch("/types")).json();
}
