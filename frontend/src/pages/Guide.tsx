import { ArrowRight, Search } from "lucide-react";
import { useEffect, useRef, useState } from "react";
import { PAGES } from "../components/Frame";
import { Shortcuts } from "../components/Shortcuts";
import { Panel } from "../components/ui";
import { HELP, HELP_BY_ID, HELP_GROUPS, searchHelp } from "../lib/help";
import { actions, useStore } from "../lib/store";

/** The long-form explanations, kept out of the working screens. */
export default function Guide() {
  const topic = useStore((s) => s.guideTopic);
  const [query, setQuery] = useState("");
  const current = HELP_BY_ID[topic] ?? HELP[0];
  const found = searchHelp(query);
  const at = HELP_GROUPS.flatMap((g) => HELP.filter((t) => t.group === g));
  const i = at.indexOf(current), before = at[i - 1], after = at[i + 1];
  const page = PAGES.find((p) => p.id === current.page);
  const box = useRef<HTMLDivElement>(null);
  useEffect(() => { box.current?.parentElement?.scrollTo({ top: 0 }); }, [current.id]);
  const item = (t: (typeof HELP)[number]) => (
    <li key={t.id}>
      <button
        type="button" aria-current={t.id === current.id ? "page" : undefined} onClick={() => actions.openGuide(t.id, false)}
        className={`w-full cursor-pointer border-0 border-l-2 bg-transparent px-4 py-[7px] text-left font-[inherit] text-[13px] transition-colors hover:text-bone ${t.id === current.id ? "border-signal text-bone" : "border-transparent text-bone-dim"}`}
      >
        {t.title}
      </button>
    </li>
  );

  return (
    <div className="grid h-full grid-cols-[280px_minmax(0,1fr)] gap-[8px] p-[8px]">
      <Panel fig="Fig. 20" title="Guide" bodyClass="flex min-h-0 flex-col p-0">
        <label className="hair-b flex items-center gap-2 px-4 py-2.5">
          <Search size={13} className="shrink-0 text-mute" aria-hidden />
          <span className="sr-only">Search the Guide</span>
          <input
            type="search" className="field !h-[26px] min-w-0 flex-1" placeholder="Search" value={query} onChange={(e) => setQuery(e.target.value)}
            onKeyDown={(e) => { if (e.key === "Enter" && found[0]) actions.openGuide(found[0].id, false); if (e.key === "Escape") setQuery(""); }}
          />
        </label>
        <nav aria-label="Guide topics" className="min-h-0 flex-1 overflow-y-auto pb-3">
          {query.trim() ? (
            found.length ? <ul className="m-0 list-none p-0 pt-2">{found.map(item)}</ul> : <p className="label m-0 px-4 py-4">Nothing found</p>
          ) : HELP_GROUPS.map((g) => (
            <div key={g}>
              <div className="label px-4 pt-3 pb-1">{g}</div>
              <ul className="m-0 list-none p-0">{HELP.filter((t) => t.group === g).map(item)}</ul>
            </div>
          ))}
        </nav>
      </Panel>
      <Panel
        fig="Fig. 21" title={current.title} bodyClass="overflow-y-auto p-6"
        aside={page && <button type="button" className="btn btn-sm" onClick={() => actions.setPage(page.id)}><page.icon size={12} /> Open {page.label}</button>}
      >
        <div ref={box} className="flex min-h-full flex-col gap-6">
          <div className="gap-x-10 min-[1250px]:columns-2 min-[2200px]:columns-3">
            {current.body.map((p, k) => (
              <p key={k} className="m-0 mb-4 break-inside-avoid text-[14px] leading-[1.75] text-bone-dim">{p}</p>
            ))}
          </div>
          {current.id === "shortcuts" && <Shortcuts className="gap-x-10 min-[1000px]:columns-2 min-[1600px]:columns-3" />}
          {current.id === "overview" && (
            <section aria-label="The pages">
              <h3 className="label-b m-0 mb-2">The pages</h3>
              <div className="grid grid-cols-[repeat(auto-fill,minmax(230px,1fr))] gap-2">
                {PAGES.filter((p) => p.id !== "guide").map((p) => (
                  <button key={p.id} type="button" onClick={() => actions.setPage(p.id)} className="flex cursor-pointer items-start gap-3 border border-rule-strong bg-transparent px-3 py-3 text-left font-[inherit] transition-colors hover:border-bone-dim">
                    <p.icon size={16} className="mt-[2px] shrink-0 text-signal" aria-hidden />
                    <span><span className="label-b block">{p.label}</span><span className="mt-1 block text-[12.5px] leading-[1.5] text-bone-dim">{PAGE_ABOUT[p.id]}</span></span>
                  </button>
                ))}
              </div>
            </section>
          )}
          {!!current.related?.length && (
            <section aria-label="Related topics">
              <h3 className="label-b m-0 mb-2">Related</h3>
              <div className="grid grid-cols-[repeat(auto-fill,minmax(280px,1fr))] gap-2">
                {current.related.map((id) => HELP_BY_ID[id]).map((t) => (
                  <button key={t.id} type="button" onClick={() => actions.openGuide(t.id, false)} className="flex cursor-pointer flex-col border border-rule-strong bg-transparent px-3 py-3 text-left font-[inherit] transition-colors hover:border-bone-dim">
                    <span className="label-b flex w-full items-center justify-between gap-2">{t.title}<ArrowRight size={13} className="shrink-0 text-signal" aria-hidden /></span>
                    <span className="mt-1 line-clamp-2 text-[12.5px] leading-[1.5] text-bone-dim">{t.body[0]}</span>
                  </button>
                ))}
              </div>
            </section>
          )}
          <div className="hair-t mt-auto flex justify-between gap-4 pt-4">
            <span>{before && <button type="button" className="btn btn-sm btn-ghost" onClick={() => actions.openGuide(before.id, false)}>Previous: {before.title}</button>}</span>
            <span>{after && <button type="button" className="btn btn-sm btn-ghost" onClick={() => actions.openGuide(after.id, false)}>Next: {after.title}</button>}</span>
          </div>
        </div>
      </Panel>
    </div>
  );
}

const PAGE_ABOUT: Record<string, string> = {
  spatial: "Place the sound around the listener, on headphones or speakers",
  studio: "Record, edit, build parts and mix on a timeline",
  library: "Your audio files and the play queue",
  eq: "Seven-band equaliser with a live spectrum",
  dsp: "Dynamics, colour, modulation, delay and reverb",
  mastering: "Loudness, checks and the stereo image against a target",
  export: "Write files, layouts and stems",
  bench: "Meters, comparison and the source in detail",
  devices: "Outputs, inputs, monitoring and speaker calibration",
  settings: "Preferences, backups, templates and diagnostics",
};
