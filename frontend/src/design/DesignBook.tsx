/**
 * The Design book rendered with the real components: sheets 02-1 to 02-4 (design system) and 15-1, 15-2 (component library).
 * Each sheet is 1600 x 900 and positioned on the book's own coordinates, so it can be laid next to the PNG and compared.
 * Development only (served by `vite` as /design.html, not part of the production build).
 *   /design.html            all sheets stacked
 *   /design.html?sheet=15-1 one sheet
 */
import { useState, type CSSProperties, type ReactNode } from "react";
import { Check, Copy, FolderOpen, Info, Power, RotateCw, TriangleAlert, X, FileDown } from "lucide-react";
import { AbSlot, ChainItem, ChainModule, CheckRow, CorrelationMeter, EqBandModule, Fader, GainReductionMeter, GlassReadout, Knob, NumericField, PeakMeter, SpeakerBadge, VuMeter, BypassSwitch } from "../controls";
import { Badge, Led, Segmented, Slider } from "../components/ui";

const BG = "#0f0e0c";

function Sheet({ id, eyebrow, title, caption, children, mark = 67 }: { id: string; eyebrow: string; title: string; caption: ReactNode; children: ReactNode; mark?: number }) {
  return (
    <section id={`sheet-${id}`} style={{ position: "relative", width: 1600, height: 900, background: BG, overflow: "hidden", flex: "none" }}>
      <div style={{ position: "absolute", left: 48, top: 34 }}>
        <div className="num" style={{ fontSize: 9, letterSpacing: "0.16em", color: "#ff5a36", lineHeight: "11px" }}>{eyebrow}</div>
        <div className="display" style={{ fontSize: 40, marginTop: 3, lineHeight: "48px" }}>{title}</div>
        <div className="cap" style={{ marginTop: 2, maxWidth: 940, lineHeight: "16.8px" }}>{caption}</div>
      </div>
      <svg style={{ position: "absolute", left: 1522, top: mark }} width="30" height="30" viewBox="0 0 28 28" aria-hidden>
        <circle cx="14" cy="14" r="12.5" fill="none" stroke="#e9e4d8" strokeWidth="1.2" /><circle cx="14" cy="14" r="7.5" fill="none" stroke="#e9e4d8" strokeWidth=".6" opacity=".45" /><circle cx="14" cy="14" r="2.4" fill="#ff5a36" />
      </svg>
      {children}
    </section>
  );
}

const At = ({ x, y, w, children, style }: { x: number; y: number; w?: number; children: ReactNode; style?: CSSProperties }) => (
  <div style={{ position: "absolute", left: x, top: y, width: w, ...style }}>{children}</div>
);
/** Section title: Martian Mono 9, bone dim, +16 %. `y` is the text baseline in the book. */
const Sec = ({ x, y, children }: { x: number; y: number; children: ReactNode }) => (
  <At x={x} y={y - 9}><span className="num" style={{ fontSize: 9, letterSpacing: "0.16em", color: "#a8a293", lineHeight: "11px" }}>{children}</span></At>
);
const Lbl = ({ children, c = "#a8a293" }: { children: ReactNode; c?: string }) => (
  <div className="num" style={{ fontSize: 8.5, letterSpacing: "0.16em", color: c, lineHeight: "10px", marginBottom: 8 }}>{children}</div>
);
const Row = ({ x, y, gap = 14, children, align }: { x: number; y: number; gap?: number; children: ReactNode; align?: string }) => (
  <At x={x} y={y}><div style={{ display: "flex", gap, alignItems: align ?? "flex-start" }}>{children}</div></At>
);
const Col = ({ label, children, c }: { label: string; children: ReactNode; c?: string }) => (
  <div><Lbl c={c}>{label}</Lbl>{children}</div>
);
const noop = () => {};

/* ============================ 15-1 Controls ============================ */
function Controls() {
  const [seg1, setSeg1] = useState("3D");
  const [seg2, setSeg2] = useState("A");
  const [seg3, setSeg3] = useState("RMS");
  const iconBtn = (cls: string, icon: ReactNode, text: string, dis = false) => (
    <button type="button" className={`btn ${cls}`} disabled={dis}>{icon}{text}</button>
  );
  const open = (cls: string, dis = false) => iconBtn(`btn-signal ${cls}`, <FolderOpen size={12} strokeWidth={1.5} />, "Open", dis);
  const resc = (cls: string, dis = false) => iconBtn(cls, <RotateCw size={12} strokeWidth={1.5} />, "Rescan", dis);
  const knobArgs = { min: -12, max: 12, step: 0.1, defaultValue: 0, onChange: noop, bipolar: true, format: (v: number) => `${v >= 0 ? "+" : "−"}${Math.abs(v).toFixed(1)} dB` };
  return (
    <Sheet id="15-1" eyebrow="15 · VYOMDHVANI DESIGN SYSTEM" title="Controls" caption="Every control ships Default, Hover, Focus, Pressed and Disabled. Focus is a 2 px amber ring outside a 2 px gap. Selected, enabled and bypassed are separate states, defined on 15-5.">
      <Sec x={48} y={161}>BUTTON / PRIMARY</Sec>
      <Row x={48} y={182}>
        <Col label="DEFAULT">{open("")}</Col><Col label="HOVER">{open("is-hover")}</Col><Col label="FOCUS">{open("is-focus")}</Col><Col label="PRESSED">{open("is-pressed")}</Col><Col label="DISABLED">{open("", true)}</Col>
      </Row>
      <Sec x={48} y={255} >BUTTON / SECONDARY</Sec>
      <Row x={48} y={276}>
        <Col label="DEFAULT">{resc("")}</Col><Col label="HOVER">{resc("is-hover")}</Col><Col label="FOCUS">{resc("is-focus")}</Col><Col label="PRESSED">{resc("is-pressed")}</Col><Col label="DISABLED">{resc("", true)}</Col>
      </Row>
      <Sec x={48} y={349}>BUTTON / SMALL, WARN, DANGER, GHOST</Sec>
      <Row x={48} y={367} gap={14} align="center">
        <button type="button" className="btn btn-sm"><Copy size={12} strokeWidth={1.5} />Copy A→B</button>
        <button type="button" className="btn btn-sm btn-warn"><Power size={12} strokeWidth={1.5} />All effects off</button>
        <button type="button" className="btn btn-sm btn-danger">Cancel</button>
        <button type="button" className="btn btn-ghost" style={{ marginLeft: 14 }}>Close</button>
      </Row>
      <Sec x={48} y={424}>SEGMENTED · TABS</Sec>
      <Row x={48} y={442} gap={14}>
        <Segmented id="d1" value={seg1} onChange={setSeg1} options={["3D", "TOP", "FRONT", "SIDE"].map((v) => ({ value: v, label: v }))} />
        <Segmented id="d2" tone="signal" value={seg2} onChange={setSeg2} options={["A", "B"].map((v) => ({ value: v, label: v }))} />
        <Segmented id="d3" value={seg3} onChange={setSeg3} options={["PEAK", "RMS"].map((v) => ({ value: v, label: v }))} />
      </Row>
      <Sec x={48} y={499}>TOGGLE · CHECKBOX · BYPASS SWITCH</Sec>
      <Row x={48} y={520} gap={22} align="flex-start">
        <Col label="ON"><span className="toggle" data-on="true" /></Col>
        <Col label="OFF"><span className="toggle" data-on="false" /></Col>
        <Col label="CHECKED"><span className="check" data-on="true"><Check size={11} strokeWidth={2.6} /></span></Col>
        <Col label="UNCHECKED"><span className="check" /></Col>
        <Col label="ENGAGED"><BypassSwitch stage="demo" active onChange={noop} /></Col>
        <Col label="BYPASSED"><BypassSwitch stage="demo" active={false} onChange={noop} /></Col>
      </Row>
      <Sec x={48} y={585}>FIELDS</Sec>
      <Row x={48} y={606} gap={14}>
        <Col label="DROPDOWN"><div style={{ position: "relative", width: 200 }}><div className="well num" style={{ height: 28, padding: "0 11px", display: "flex", alignItems: "center", fontSize: 11 }}>Generic (built in)</div><svg style={{ position: "absolute", right: 11, top: 8 }} width="12" height="12" viewBox="0 0 24 24" fill="none" stroke="#8c8576" strokeWidth="3"><path d="M6 9l6 6 6-6" /></svg></div></Col>
        <Col label="NUMERIC"><NumericField label="Numeric" value={-18} min={-60} max={0} step={0.1} unit="dB" onCommit={noop} format={(v) => `${v < 0 ? "−" : ""}${Math.abs(v).toFixed(1)}`} className="!w-[100px] justify-center" /></Col>
        <Col label="NUMERIC · EDITING"><NumericField label="Numeric editing" value={-18} min={-60} max={0} step={0.1} unit="dB" onCommit={noop} format={(v) => `${v < 0 ? "−" : ""}${Math.abs(v).toFixed(1)}`} className="is-editing !w-[100px] justify-center" /></Col>
      </Row>
      <Sec x={48} y={679}>STATUS · BADGES · LEDS</Sec>
      <Row x={48} y={697} gap={10} align="center">
        <Badge tone="r">Shared</Badge><Badge>Default</Badge><Badge tone="a">Edited</Badge><Badge tone="g">Healthy</Badge><Badge tone="solid">A</Badge>
        <span style={{ width: 22 }} /><Led tone="r" /><Led tone="a" /><Led tone="g" /><Led /><Led tone="r" big />
        <span className="tag-proposal">Proposal</span><span className="tag-dev">In development</span>
      </Row>

      <Sec x={854} y={161}>KNOB · STATES</Sec>
      <Row x={854} y={182} gap={18}>
        {(["DEFAULT", "HOVER", "FOCUS", "DISABLED"] as const).map((s) => (
          <Col key={s} label={s}><div className={s === "HOVER" ? "is-hover" : s === "FOCUS" ? "is-focus" : ""}><Knob label="GAIN" value={2.5} {...knobArgs} disabled={s === "DISABLED"} /></div></Col>
        ))}
      </Row>
      <Sec x={854} y={330}>KNOB · SIZES AND POLARITY</Sec>
      <Row x={854} y={352} gap={6} align="flex-start">
        <Knob label="S 38" value={0.3} min={0} max={1} size={38} onChange={noop} format={() => ""} />
        <Knob label="M 48" value={0} {...knobArgs} size={48} format={(v) => `${v.toFixed(1)} dB`} />
        <Knob label="L 58" value={0.62} min={0} max={1} size={58} onChange={noop} format={() => "180 ms"} />
        <Knob label="XL 72" value={0.5} min={0} max={1} size={72} onChange={noop} format={() => "3.0 :1"} />
      </Row>
      <Sec x={854} y={496}>FADER · DEFAULT, TOUCHED, FOCUS, DISABLED</Sec>
      <Row x={854} y={514} gap={22}>
        <div><Fader label="DEFAULT" value={-0.8} onChange={noop} height={210} /></div>
        <div className="is-touched"><Fader label="TOUCHED" value={-5.6} onChange={noop} height={210} /></div>
        <div className="is-focus"><Fader label="FOCUS" value={0} onChange={noop} height={210} /></div>
        <div><Fader label="DISABLED" value={-12} onChange={noop} height={210} disabled /></div>
      </Row>
      <At x={1244} y={597} w={200}><Slider label="WET MIX" value={0.6} min={0} max={1} step={0.01} onChange={noop} format={(v) => `${Math.round(v * 100)} %`} /></At>
      <At x={1244} y={653} w={200}><Slider label="WIDTH" tone="oxide" value={0.35} min={0} max={1} step={0.01} onChange={noop} format={() => "70 %"} /></At>
      <At x={1244} y={709} w={200}><Slider label="DRIVE" tone="amber" value={0.8} min={0} max={1} step={0.01} onChange={noop} format={() => "+4.0 dB"} /></At>
    </Sheet>
  );
}

/* ============================ 15-2 Meters and modules ============================ */
let t0 = 0;
function Meters() {
  const [a, setA] = useState<"A" | "B">("A");
  const levels = () => {
    t0 += 1;
    return [t0 % 400 < 6 ? -6 : -19, -0.5];
  };
  return (
    <Sheet id="15-2" eyebrow="15 · VYOMDHVANI DESIGN SYSTEM" title="Meters, modules and readouts" caption="Colour bands are fixed; ballistics, calibration and the selectable meter set are specified on 15-6. Modules are plates with a lamp, a ladder and a bypass switch.">
      <Sec x={48} y={161}>PEAK METER · NORMAL / CLIP</Sec>
      <At x={48} y={169}>
        <div style={{ display: "flex", width: 242, height: 270 }}>
          <PeakMeter className="h-[270px] w-[200px]" source={levels} channels={[0, 1]} labels={["L", "R"]} />
          <GainReductionMeter orientation="vertical" rangeDb={12} className="h-[270px] w-[42px]" value={() => 4} label="GR" caption="GR" />
        </div>
      </At>
      <At x={48} y={445} w={600}><span className="cap" style={{ fontSize: 11 }}>Oxide below −20, bone to −9, amber to −3, vermilion above. Peak hold bar; clip lamp latches until clicked.</span></At>
      <Sec x={48} y={486}>VU METER · RESTING, PROGRAMME, OVER</Sec>
      <Row x={48} y={494} gap={10}>
        <VuMeter className="h-[136px] w-[196px]" channel={0} source={() => -38} />
        <VuMeter className="h-[136px] w-[196px]" channel={0} source={() => -19} />
        <VuMeter className="h-[136px] w-[196px]" channel={1} source={() => -12} />
      </Row>
      <At x={48} y={640}><span className="cap" style={{ fontSize: 11 }}>Needle travel follows the VU law, so 0 VU sits at about two thirds of the arc. The PK lamp lights on overs.</span></At>

      <Sec x={696} y={161}>SIGNAL CHAIN MODULE · RACK UNIT</Sec>
      <At x={696} y={169} w={452}><ChainModule number="02" name="Equaliser" summary="7 bands · auto-gain" active level={0.6} status="Active" /></At>
      <At x={696} y={233} w={452}><ChainModule number="04" name="Bass mgmt" summary="Off" active={false} level={0.6} status="Pass" /></At>
      <Sec x={696} y={309}>CHAIN ITEM · SELECTED / BYPASSED</Sec>
      <At x={696} y={322} w={452}><ChainItem number="02" name="Compressor" detail="−18 dB · 3:1" active selected level={0.5} /></At>
      <At x={696} y={412} w={452}><ChainItem number="05" name="Crossfeed" detail="Off" active={false} level={0.5} /></At>
      <Sec x={696} y={499}>A/B SLOTS</Sec>
      <At x={696} y={513} w={452}><div style={{ display: "flex", gap: 10 }}><AbSlot slot="A" edited detail="Edited · 7 bands" selected={a === "A"} onSelect={() => setA("A")} /><AbSlot slot="B" detail="Warm preset" selected={a === "B"} onSelect={() => setA("B")} /></div></At>
      <Sec x={696} y={585}>GLASS READOUT · NORMAL, WARNING, HEALTHY</Sec>
      <At x={696} y={595} w={452}><div style={{ display: "flex", gap: 14 }}><GlassReadout className="flex-1" label="OUTPUT PEAK" value="−1.4" unit="dBFS" /><GlassReadout className="flex-1" label="WORST TRUE PEAK" value="−0.6" unit="dBTP" tone="warn" /><GlassReadout className="flex-1" label="NON-FINITE" value="0" unit="samples" tone="ok" /></div></At>
      <At x={696} y={659} w={452}><span className="cap" style={{ fontSize: 11, lineHeight: "14.7px", display: "block" }}>Smoked glass window, engraved label above, unit in mute. Colour carries state, never decoration.</span></At>
      <Sec x={696} y={702}>CORRELATION METER</Sec>
      <At x={696} y={712} w={452}><CorrelationMeter value={0.812} /></At>

      <Sec x={1187} y={156}>EQ BAND MODULE · SELECTED</Sec>
      <At x={1187} y={169}><EqBandModule index={4} kind="peaking" freq={3200} gainDb={2.5} q={1.1} enabled onFreq={noop} onGain={noop} onQ={noop} /></At>
      <Sec x={1187} y={395}>DELIVERY CHECK ROWS</Sec>
      <At x={1187} y={402} w={365}><CheckRow name="True peak" value="−1.6 dBTP" verdict="pass" /><CheckRow name="Phase correlation" value="+0.12" verdict="review" /><CheckRow name="Clipped samples" value="14" verdict="fail" /></At>
      <Sec x={1187} y={539}>SPEAKER BADGE</Sec>
      <Row x={1187} y={555} gap={10}><SpeakerBadge name="FL" detail="−9 dB" /><SpeakerBadge name="SL" detail="−100° · Out 5" selected /></Row>
      <At x={1187} y={601}><span className="cap" style={{ fontSize: 11 }}>Default and selected. Two lines: name, then level or angle.</span></At>
    </Sheet>
  );
}

/* ============================ 02-1 Colour and type ============================ */
const SWATCHES: [string, string, string][] = [
  ["Ink", "color/ink", "#0d0c0a"], ["Background", "color/bg", "#11100e"], ["Panel", "color/panel", "#171613"], ["Panel raised", "color/panel2", "#1d1b17"], ["Plate", "color/panel3", "#24221d"],
  ["Well (recessed)", "color/well", "#0a0908"], ["Rule", "color/rule", "#2c2924"], ["Rule strong", "color/rule2", "#38342d"], ["Edge", "color/ruleStrong", "#4b463d"], ["Bone", "color/bone", "#e9e4d8"],
  ["Bone dim", "color/boneDim", "#a8a293"], ["Mute", "color/mute", "#8c8576"], ["Faint", "color/faint", "#5f5a50"], ["Signal · active", "color/signal", "#ff5a36"], ["Signal dim", "color/signalDim", "#a63a24"],
  ["Signal deep", "color/signalDeep", "#4a1d14"], ["Amber · attention", "color/amber", "#f0b84a"], ["Amber dim", "color/amberDim", "#7a5c22"], ["Oxide · healthy", "color/oxide", "#6fcdbf"], ["Oxide dim", "color/oxideDim", "#2c5f58"],
];
function ColourType() {
  const type: [string, string, ReactNode, number][] = [
    ["Display / serif", "Instrument Serif 64", <span className="display" style={{ fontSize: 56 }}>Spatial Lab</span>, 0],
    ["Readout / mono", "Martian Mono 48 · tabular", <span className="num" style={{ fontSize: 44, letterSpacing: "-0.04em" }}>−13.8 LUFS</span>, 0],
    ["Title / serif", "Instrument Serif 30", <span className="display" style={{ fontSize: 30 }}>Mastering Lab</span>, 0],
    ["Track / serif", "Instrument Serif 25", <span className="display" style={{ fontSize: 25 }}>Pink Study</span>, 0],
    ["Body / sans", "Instrument Sans 14", <span style={{ fontSize: 14 }}>Every value is read back from the engine.</span>, 0],
    ["Support / sans", "Instrument Sans 12 · minimum", <span style={{ fontSize: 12 }}>Drag nodes · scroll for Q</span>, 0],
    ["Value / mono", "Martian Mono 20", <span className="num" style={{ fontSize: 20 }}>−18.0 dB</span>, 0],
    ["Label / mono caps", "Martian Mono 8.5 · +16%", <span className="label">Output device</span>, 0],
    ["Readout small", "Martian Mono 10", <span className="num" style={{ fontSize: 10 }}>48 kHz · float32</span>, 0],
  ];
  const heights = [70, 48, 36, 36, 36, 36, 36, 36, 30];
  let acc = 175;
  return (
    <Sheet id="02-1" eyebrow="02 · VYOMDHVANI DESIGN SYSTEM" title="Colour and type" caption="Warm graphite and bone, with three signal colours that each carry one meaning.">
      <Sec x={48} y={166}>COLOUR TOKENS</Sec>
      {SWATCHES.map(([name, token, hex], i) => {
        const col = i % 5, row = Math.floor(i / 5);
        const x = 48 + col * 144, y = 182 + row * 125;
        return (
          <div key={hex} style={{ position: "absolute", left: x, top: y, width: 132 }}>
            <div style={{ height: 64, background: hex, border: "1px solid #2c2924", borderRadius: 1 }} />
            <div style={{ marginTop: 6, fontSize: 12, lineHeight: "16px" }}>{name}</div>
            <div className="num" style={{ fontSize: 8.5, color: "#5f5a50", lineHeight: "11px" }}>{token} · {hex}</div>
          </div>
        );
      })}
      <At x={48} y={672} w={660}><span className="cap" style={{ fontSize: 10.5, lineHeight: "15px" }}>Serif is for titles and names only. Every number a person reads (levels, loudness, time, frequency) is Martian Mono with tabular figures, so digits line up and do not jump while they change. Signal, amber and oxide each carry one meaning; sheet 02-3 sets how they look in each role.</span></At>
      <Sec x={808} y={161}>TYPE</Sec>
      {type.map(([name, spec, sample], i) => {
        const y = acc; acc += heights[i];
        return (
          <div key={name} style={{ position: "absolute", left: 808, top: y, width: 744, height: heights[i], borderBottom: "1px solid #201e1a" }}>
            <div className="num" style={{ position: "absolute", left: 0, top: 10, fontSize: 8.5, color: "#5f5a50", lineHeight: "11px" }}>{name}<br />{spec}</div>
            <div style={{ position: "absolute", left: 190, top: 0, bottom: 0, display: "flex", alignItems: "center" }}>{sample}</div>
          </div>
        );
      })}
    </Sheet>
  );
}

/* ============================ 02-2 Grid, spacing, materials ============================ */
function GridSheet() {
  const sp = [2, 4, 8, 12, 16, 24, 32, 48, 64];
  return (
    <Sheet id="02-2" eyebrow="02 · VYOMDHVANI DESIGN SYSTEM" title="Grid, spacing and materials" caption="One shell, one grid. Panels are numbered so a manual can point to any region.">
      <Sec x={48} y={161}>SHELL GRID · 1600 × 900</Sec>
      <At x={48} y={175}>
        <div style={{ position: "relative", width: 640, height: 360, background: "#11100e", border: "1px solid #4b463d" }}>
          <div style={{ position: "absolute", left: 0, top: 0, bottom: 0, width: 34, background: "#171613", border: "1px solid #2c2924" }}><span className="num" style={{ position: "absolute", left: 10, top: 180, transform: "rotate(-90deg)", transformOrigin: "left top", fontSize: 7.5, color: "#8c8576", letterSpacing: "0.16em" }}>RAIL 84</span></div>
          <div style={{ position: "absolute", left: 34, top: 0, right: 0, height: 26, background: "#1b1a16", border: "1px solid #2c2924", textAlign: "center" }}><span className="num" style={{ fontSize: 7.5, color: "#8c8576", letterSpacing: "0.16em", lineHeight: "26px" }}>HEADER 64</span></div>
          <div style={{ position: "absolute", left: 34, bottom: 0, right: 0, height: 27, background: "#1b1a16", border: "1px solid #2c2924", textAlign: "center" }}><span className="num" style={{ fontSize: 7.5, color: "#8c8576", letterSpacing: "0.16em", lineHeight: "27px" }}>TRANSPORT 68</span></div>
          {Array.from({ length: 12 }, (_, i) => <div key={i} style={{ position: "absolute", left: 38 + i * 50.5, top: 30, width: 46, height: 299, background: "rgba(255,90,54,0.09)" }} />)}
          <div className="num" style={{ position: "absolute", left: 34, right: 0, top: 172, textAlign: "center", fontSize: 8.5, color: "#e9e4d8" }}>CONTENT 1516 × 768 · 12 col · 10 gutter · 10 inset</div>
        </div>
      </At>
      <At x={48} y={555} w={680}><span className="cap" style={{ fontSize: 10.5 }}>This is the reference layout. Sheet 02-4 shows how the shell adapts from 1280 × 720 to 4K, and 02-5 covers resizing, docking and saved layouts.</span></At>
      <Sec x={768} y={148}>SPACING · 4 PX SCALE, 2 PX FOR MICRO-ALIGNMENT ONLY</Sec>
      <At x={768} y={156}>
        <div style={{ display: "flex", alignItems: "flex-end", gap: 12, height: 100 }}>
          {sp.map((v) => <div key={v} style={{ display: "flex", flexDirection: "column", alignItems: "center", gap: 8 }}><div style={{ width: v, height: v, background: v === 2 ? "#f0b84a" : "#ff5a36" }} /><span className="num" style={{ fontSize: 8.5, color: v === 2 ? "#f0b84a" : "#5f5a50" }}>{v === 2 ? "2 · micro" : v}</span></div>)}
        </div>
      </At>
      <Sec x={768} y={283}>MATERIALS</Sec>
      <Row x={768} y={297} gap={14}>
        <div style={{ width: 186 }}><div className="panel" style={{ height: 90 }} /><div style={{ marginTop: 14, fontSize: 12 }}>Panel</div><div className="cap" style={{ fontSize: 10.5 }}>Brushed graphite. 1 px rule, top highlight, 3 px radius.</div></div>
        <div style={{ width: 186 }}><div className="plate" style={{ height: 90 }}><i className="screw tl" /><i className="screw tr" /><i className="screw bl" /><i className="screw br" /></div><div style={{ marginTop: 14, fontSize: 12 }}>Plate</div><div className="cap" style={{ fontSize: 10.5 }}>Raised anodised plate for modules and rack units.</div></div>
        <div style={{ width: 186 }}><div className="well" style={{ height: 90 }} /><div style={{ marginTop: 14, fontSize: 12 }}>Well</div><div className="cap" style={{ fontSize: 10.5 }}>Recessed smoked glass for displays, fields and graphs.</div></div>
        <div style={{ width: 186 }}><div style={{ height: 90, background: "#141310", border: "1px solid #2c2924", position: "relative" }}><span className="label" style={{ position: "absolute", left: 15, top: 48 }}>Output device</span></div><div style={{ marginTop: 14, fontSize: 12 }}>Engraved label</div><div className="cap" style={{ fontSize: 10.5 }}>Martian Mono caps, +16 % tracking, mute bone.</div></div>
      </Row>
      <Sec x={768} y={487}>MEASUREMENT CONVENTIONS</Sec>
      <At x={768} y={496} w={784}>
        {[["LEVEL", "dBFS, one decimal, sign always shown"], ["LOUDNESS", "LUFS / LU, one decimal"], ["TRUE PEAK", "dBTP"], ["FREQUENCY", "Hz under 1 k, kHz above (3.20 kHz)"], ["TIME", "ms for DSP, mm:ss.cc for transport"], ["RATIO", "3.0:1"], ["ANGLE", "degrees, signed, 0° is front"]].map(([k, v]) => (
          <div key={k} style={{ display: "flex", justifyContent: "space-between", alignItems: "baseline", height: 26, borderBottom: "1px solid #201e1a", paddingTop: 4 }}><span className="label">{k}</span><span className="num" style={{ fontSize: 10, color: "#a8a293" }}>{v}</span></div>
        ))}
      </At>
    </Sheet>
  );
}

/* ============================ 02-3 Semantic colour ============================ */
function Semantic() {
  const rows: [string, string, string, string, string, string][] = [
    ["Primary text", "color/bone", "#e9e4d8", "14.3 : 1", "≥ 12 : 1", "Values, names, anything read at a glance"],
    ["Secondary text", "color/boneDim", "#a8a293", "7.1 : 1", "≥ 7 : 1", "Descriptions, panel captions"],
    ["Muted label", "color/mute", "#8c8576", "4.9 : 1", "≥ 4.5 : 1", "Engraved labels, units, scale numerals"],
    ["Disabled", "color/faint", "#5f5a50", "2.6 : 1", "≥ 2.5 : 1", "Never the only carrier of meaning"],
    ["Control edge · new", "color/edgeCtrl", "#7a7462", "3.2 : 1", "≥ 3 : 1", "Field, button and switch outlines"],
    ["Panel edge · new", "color/edgePanel", "#403b33", "1.7 : 1", "≥ 1.5 : 1", "Panel boundaries, with top highlight"],
    ["Selected", "color/signal", "#ff5a36", "5.8 : 1", "≥ 3 : 1", "Outline of the selected item"],
    ["Focus ring", "color/amber", "#f0b84a", "10.1 : 1", "≥ 3 : 1", "Keyboard focus, 2 px ring"],
  ];
  const card = (x: number, y: number, head: string, body: ReactNode, text: string[]) => (
    <div key={head} className="plate" style={{ position: "absolute", left: x, top: y, width: 218, height: 147 }}>
      <div className="num" style={{ position: "absolute", left: 13, top: 17, fontSize: 9, letterSpacing: "0.16em", color: "#a8a293" }}>{head}</div>
      <div style={{ position: "absolute", left: 13, top: 38, right: 13 }}>{body}</div>
      <div style={{ position: "absolute", left: 13, top: 92, right: 14, fontSize: 11.5, lineHeight: "16.1px", color: "#8c8576" }}>{text.map((t, i) => <div key={i}>{t}</div>)}</div>
    </div>
  );
  return (
    <Sheet id="02-3" eyebrow="02 · VYOMDHVANI DESIGN SYSTEM" title="Semantic colour and contrast" caption="Each colour keeps one meaning, and each role has its own shape so live audio, actions, selection and danger never look alike.">
      <Sec x={48} y={159}>CONTRAST LEVELS · MEASURED ON PANEL #171613</Sec>
      <At x={48} y={168} w={752}>
        <div className="num" style={{ display: "grid", gridTemplateColumns: "130px 124px 102px 82px 82px 1fr", fontSize: 7.5, letterSpacing: "0.16em", color: "#8c8576", height: 20, borderBottom: "1px solid #2c2924", alignItems: "center" }}>
          <span>LEVEL</span><span>TOKEN</span><span>SAMPLE</span><span>ON PANEL</span><span>TARGET</span><span>USE</span>
        </div>
        {rows.map(([name, token, hex, got, target, use], i) => (
          <div key={name} style={{ display: "grid", gridTemplateColumns: "130px 124px 102px 82px 82px 1fr", alignItems: "center", height: i === 4 ? 36 : 30, borderBottom: "1px solid #201e1a" }}>
            <span className="num" style={{ fontSize: 10.5, color: "#e9e4d8" }}>{name}</span>
            <span className="num" style={{ fontSize: 9, color: "#8c8576" }}>{token}</span>
            <span style={{ display: "flex", gap: 8, alignItems: "center" }}><i style={{ display: "block", width: 28, height: 14, background: hex, borderRadius: 1 }} /><span className="num" style={{ fontSize: 10, color: hex }}>Aa 12</span></span>
            <span className="num" style={{ fontSize: 10.5, color: "#e9e4d8" }}>{got}</span>
            <span className="num" style={{ fontSize: 10.5, color: "#6fcdbf" }}>{target}</span>
            <span style={{ fontSize: 10.5, color: "#a8a293" }}>{use}</span>
          </div>
        ))}
      </At>
      <Sec x={48} y={462}>TYPE AT WINDOWS SCALING</Sec>
      <At x={48} y={443} w={752} style={{ top: 451 }}>
        <div className="well" style={{ display: "grid", gridTemplateColumns: "repeat(5,1fr)", height: 100 }}>
          {[100, 125, 150, 175, 200].map((p, i) => (
            <div key={p} style={{ padding: "13px 13px", borderRight: i < 4 ? "1px solid #23201b" : 0 }}>
              <div className="num" style={{ fontSize: 8, color: "#5f5a50" }}>{p} %</div>
              <div style={{ fontSize: 7.4 + i * 1.9, color: "#a8a293", marginTop: 4 }}>Threshold</div>
              <div className="num" style={{ fontSize: 8.4 + i * 2.1, color: "#e9e4d8" }}>−18.0 dB</div>
              <div className="num" style={{ fontSize: 5 + i * 1.2, color: "#8c8576" }}>−24 −12 0</div>
            </div>
          ))}
        </div>
      </At>
      <At x={48} y={563} w={752}><span className="cap" style={{ lineHeight: "16.8px" }}>Shown at 62 % of true size. Floor at 100 %: 12 px for supporting text, 8 px for dense scale numerals, always Martian Mono. Layouts are checked at 100, 125, 150, 175 and 200 % Windows scaling; nothing truncates, panels reflow instead.</span></At>

      <Sec x={840} y={159}>ONE ACCENT, SEPARATE ROLES</Sec>
      {card(840, 133 + 8, "LIVE AUDIO",
        <div style={{ display: "flex", alignItems: "center", gap: 10, height: 22 }}><Led tone="r" big /><span style={{ display: "inline-grid", gridAutoFlow: "column", gap: 2 }}>{["#6fcdbf", "#6fcdbf", "#6fcdbf", "#6fcdbf", "#e9e4d8", "#e9e4d8", "#e9e4d8", "#f0b84a", "#ff5a36"].map((c, i) => <i key={i} style={{ display: "block", width: 5, height: 22, background: c }} />)}</span><span className="num" style={{ fontSize: 9, color: "#ff5a36" }}>LIVE</span></div>,
        ["Lamp and ladder light only when", "audio is flowing. Never used as a", "button fill."])}
      {card(1070, 141, "PRIMARY ACTION", <button type="button" className="btn btn-signal"><FileDown size={12} strokeWidth={1.5} />Export</button>, ["Filled vermilion. One per view. Never", "shown while audio state is the", "subject."])}
      {card(1300, 141, "SELECTED", <div className="is-selected" style={{ position: "relative", height: 34, width: 170, border: "1px solid #ff5a36", borderRadius: 3, background: "linear-gradient(180deg,#26241f,#1e1c18)" }}><span className="num" style={{ position: "absolute", left: 11, top: 11, fontSize: 9.5 }}>02 Compressor</span></div>, ["1 px vermilion outline plus a 2 px", "index bar. Outline only, never a fill."])}
      {card(840, 300, "DESTRUCTIVE", <button type="button" className="btn btn-danger" style={{ height: 28 }}><TriangleAlert size={12} strokeWidth={1.5} />Delete preset</button>, ["Vermilion text, hatched cap, warning", "glyph. Always confirms first. Never", "the primary style."])}
      {card(1070, 300, "ATTENTION", <div style={{ display: "flex", alignItems: "center", gap: 10, paddingTop: 4 }}><Led tone="a" big /><Badge tone="a">Edited</Badge><span className="num" style={{ fontSize: 10, color: "#f0b84a" }}>−0.6 dBTP</span></div>, ["Amber asks for a look: edited, near a", "limit, review."])}
      {card(1300, 300, "HEALTHY", <div style={{ display: "flex", alignItems: "center", gap: 10, paddingTop: 4 }}><Led tone="g" big /><Badge tone="g">Healthy</Badge><span className="num" style={{ fontSize: 10, color: "#6fcdbf" }}>PASS</span></div>, ["Oxide confirms: pass, connected, in", "range."])}
      <At x={840} y={456} w={700}>
        <div className="well" style={{ display: "flex", alignItems: "center", gap: 28, height: 58, padding: "0 15px" }}>
          <span className="num" style={{ display: "flex", gap: 7, alignItems: "center", fontSize: 9.5, letterSpacing: "0.1em", color: "#6fcdbf" }}><Check size={13} strokeWidth={2} />PASS</span>
          <span className="num" style={{ display: "flex", gap: 7, alignItems: "center", fontSize: 9.5, letterSpacing: "0.1em", color: "#f0b84a" }}><Info size={13} strokeWidth={2} />REVIEW</span>
          <span className="num" style={{ display: "flex", gap: 7, alignItems: "center", fontSize: 9.5, letterSpacing: "0.1em", color: "#ff5a36" }}><X size={13} strokeWidth={2} />FAIL</span>
          <span className="cap" style={{ fontSize: 11.5, marginLeft: 10, lineHeight: "16px" }}>Colour is never alone: every state also has a glyph and a word,<br />so it reads in greyscale and for colour-blind users.</span>
        </div>
      </At>
      <Sec x={840} y={541}>NUMERALS</Sec>
      <At x={840} y={555} w={344}><div className="well" style={{ height: 105, padding: "15px", position: "relative" }}><div className="num" style={{ fontSize: 8, letterSpacing: "0.16em", color: "#8c8576" }}>TITLES ONLY</div><div className="display" style={{ fontSize: 46, color: "#5f5a50", marginTop: 6, position: "relative" }}>−13.8<span className="num" style={{ fontSize: 10, marginLeft: 8 }}>LUFS</span><i style={{ position: "absolute", left: -2, right: 40, top: 24, height: 2, background: "#ff5a36", transform: "rotate(-4deg)" }} /></div><div style={{ fontSize: 11, color: "#8c8576", marginTop: -2 }}>Serif digits vary in width, so a changing value jitters.</div></div></At>
      <At x={1196} y={555} w={344}><div className="well" style={{ height: 105, padding: "15px" }}><div className="num" style={{ fontSize: 8, letterSpacing: "0.16em", color: "#6fcdbf" }}>EVERY VALUE</div><div className="num" style={{ fontSize: 40, letterSpacing: "-0.04em", marginTop: 4 }}>−13.8<span style={{ fontSize: 10, color: "#8c8576", marginLeft: 8, letterSpacing: 0 }}>LUFS</span></div><div style={{ fontSize: 11, color: "#8c8576" }}>Martian Mono, tabular, sign always shown, unit in mute.</div></div></At>
    </Sheet>
  );
}

/* ============================ 02-4 Responsive workspace ============================ */
function Responsive() {
  const sizes: [string, string, string, number, number, string[], string, boolean?][] = [
    ["1280 × 720", "COMPACT", "Rail drops to icons (56). Inspector becomes a drawer over content. Meters move into the header strip.", 56, 0, ["MAIN", "DRAWER"], ""],
    ["1366 × 768", "REDUCED", "Icon rail. Inspector 280 and collapsible. Source measurements fold into a tab.", 56, 0, ["MAIN", "INSPECTOR"], ""],
    ["1440 × 900", "STANDARD", "Full rail. Two columns plus a 320 inspector.", 84, 0, ["RACK", "MAIN", "INSP"], ""],
    ["1600 × 900", "REFERENCE", "The layout every screen in this file is drawn at.", 84, 0, ["RACK", "METERS", "SOURCE"], "", true],
    ["1920 × 1080", "EXPANDED", "Same columns, more height for graphs. Inspector 360.", 84, 0, ["RACK", "METERS", "SOURCE"], ""],
    ["2560 × 1440", "HIGH RESOLUTION", "A fourth column opens for analysis: spectrum, vectorscope, loudness history.", 84, 0, ["RACK", "METERS", "SOURCE", "ANALYSIS"], ""],
    ["3840 × 2160", "4K AT 150 %", "2560 × 1440 logical. Same as above at 1.5× density; 1 px rules snap to device pixels.", 84, 0, ["RACK", "METERS", "SOURCE", "ANALYSIS"], ""],
  ];
  const cell = (s: (typeof sizes)[number], i: number) => {
    const col = i % 4, row = Math.floor(i / 4);
    const x = 48 + col * 358, y = 178 + row * 295;
    const w = 332, h = Math.round(w * (i === 0 ? 720 / 1280 : i === 1 ? 768 / 1366 : 0.5625)) ;
    const rail = (s[3] / 1600) * w * 1.9;
    const cols = s[5];
    return (
      <div key={s[0]} style={{ position: "absolute", left: x, top: y, width: w }}>
        <div className="num" style={{ display: "flex", justifyContent: "space-between", fontSize: 9.5, color: s[7] ? "#ff5a36" : "#e9e4d8", letterSpacing: "0.04em" }}><span>{s[0].replace("×", "×")}</span><span style={{ fontSize: 7.5, letterSpacing: "0.16em", color: s[7] ? "#ff5a36" : "#8c8576" }}>{s[1]}</span></div>
        <div style={{ marginTop: 5, position: "relative", height: h, background: "#171613", border: "1px solid #2c2924", display: "flex" }}>
          <div style={{ width: rail, borderRight: "1px solid #2c2924" }} />
          <div style={{ flex: 1, display: "flex", flexDirection: "column" }}>
            <div style={{ height: 14, background: "#1b1a16", borderBottom: "1px solid #2c2924" }} />
            <div style={{ flex: 1, display: "flex", gap: 2, padding: 14 }}>
              {cols.map((c) => <div key={c} className="num" style={{ flex: c === "MAIN" ? 3 : 1, display: "grid", placeItems: "center", background: "#1d1b17", border: c === "ANALYSIS" || c === "DRAWER" ? "1px dashed #f0b84a" : "1px solid #2c2924", fontSize: 6.5, letterSpacing: "0.14em", color: c === "ANALYSIS" ? "#f0b84a" : "#8c8576" }}>{c}</div>)}
            </div>
            <div style={{ height: 12, background: "#1b1a16", borderTop: "1px solid #2c2924" }} />
          </div>
        </div>
        <div className="cap" style={{ marginTop: 10, fontSize: 10.5, lineHeight: "14.7px" }}>{s[2]}</div>
      </div>
    );
  };
  return (
    <Sheet id="02-4" eyebrow="02 · VYOMDHVANI DESIGN SYSTEM" title="Responsive workspace" caption="The shell changes layout at each size instead of scaling down. Amber dashed areas are new design concepts.">
      <At x={48} y={150}><span className="num" style={{ fontSize: 9, letterSpacing: "0.16em", color: "#a8a293" }}>SHELL AT SEVEN SIZES · DRAWN TO SCALE BY WIDTH</span><span className="tag-proposal" style={{ marginLeft: 12 }}>Proposal</span></At>
      {sizes.map(cell)}
      <At x={1122} y={473} w={332}>
        <div className="plate" style={{ height: 257, padding: 14 }}>
          <div className="num" style={{ fontSize: 8.5, letterSpacing: "0.16em", color: "#a8a293" }}>RULES</div>
          {["Never shrink type or controls to fit. Panels reflow, fold or collapse instead.", "Collapse order: inspector, then source measurements, then programme overview.", "Header, transport and output meters never collapse at any size.", "Breakpoints at 1366, 1440 and 2400 logical px wide; 820 tall."].map((t, i) => (
            <div key={i} style={{ display: "flex", gap: 8, marginTop: 11, fontSize: 11.5, lineHeight: "16px", color: "#a8a293" }}>
              <span className="num" style={{ flex: "none", width: 16, height: 16, borderRadius: "50%", border: "1px solid #f0b84a", color: "#f0b84a", fontSize: 8.5, display: "grid", placeItems: "center" }}>{i + 1}</span>{t}
            </div>
          ))}
        </div>
      </At>
    </Sheet>
  );
}

export function DesignBook() {
  const sheet = new URLSearchParams(location.search).get("sheet");
  const all: [string, ReactNode][] = [["02-1", <ColourType key="a" />], ["02-2", <GridSheet key="b" />], ["02-3", <Semantic key="c" />], ["02-4", <Responsive key="d" />], ["15-1", <Controls key="e" />], ["15-2", <Meters key="f" />]];
  return <div style={{ display: "flex", flexDirection: "column", gap: 0, background: BG, width: 1600 }}>{all.filter(([id]) => !sheet || sheet === id).map(([, el]) => el)}</div>;
}
