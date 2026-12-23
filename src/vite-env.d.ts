/// <reference types="vite/client" />

/** 实验的外壳，单独打成一段脚本加一段样式（scripts/lab-shell.ts） */
declare module "virtual:lab-shell" {
  export const script: string;
  export const style: string;
  export const scriptHash: string;
  export const styleHash: string;
  export const fonts: { family: string; weight: string; file: string }[];
}
