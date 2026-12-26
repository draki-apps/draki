import { fontsource } from "@draki/core";

export const geist = fontsource("@fontsource/geist", {
  weights: [400, 500, 600, 700],
  subset: "latin",
});

export const geistMono = fontsource("@fontsource/geist-mono", {
  weights: [400, 500, 700],
  subset: "latin",
});

export const inter = fontsource("@fontsource/inter", {
  weights: [400, 600, 700],
  subset: "latin",
});

export const mono = fontsource("@fontsource/jetbrains-mono", {
  weights: [400, 700],
  styles: ["normal", "italic"],
  subset: "latin",
});
