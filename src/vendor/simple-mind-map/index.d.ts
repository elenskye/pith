import type { G, Svg } from "@svgdotjs/svg.js";

export interface RenderData {
  uid: string;
  text: string;
  richText: boolean;
  expand?: boolean;
  generalization?: RenderData[];
  range?: [number, number];
  pithDetached?: boolean;
  pithPosition?: { x: number; y: number };
  pithUnderline?: boolean;
  pithLine?: "curve" | "elbow";
  pithMinWidth?: number;
  pithMinHeight?: number;
  paddingX?: number;
  paddingY?: number;
  borderRadius?: number;
  borderWidth?: number;
  borderColor?: string;
  fillColor?: string;
  fontSize?: number;
  fontWeight?: number | string;
  fontStyle?: string;
  fontFamily?: string;
  color?: string;
  lineColor?: string;
  lineWidth?: number;
  shape?: string;
  image?: string;
  imageSize?: { custom: boolean; width: number; height: number };
  hyperlink?: string;
  note?: string;
  tag?: { text: string; style: { fill: string; color: string; fontSize: number; height: number } }[];
  pithMarkers?: string[];
  pithNumber?: string;
  pithRefs?: number[];
  dir?: "left" | "right";
  customTextWidth?: number;
}
export interface RenderTree { data: RenderData; children: RenderTree[]; smmVersion?: string }
export interface RenderNode {
  uid: string;
  left: number;
  top: number;
  width: number;
  height: number;
  layerIndex: number;
  dir?: "left" | "right" | "top" | "bottom";
  group: G;
  children: RenderNode[];
  parent: RenderNode | null;
  isGeneralization: boolean;
  pithMotion?: { x: number; y: number };
  _generalizationList: { generalizationNode: RenderNode }[];
  getData<K extends keyof RenderData>(key: K): RenderData[K];
  renderLine(deep?: boolean): void;
}
export type Layout = "logicalStructure" | "logicalStructureLeft" | "organizationStructure" | "pithTimeline" | "pithBrace" | "mindMap" | "fishbone" | "timeline" | "timeline2";
export interface PithOptions {
  page: string; ink: string; border: string; line: "curve" | "elbow";
  lineWidth: number; spineWidth: number; tickRadius: number; spineOffset: number;
  timeOffset: number; timeTop: number; timeGap: number;
  orgGap: number; orgIndent: number; orgFirstGap: number; orgStackGap: number;
  fishSide: number; fishSlope: number; ribIndent: number; detachedX: number; detachedY: number;
  /** 同级对齐：逻辑图、括号图、思维导图每层起点对齐，跳过手动定位的子树；组织结构图各列竖排从同一条线开始 */
  align?: boolean;
  /** 思维导图自动平衡：给各一级分支的高度和枝间距，交回每枝放哪边 */
  balance?: (heights: number[], gap: number) => ("left" | "right")[];
}
export type EditMode = "commit" | "cancel" | "enter" | "child";
export interface Icon {
  icon: string;
  style: { color?: string; size?: number };
}
export interface Options {
  el: HTMLElement;
  layout: Layout;
  data: RenderTree;
  pith: PithOptions;
  fishboneDeg?: number;
  themeConfig: Record<string, unknown>;
  pithTextCommit(node: RenderNode, html: string, mode: EditMode): void;
  customHyperlinkJump(url: string): void;
  customNoteContentShow: { show(text: string, x: number, y: number, node: RenderNode): void; hide(): void };
  createNodePrefixContent(node: RenderNode): { el: HTMLElement; width: number; height: number } | null;
  createNodePostfixContent(node: RenderNode): { el: HTMLElement; width: number; height: number } | null;
  hyperlinkIcon: Icon;
  noteIcon: Icon;
  customInnerElsAppendTo: HTMLElement;
  maxTag: number;
  textContentMargin: number;
  hoverRectPadding: number;
  addHistoryOnInit: boolean;
  customCheckEnableShortcut(): boolean;
  enableDragModifyNodeWidth: boolean;
  notShowExpandBtn: boolean;
  isDisableDrag: boolean;
  disableMouseWheelZoom: boolean;
  selectTextOnEnterEditText: boolean;
  openRealtimeRenderOnNodeTextEdit: boolean;
}
export interface Plugin { readonly instanceName: string }

export default class MindMap {
  static usePlugin(plugin: Plugin): typeof MindMap;
  constructor(options: Options);
  readonly opt: Options;
  readonly svg: Svg;
  readonly draw: G;
  readonly lineDraw: G;
  readonly otherDraw: G;
  readonly associativeLineDraw: G;
  readonly renderer: {
    root: RenderNode | null;
    setData(data: RenderTree): void;
    textEdit: { show(options: { node: RenderNode; isInserting?: boolean }): Promise<void> };
  };
  readonly view: { scale: number; x: number; y: number; transform(): void };
  readonly command: { pause(): void };
  readonly richText: { showTextEdit: boolean; hideEditText(nodes?: RenderNode[], mode?: EditMode): void; updateTextEditNode(): void };
  on(event: "node_tree_render_end", callback: () => void): void;
  on(event: "node_text_edit_change", callback: (data: { node: RenderNode; text: string; richText: boolean }) => void): void;
  setLayout(layout: Layout, notRender?: boolean): void;
  setThemeConfig(config: Record<string, unknown>, notRender?: boolean): void;
  resize(): void;
  render(callback?: (() => void) | null, source?: string): void;
  destroy(): void;
}
