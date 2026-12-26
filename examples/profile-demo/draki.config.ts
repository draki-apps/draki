import { defineConfig } from "@draki/core";
import { iced } from "@draki/iced-core";

export default defineConfig({
  appDir: "./app",
  target: iced({
    outDir: "./src/generated",
    defaultTheme: "dark",
  }),
});
