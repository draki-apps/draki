import { cva, type VariantProps } from "class-variance-authority";
import { twMerge } from "tailwind-merge";
import { Link, Show, useRoute, type DrakiChild } from "@draki/core";

const navLinkStyle = cva("px-3 py-2 rounded-md text-sm font-medium border", {
  variants: {
    variant: {
      sidebar:
        "w-full bg-neutral-100 border-neutral-200 text-neutral-800 hover:bg-neutral-200 active:bg-neutral-300 dark:bg-neutral-800 dark:border-neutral-700 dark:text-neutral-100 dark:hover:bg-neutral-700 dark:active:bg-neutral-900",
      tab: "bg-slate-200 border-slate-300 text-slate-800 hover:bg-slate-300 active:bg-slate-400 dark:bg-slate-800 dark:border-slate-700 dark:text-slate-100 dark:hover:bg-slate-700 dark:active:bg-slate-900",
      primary:
        "bg-blue-600 border-blue-500 text-white shadow-sm hover:bg-blue-500 hover:shadow-md active:bg-blue-700 active:shadow-none",
      ghost:
        "bg-white border-neutral-300 text-neutral-700 hover:bg-neutral-100 hover:text-neutral-900 active:bg-neutral-200 dark:bg-neutral-900 dark:border-neutral-700 dark:text-neutral-300 dark:hover:bg-neutral-800 dark:hover:text-white dark:active:bg-neutral-950",
    },
  },
  defaultVariants: { variant: "sidebar" },
});

const activeLinkClass =
  "bg-blue-600 border-blue-500 text-white hover:bg-blue-500 active:bg-blue-700 dark:bg-blue-600 dark:border-blue-500 dark:text-white dark:hover:bg-blue-500 dark:active:bg-blue-700";

export interface NavLinkProps extends VariantProps<typeof navLinkStyle> {
  href?: string;
  replace?: boolean;
  back?: boolean;
  forward?: boolean;
  className?: string;
  children?: DrakiChild;
}

export function NavLink({
  variant,
  href,
  replace,
  back,
  forward,
  className,
  children,
}: NavLinkProps) {
  const baseClass = twMerge(navLinkStyle({ variant }), className);

  if (href) {
    const route = useRoute();
    const activeClass = twMerge(navLinkStyle({ variant }), activeLinkClass, className);

    return (
      <Show
        when={route.is(href)}
        fallback={
          <Link href={href} replace={replace} class={baseClass}>
            {children}
          </Link>
        }
      >
        <Link href={href} replace={replace} class={activeClass}>
          {children}
        </Link>
      </Show>
    );
  }

  return (
    <Link replace={replace} back={back} forward={forward} class={baseClass}>
      {children}
    </Link>
  );
}
