// 导出件里那张静态图：默认参数，推演型推到默认那一轮。另起一个 Worker 算，不动屏上正看着的。
import { UNDER } from "../messages.ts";
import type { Still } from "../document";
import { Engine, type Ask } from "./engine.ts";
import type { Setup } from "./source";

/** 高分屏上也够清楚；太大就换小的 */
const SCALES = [2, 1];

function png(bitmap: ImageBitmap, scale: number): string {
  const canvas = document.createElement("canvas");
  canvas.width = (bitmap.width * scale) / SCALES[0];
  canvas.height = (bitmap.height * scale) / SCALES[0];
  canvas.getContext("2d")!.drawImage(bitmap, 0, 0, canvas.width, canvas.height);
  return canvas.toDataURL("image/png");
}

/** 算不出、停不下来的交回空的：导出件没有图也还有目标和依据 */
export function still(script: (setup: Setup) => string, setup: Setup, ask: Ask): Promise<Still> {
  return new Promise((resolve) => {
    const done = (image: Still) => {
      engine.stop();
      resolve(image);
    };
    const none = () => done({ svg: "", under: "" });
    const engine = new Engine(script, setup, () => SCALES[0], {
      frame({ round, svg, bitmap }) {
        if (round >= ask.round) done({ svg, under: bitmap ? (SCALES.map((s) => png(bitmap, s)).find((s) => s.length <= UNDER) ?? "") : "" });
        bitmap?.close();
      },
      wrong: none,
      stuck: none,
      dead: none,
    });
    engine.want(ask);
  });
}
