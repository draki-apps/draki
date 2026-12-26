import { twMerge } from "tailwind-merge";

/** Merge conditional Tailwind class strings at compile time (shadcn/ui convention). */
export function cn(...inputs: Array<string | false | null | undefined>): string {
  return twMerge(inputs.filter((x): x is string => typeof x === "string" && x.length > 0).join(" "));
}
