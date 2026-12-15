import { motion } from "motion/react";
import { X } from "lucide-react";
import { useEffect, useRef, useState } from "react";
import { bridge } from "../services/audioBridge";

/** What is listed, in the order a person would look for it. `id` names the file the backend reads from `licenses/`. */
const ITEMS = [
  { id: "steam-audio", title: "Steam Audio", by: "Developed by Valve Corporation.", text: "Steam Audio is distributed under the Apache License, Version 2.0. Copyright and licence notices are provided in the accompanying third-party notices." },
  { id: "steam-audio-third-party", title: "Steam Audio components", by: "Notices required by the components Steam Audio contains.", text: "Intel Integrated Performance Primitives, FFTS and others, reproduced as Steam Audio distributes them." },
  { id: "hrtf-data", title: "Head-related transfer function data", by: "MIT KEMAR and CIPIC measurement sets.", text: "The bundled HRTF measurements and the terms they are provided under." },
  { id: "all", title: "Open-source software", by: "Rust crates and other components.", text: "Every open-source component, with its version and licence." },
  { id: "product", title: "Vyomdhvani", by: "Deadserpent Studios.", text: "The product notice, including the listener head model attribution." },
] as const;

type Id = (typeof ITEMS)[number]["id"];

/** Settings → About → Third-party notices. The full texts are the files installed with the application. */
export function ThirdPartyNotices({ onClose }: { onClose: () => void }) {
  const [id, setId] = useState<Id>("steam-audio");
  const [text, setText] = useState("");
  const [state, setState] = useState<"loading" | "ready" | "error">("loading");
  const box = useRef<HTMLDivElement>(null);

  useEffect(() => {
    let live = true;
    setState("loading");
    bridge.thirdPartyNotice(id).then(
      (t) => { if (live) { setText(t); setState("ready"); } },
      (e) => { if (live) { setText(String(e)); setState("error"); } },
    );
    return () => { live = false; };
  }, [id]);

  // Focus moves into the dialog, stays inside while it is open, and Escape closes it.
  useEffect(() => {
    const before = document.activeElement as HTMLElement | null;
    box.current?.querySelector<HTMLElement>("button")?.focus();
    return () => before?.focus?.();
  }, []);
  const keys = (e: React.KeyboardEvent) => {
    if (e.key === "Escape") { onClose(); return; }
    if (e.key !== "Tab") return;
    const f = [...(box.current?.querySelectorAll<HTMLElement>("button, textarea, [tabindex]:not([tabindex='-1'])") ?? [])].filter((x) => !x.hasAttribute("disabled"));
    if (!f.length) return;
    const [first, last] = [f[0], f[f.length - 1]];
    if (e.shiftKey && document.activeElement === first) { e.preventDefault(); last.focus(); }
    else if (!e.shiftKey && document.activeElement === last) { e.preventDefault(); first.focus(); }
  };

  return (
    <motion.div
      className="fixed inset-0 z-50 grid place-items-center bg-ink/80 backdrop-blur-sm"
      initial={{ opacity: 0 }} animate={{ opacity: 1 }} exit={{ opacity: 0 }} onClick={onClose} role="dialog" aria-modal aria-label="Third-party notices" onKeyDown={keys}
    >
      <motion.div
        ref={box} className="panel relative flex h-[560px] w-[880px] max-w-[94vw] flex-col p-6" initial={{ y: 16, opacity: 0 }} animate={{ y: 0, opacity: 1 }} exit={{ y: 8, opacity: 0 }}
        transition={{ type: "spring", stiffness: 420, damping: 34 }} onClick={(e) => e.stopPropagation()}
      >
        <button type="button" aria-label="Close" onClick={onClose} className="btn btn-ghost absolute top-3 right-3 h-7 w-7 p-0"><X size={14} /></button>
        <h2 className="display m-0 text-[34px] text-bone">Third-party <em className="display-i text-signal">notices</em></h2>
        <p className="label mt-1 mb-4">Software and data that ship with Vyomdhvani</p>
        <div className="grid min-h-0 flex-1 grid-cols-[270px_1fr] gap-4">
          <ul className="m-0 flex min-h-0 list-none flex-col gap-2 overflow-auto p-0" role="listbox" aria-label="Notices">
            {ITEMS.map((it) => (
              <li key={it.id}>
                <button
                  type="button" role="option" aria-selected={id === it.id} onClick={() => setId(it.id)}
                  className={`w-full rounded-[6px] border p-3 text-left transition-colors ${id === it.id ? "border-signal bg-signal/10" : "border-rule hover:border-bone-dim"}`}
                >
                  <b className="block text-[13.5px] font-semibold text-bone">{it.title}</b>
                  <span className="label mt-0.5 block normal-case tracking-[0.02em]">{it.by}</span>
                  <span className="mt-1.5 block text-[12px] leading-[1.5] text-bone-dim">{it.text}</span>
                </button>
              </li>
            ))}
          </ul>
          <textarea
            readOnly aria-label="Notice text" spellCheck={false} className="field h-full min-h-0 w-full resize-none font-[inherit] text-[11.5px] leading-[1.55]"
            value={state === "loading" ? "Loading…" : text}
          />
        </div>
        <p className="label m-0 mt-3 normal-case tracking-[0.02em]">Vyomdhvani is not affiliated with or endorsed by Valve Corporation or any other third party named here.</p>
      </motion.div>
    </motion.div>
  );
}
