import { useState, type CSSProperties } from "react";
import { Mark } from "@/shared/marks";
import type { MapEditor, TopicSelection } from "./editor";
import type { AttachedSource } from "./MapSources";
import type { Background, BranchColor, Line, MapPalette, Marker, Structure, Swatch, TopicStyle } from "./xmind";

const structures: [Structure, string][] = [
  ["right", "逻辑图向右"], ["left", "逻辑图向左"], ["org", "组织结构图"], ["time", "竖向时间线"],
  ["brace", "括号图"], ["map", "思维导图"], ["fish", "鱼骨图"], ["timeline", "横向时间线"],
];
const chart: BranchColor[] = [1, 2, 3, 4, 5];
const tabs = ["style", "canvas"] as const;
const swatches: [Swatch, string][] = [["none", "无"], ...chart.map((color): [BranchColor, string] => [color, `图表色 ${color}`]), ["raised", "纸色"], ["tint", "淡色"]];
const markers: [Marker, string, string][] = [["symbol-question", "问号", "question"], ["star-purple", "星", "star"]];

export function StructureButtons({ value, choose }: { value?: Structure; choose(value: Structure): void }) {
  return <div className="tm-structs">
    {structures.map(([key, label]) => <button key={key} className={`pith-ink${value === key ? " is-on" : ""}`}
      aria-pressed={value === undefined ? undefined : value === key} onClick={() => choose(key)}>
      <Mark path={`structures/${key}`} /><span>{label}</span>
    </button>)}
  </div>;
}

function Segments<T extends string | number>({ label, options, active, choose, disabled }: {
  label: string; options: [T, string][]; active(value: T): boolean; choose(value: T): void; disabled?: (value: T) => boolean;
}) {
  return <div className="pith-seg pith-seg--s" role="group" aria-label={label}>
    {options.map(([value, text]) => <button key={value} className={active(value) ? "is-on" : ""} aria-pressed={active(value)}
      disabled={disabled?.(value)} onClick={() => { if (!active(value)) choose(value); }}>{text}</button>)}
  </div>;
}

function Check({ label, checked, change, disabled }: { label: string; checked: boolean; change(value: boolean): void; disabled?: boolean }) {
  return <label className="tm-check"><input type="checkbox" className="pith-check" checked={checked} disabled={disabled}
    onChange={(event) => change(event.currentTarget.checked)} />{label}</label>;
}

function Swatches<T extends Swatch | Background | "auto">({ label, options, active, choose }: {
  label: string; options: [T, string][]; active(value: T): boolean; choose(value: T): void;
}) {
  return <div className="tm-swatches" role="group" aria-label={label}>
    {options.map(([value, text]) => {
      const color = typeof value === "number" ? `chart-${value}` : value;
      return <button key={value} aria-label={text} aria-pressed={active(value)}
        className={`tm-swatch${active(value) ? " is-on" : ""}${value === "auto" ? " tm-swatch-auto" : ""}`}
        style={{ "--swatch": `var(--color-${color})` } as CSSProperties}
        onClick={() => { if (!active(value)) choose(value); }}>{value === "auto" ? text : value === "none" ? <i /> : null}</button>;
    })}
  </div>;
}

export function MapFormat({ map, selection, visible, busy, books, openSource, openHang }: {
  map: MapEditor; selection: TopicSelection[]; visible: boolean; busy: boolean; books: AttachedSource[];
  openSource(key: string): void; openHang(): void;
}) {
  const [tab, setTab] = useState<"style" | "canvas">("style");
  const all = (matches: (topic: TopicSelection) => boolean) => !!selection.length && selection.every(matches);
  const rootOnly = all((topic) => topic.root);
  const branches = selection.filter((topic) => !topic.root);
  const fonts = map.fonts;
  const sizes = map.fontSizes;
  const shapeOptions: [NonNullable<TopicStyle["shape"]>, string][] = [["box", "圆角框"], ["pill", "胶囊"], ["line", "下划线"]];
  const logical = map.structure === "left" || map.structure === "right" || map.structure === "map";

  return <aside id="m-side" className="pith-panel tm-panel" aria-label="格式侧栏" hidden={!visible} inert={busy}>
    <div className="pith-seg pith-seg--s" role="tablist" aria-label="格式侧栏" onKeyDown={(event) => {
      if (event.key !== "ArrowLeft" && event.key !== "ArrowRight" && event.key !== "Home" && event.key !== "End") return;
      event.preventDefault();
      const next = event.key === "Home" ? "style" : event.key === "End" ? "canvas" : tab === "style" ? "canvas" : "style";
      setTab(next);
      event.currentTarget.querySelector<HTMLButtonElement>(`#m-tab-${next}`)?.focus();
    }}>
      {tabs.map((key) => <button key={key} role="tab" className={tab === key ? "is-on" : ""}
        id={`m-tab-${key}`} aria-controls={`m-p-${key}`} aria-selected={tab === key} tabIndex={tab === key ? 0 : -1}
        onClick={() => setTab(key)}>{key === "style" ? "样式" : "画布"}</button>)}
    </div>
    <div id="m-p-style" role="tabpanel" aria-labelledby="m-tab-style" hidden={tab !== "style"}>
      <fieldset disabled={!selection.length}>
        <section className="pith-panel-grp">
          <h3 className="pith-panel-grp-h">形状</h3>
          <Segments label="形状" options={shapeOptions} active={(value) => all(({ style }) => style.shape === value)}
            disabled={(value) => rootOnly && value === "line"} choose={(shape) => map.setStyle({ shape })} />
        </section>
        <section className="pith-panel-grp tm-fonts">
          <h3 className="pith-panel-grp-h">字</h3>
          <div className="tm-checks">
            <Check label="加粗" checked={rootOnly || all(({ root, style }) => root || style.fontWeight === "bold" || Number(style.fontWeight) >= 600)}
              disabled={rootOnly} change={(bold) => map.setStyle({ bold })} />
            <Check label="斜体" checked={all(({ style }) => style.fontStyle === "italic" || style.fontStyle === "oblique")}
              change={(on) => map.setStyle({ fontStyle: on ? "italic" : "normal" })} />
          </div>
          <Segments label="字号" options={sizes.map((size, index) => [size, ["小", "中", "大", "特大"][index]])}
            active={(size) => all(({ style }) => style.fontSize === size)} choose={(fontSize) => map.setStyle({ fontSize })} />
          <Segments label="字体" options={[[fonts[0], "衬线"], [fonts[1], "无衬线"]]}
            active={(font) => all(({ style }) => style.fontFamily === font || style.fontFamily === (font === fonts[0] ? "serif" : "sans-serif"))}
            choose={(fontFamily) => map.setStyle({ fontFamily })} />
        </section>
        <section className="pith-panel-grp">
          <h3 className="pith-panel-grp-h">填充</h3>
          <Swatches label="填充" options={swatches} active={(color) => all(({ style, fill }) =>
            fill === undefined ? color === "none" ? style.fill === "transparent" || style.fill === "none" : style.fill === map.swatches(color) : fill === color)}
            choose={(fillSwatch) => map.setStyle({ fillSwatch, fill: map.swatches(fillSwatch) })} />
        </section>
        <section className="pith-panel-grp tm-borders">
          <h3 className="pith-panel-grp-h">边框</h3>
          <Swatches label="边框" options={swatches} active={(color) => all(({ style, border }) =>
            color === "none" ? style.borderWidth === 0 : style.borderWidth !== 0 && (border ?? style.borderColor) === (border === undefined ? map.swatches(color) : color))}
            choose={(borderSwatch) => map.setStyle(borderSwatch === "none"
              ? { borderSwatch, borderColor: "none", borderWidth: 0 }
              : { borderSwatch, borderColor: map.swatches(borderSwatch) })} />
          <Segments label="边框粗细" options={[[1, "细"], [2, "粗"]]} active={(width) => all(({ style }) =>
            !!style.borderWidth && (width === 2 ? style.borderWidth >= 2 : style.borderWidth < 2))}
            disabled={() => all(({ style }) => !style.borderWidth)} choose={(borderWidth) => map.setStyle({ borderWidth })} />
        </section>
        <section className="pith-panel-grp">
          <h3 className="pith-panel-grp-h">连线</h3>
          <Segments<Line> label="连线" options={[["curve", "曲线"], ["elbow", "折线"]]} disabled={() => !logical}
            active={(line) => all(({ style }) => style.line === line)} choose={(line) => map.setStyle({ line })} />
        </section>
        <section className="pith-panel-grp">
          <h3 className="pith-panel-grp-h">标记</h3>
          <div className="tm-marks">
            {markers.map(([marker, label, icon]) => {
              const on = all((topic) => topic.markers.includes(marker));
              return <button key={marker} className={`pith-button pith-button--quiet pith-button--s${on ? " is-on" : ""}`}
                aria-pressed={on} onClick={() => map.toggleMarker(marker)}><Mark path={`markers/${icon}`} />{label}</button>;
            })}
          </div>
        </section>
        <section className="pith-panel-grp">
          <h3 className="pith-panel-grp-h">分支颜色</h3>
          <fieldset disabled={rootOnly}>
            <Swatches<BranchColor | "auto"> label="分支颜色" options={[["auto", "跟配色"], ...chart.map((color): [BranchColor, string] => [color, `图表色 ${color}`])]}
              active={(color) => !!branches.length && branches.every(({ style }) => (style.branchColor ?? "auto") === color)}
              choose={(color) => map.setStyle({ branchColor: color === "auto" ? null : color, branchInk: color === "auto" ? undefined : map.swatches(color) })} />
          </fieldset>
        </section>
      </fieldset>
    </div>
    <div id="m-p-canvas" role="tabpanel" aria-labelledby="m-tab-canvas" hidden={tab !== "canvas"}>
      <section className="pith-panel-grp">
        <h3 className="pith-panel-grp-h">挂的原文</h3>
        {!!books.length && <div className="tm-panel-sources grid justify-items-start">
          {books.map(({ key, title }) => <button key={key} type="button" className="pith-link text-left"
            onClick={() => openSource(key)}>{title}</button>)}
        </div>}
        <button className="pith-button pith-button--quiet pith-button--s" onClick={openHang}>挂原文…</button>
      </section>
      <section className="pith-panel-grp">
        <h3 className="pith-panel-grp-h">结构</h3>
        <StructureButtons value={map.structure} choose={(value) => { map.structure = value; }} />
      </section>
      <section className="pith-panel-grp">
        <h3 className="pith-panel-grp-h">配色</h3>
        <Segments<MapPalette> label="配色" options={[["ink", "纸墨"], ["branches", "五色枝"]]}
          active={(value) => map.palette === value} choose={(value) => { map.palette = value; }} />
      </section>
      <section className="pith-panel-grp">
        <h3 className="pith-panel-grp-h">线型</h3>
        <Segments<Line> label="线型" options={[["curve", "曲线"], ["elbow", "折线"]]} disabled={() => !logical}
          active={(value) => map.line === value} choose={(value) => { map.line = value; }} />
      </section>
      <section className="pith-panel-grp">
        <h3 className="pith-panel-grp-h">背景</h3>
        <Swatches<Background> label="背景" options={[["page", "纸"], ["raised", "白"], ["tint", "淡"]]}
          active={(value) => map.background === value} choose={(value) => map.setBackground(value)} />
      </section>
      <section className="pith-panel-grp">
        <h3 className="pith-panel-grp-h">布局</h3>
        {map.structure === "map" && <Check label="自动平衡" checked={map.balanced} change={(on) => { map.balanced = on; }} />}
        <Check label="紧凑" checked={map.compact} change={(on) => { map.compact = on; }} />
        <Check label="同级对齐" checked={map.align} disabled={!map.alignable} change={(on) => { map.align = on; }} />
        <Check label="分支自由布局" checked={map.free} change={(on) => { map.free = on; }} />
        <Check label="主题层叠" checked={map.overlap} disabled={!map.free} change={(on) => { map.overlap = on; }} />
      </section>
    </div>
  </aside>;
}
