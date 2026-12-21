import { Panel } from "../components/ui";
import { HELP } from "../lib/help";
import { actions, useStore } from "../lib/store";

/** The long-form explanations, kept out of the working screens. */
export default function Guide() {
  const topic = useStore((s) => s.guideTopic);
  const current = HELP.find((t) => t.id === topic) ?? HELP[0];
  const groups = [...new Set(HELP.map((t) => t.group))];

  return (
    <div className="grid h-full grid-cols-[280px_1fr] gap-[10px] p-[10px]">
      <Panel fig="Fig. 20" title="Guide" bodyClass="overflow-y-auto p-0">
        <nav aria-label="Guide topics">
          {groups.map((g) => (
            <div key={g}>
              <div className="label px-4 pt-4 pb-1">{g}</div>
              <ul className="m-0 list-none p-0">
                {HELP.filter((t) => t.group === g).map((t) => (
                  <li key={t.id}>
                    <button
                      type="button" aria-current={t.id === current.id ? "page" : undefined} onClick={() => actions.openGuide(t.id, false)}
                      className={`w-full cursor-pointer border-0 border-l-2 bg-transparent px-4 py-2 text-left font-[inherit] text-[13px] transition-colors hover:text-bone ${t.id === current.id ? "border-signal text-bone" : "border-transparent text-bone-dim"}`}
                    >
                      {t.title}
                    </button>
                  </li>
                ))}
              </ul>
            </div>
          ))}
        </nav>
      </Panel>
      <Panel fig="Fig. 21" title={current.title} bodyClass="overflow-y-auto p-6">
        <div className="flex max-w-[68ch] flex-col gap-4">
          {current.body.map((p, i) => (
            <p key={i} className="m-0 text-[14px] leading-[1.75] text-bone-dim">{p}</p>
          ))}
        </div>
      </Panel>
    </div>
  );
}
