import { invoke } from "@tauri-apps/api/core";
import { isTauri } from "../services/audioBridge";
import { useCallback, useState } from "react";
import { actions, notify, store, useStore, type SecondView } from "./store";

type Win = Window & typeof globalThis;
let win: Win | null = null;

export const secondWindow = () => (win && !win.closed ? win : null);

/** Open the second screen's window, or bring it to the front. The shell puts it on another display than the main window when there is one. */
export function openSecond(view?: SecondView) {
  if (secondWindow()) { if (view) actions.setSecond(view); win!.focus(); return; }
  win = window.open("about:blank", "second", "popup,width=1280,height=760") as Win | null;
  if (!win) { notify("The second screen could not be opened.", "error"); return; }
  const s = store.get();
  actions.setSecond(view ?? (s.studio?.tracks.some((t) => t.kind === "audio") ? "mixer" : s.page === "spatial" ? "mastering" : "spatial"));
}

/** Show the effects of a channel on the second screen, opening it if need be. */
export function fxOnSecond(track: string) {
  actions.showFx(track);
  openSecond("fx");
}

/** Which channel's effects are open over a mixer. While the second screen shows effects they open there instead. */
export function useFxPanel(): [string | null, (id: string | null) => void] {
  const [open, setOpen] = useState<string | null>(null);
  const away = useStore((s) => s.second === "fx");
  const set = useCallback((id: string | null) => { if (id && store.get().second === "fx") actions.showFx(id); else setOpen(id); }, []);
  return [away ? null : open, set];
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
