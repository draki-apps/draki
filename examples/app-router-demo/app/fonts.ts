import { fontsource } from "@draki/core";

export const inter = fontsource("@fontsource/inter", {
  weights: [400, 600, 700],
  subset: "latin",
});

export const serif = fontsource("@fontsource/playfair-display", {
  weights: [400, 700],
  styles: ["normal", "italic"],
  subset: "latin",
});

export const mono = fontsource("@fontsource/jetbrains-mono", {
  weights: [400, 700],
  styles: ["normal", "italic"],
  subset: "latin",
});
