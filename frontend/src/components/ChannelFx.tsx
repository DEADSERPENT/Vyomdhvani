// The channel strip as a view of the second screen: every effect of one channel, with the channels to choose from beside it.
import { actions, useStore } from "../lib/store";
import type { StudioDoc } from "../lib/studio";
import { ChannelStrip, stripInUse } from "./ChannelStrip";
import { useMeters } from "./meters";

export function ChannelFx({ doc }: { doc: StudioDoc }) {
  const id = useStore((s) => s.fxTrack);
  const { register } = useMeters();
  const channels = doc.tracks.filter((t) => t.kind === "audio" || t.kind === "bus" || t.kind === "master");
  const t = channels.find((x) => x.id === id);
  return (
    <div className="fxv">
      <nav className="fxv-list" aria-label="Channels">
        {channels.map((c) => (
          <button key={c.id} type="button" className="fxv-ch" data-on={c.id === id} aria-pressed={c.id === id} title={c.name} onClick={() => actions.showFx(c.id)}>
            <i style={{ background: c.colour ?? "#ff5a36" }} aria-hidden /><span className="truncate">{c.kind === "master" ? "Master" : c.name}</span>
            {stripInUse(c) && <b title="Effects are in use">FX</b>}
          </button>
        ))}
      </nav>
      {t ? <ChannelStrip key={t.id} t={t} register={register} embedded /> : <p className="label m-0 grid place-items-center">Choose a channel to see its effects.</p>}
    </div>
  );
}
