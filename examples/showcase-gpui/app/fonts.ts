import { fontsource } from "@draki/core";

export const sans = fontsource("@fontsource/inter", {
  weights: [400, 500, 600, 700],
  subset: "latin",
});

export const mono = fontsource("@fontsource/jetbrains-mono", {
  weights: [400, 600],
  subset: "latin",
});
