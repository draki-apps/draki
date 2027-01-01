import { Column, ScrollArea, type LayoutProps } from "@draki/core";

export default function MdxLayout({ children }: LayoutProps) {
  return (
    <ScrollArea class="w-full h-full">
      <Column class="w-full p-6">{children}</Column>
    </ScrollArea>
  );
}
