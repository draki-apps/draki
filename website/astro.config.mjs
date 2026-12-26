import react from '@astrojs/react';
import starlight from '@astrojs/starlight';
import tailwindcss from '@tailwindcss/vite';
import { defineConfig } from 'astro/config';

const siteUrl = process.env.SITE_URL?.trim() || 'https://draki-apps.github.io';
const basePath =
  process.env.BASE_PATH !== undefined ? process.env.BASE_PATH.trim() : '/draki';

export default defineConfig({
  site: siteUrl,
  base: basePath || undefined,
  integrations: [
    starlight({
      title: 'Draki',
      description:
        'Compile-time TSX-to-Native Rust UI framework targeting GPUI, Iced, Ratatui TUI, and WebAssembly with zero JS runtime.',
      favicon: '/favicon.svg',
      defaultLocale: 'root',
      locales: {
        root: {
          label: 'English',
          lang: 'en',
        },
      },
      editLink: {
        baseUrl: 'https://github.com/draki-apps/draki/edit/main/website/',
      },
      customCss: ['./src/styles/starlight.css'],
      components: {
        ThemeProvider: './src/components/docs/DocsThemeProvider.astro',
        SiteTitle: './src/components/docs/DocsSiteTitle.astro',
        SocialIcons: './src/components/docs/DocsHeaderLinks.astro',
      },
      sidebar: [
        {
          label: 'Overview',
          slug: 'docs',
        },
        {
          label: 'Start',
          items: [
            { label: 'What is Draki?', slug: 'docs/start/what-is-draki' },
            { label: 'Prerequisites', slug: 'docs/start/prerequisites' },
            { label: 'Create a Project', slug: 'docs/start/create-project' },
            { label: 'Project Structure', slug: 'docs/start/project-structure' },
            { label: 'Choosing an Engine', slug: 'docs/start/engines' },
          ],
        },
        {
          label: 'Core Concepts',
          items: [
            { label: 'Architecture & Partial Eval', slug: 'docs/concept/architecture' },
            { label: 'State & Rust Contracts', slug: 'docs/concept/state-and-contracts' },
            { label: 'Typed View Operators (draki_ops)', slug: 'docs/concept/draki-ops' },
            { label: 'Tailwind & data-* Styling', slug: 'docs/concept/styling' },
            { label: 'File-Based App Router', slug: 'docs/concept/app-router' },
          ],
        },
        {
          label: 'Develop',
          items: [
            { label: 'Configuration (draki.json)', slug: 'docs/develop/configuration' },
            { label: 'Calling Rust & Async Tasks', slug: 'docs/develop/calling-rust' },
            { label: 'UI Kits & Components', slug: 'docs/develop/components-and-kits' },
            { label: 'Motion & GPU Charts', slug: 'docs/develop/motion-and-charts' },
            { label: 'Shortcuts, A11y, DnD & i18n', slug: 'docs/develop/shortcuts-and-a11y' },
            { label: 'DevTools & Recording', slug: 'docs/develop/debugging-and-devtools' },
            { label: 'Testing & BDD', slug: 'docs/develop/testing' },
          ],
        },
        {
          label: 'Distribute',
          items: [
            { label: 'Bundling Overview', slug: 'docs/distribute/overview' },
            { label: 'Desktop Installers & Updater', slug: 'docs/distribute/desktop-bundles' },
            { label: 'GPUI & WebAssembly Deployment', slug: 'docs/distribute/wasm-deployment' },
            { label: 'CI/CD Pipelines', slug: 'docs/distribute/ci-pipelines' },
          ],
        },
        {
          label: 'Learn',
          items: [
            { label: 'Reactive State Workbench (WASM)', slug: 'docs/learn/counter-workbench' },
            { label: 'GPU Telemetry & Charts (WASM)', slug: 'docs/learn/gpu-charts-dashboard' },
            { label: 'Multi-Route Studio (WASM)', slug: 'docs/learn/multi-route-studio' },
            { label: 'Multi-Window Desktop Apps', slug: 'docs/learn/multi-window' },
          ],
        },
        {
          label: 'Plugins',
          items: [
            { label: 'Plugin Architecture & Sync', slug: 'docs/plugin/overview' },
            { label: 'Desktop & Window System', slug: 'docs/plugin/desktop-system' },
            { label: 'OS I/O, Security & Updater', slug: 'docs/plugin/data-and-io' },
            { label: 'UI Capability Plugins & MDX', slug: 'docs/plugin/ui-capabilities' },
          ],
        },
        {
          label: 'Reference',
          items: [
            { label: 'CLI Reference', slug: 'docs/reference/cli' },
            { label: 'draki.json Schema', slug: 'docs/reference/config' },
            { label: 'Crates & npm Packages', slug: 'docs/reference/crates-and-packages' },
          ],
        },
      ],
    }),
    react(),
  ],
  vite: {
    plugins: [tailwindcss()],
  },
});
