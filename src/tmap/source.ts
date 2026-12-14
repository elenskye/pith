import { sampleImage, sampleImagePath, sampleSheet } from "./sample";
import { newId, type XmindSheet } from "./xmind";
import type { MapImages } from "./editor";

export interface MapSource {
  list(): Promise<string[]>;
  read(name: string): Promise<XmindSheet[]>;
  save(name: string, content: XmindSheet[]): Promise<void>;
}

const maps = new Map([[sampleSheet.title, [sampleSheet]]]);
const images = new Map([[sampleImagePath, sampleImage]]);

export const mockMapSource: MapSource = {
  async list() { return [...maps.keys()]; },
  async read(name) { return structuredClone(maps.get(name) ?? []); },
  async save(name, content) { maps.set(name, structuredClone(content)); },
};

export const mockMapImages: MapImages = {
  async put(file) {
    const src = `xap:resources/${newId()}`;
    const url = await new Promise<string>((resolve, reject) => {
      const reader = new FileReader();
      reader.onload = () => resolve(String(reader.result));
      reader.onerror = () => reject(reader.error);
      reader.readAsDataURL(file);
    });
    images.set(src, url);
    return src;
  },
  url(src) { return images.get(src) ?? ""; },
};
