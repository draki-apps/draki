/**
 * Prefixes a site-relative path with Astro's configured `BASE_URL`
 * so links and public assets work seamlessly both at `/` and on
 * GitHub Pages subpaths like `/draki/`.
 */
export function withBase(path: string): string {
  const base = (import.meta.env.BASE_URL || '/').replace(/\/+$/, '');
  if (!path || path === '/') {
    return `${base}/`;
  }
  const normalized = path.startsWith('/') ? path : `/${path}`;
  return `${base}${normalized}`;
}
