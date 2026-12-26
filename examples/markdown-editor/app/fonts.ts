import { fontsource } from "@draki/core";

export const geist = fontsource("@fontsource/geist", {
  weights: [400, 500, 600, 700],
  subset: "latin",
});

export const geistMono = fontsource("@fontsource/geist-mono", {
  weights: [400, 500, 700],
  subset: "latin",
});

export const serif = fontsource("@fontsource/playfair-display", {
  weights: [400, 700],
  styles: ["normal", "italic"],
  subset: "latin",
});

// Aliases kept so typography showcase / legacy imports resolve cleanly to Geist.
export const inter = geist;
export const mono = geistMono;
