import { Container, type LayoutProps } from "@draki/core";

export default function RootLayout({ children }: LayoutProps) {
  return (
    <Container class="w-full h-full bg-white dark:bg-[#121315] transition-colors duration-200">
      {children}
    </Container>
  );
}
