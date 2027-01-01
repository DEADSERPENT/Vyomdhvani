import { invoke } from "@tauri-apps/api/core";
import { isTauri } from "../services/audioBridge";
import { actions, notify, store } from "./store";

type Win = Window & typeof globalThis;
let win: Win | null = null;

export const secondWindow = () => (win && !win.closed ? win : null);

/** Open the second screen's window, or bring it to the front. The shell puts it on another display than the main window when there is one. */
export function openSecond() {
  if (secondWindow()) { win!.focus(); return; }
  win = window.open("about:blank", "second", "popup,width=1280,height=760") as Win | null;
  if (!win) { notify("The second screen could not be opened.", "error"); return; }
  const s = store.get();
  actions.setSecond(s.studio?.tracks.some((t) => t.kind === "audio") ? "mixer" : s.page === "spatial" ? "mastering" : "spatial");
}

export function closeSecond() {
  const w = secondWindow();
  win = null;
  actions.setSecond(null);
  if (!w) return;
  // the shell closes its own window: closing it from the page would leave an empty frame behind
  if (isTauri) void invoke("close_second").catch(() => w.close());
  else w.close();
}
