import {
  Check,
  Code2,
  Copy,
  ExternalLink,
  Layers,
  Play,
  RotateCw,
  Sparkles,
} from 'lucide-react';
import { useEffect, useState } from 'react';
import {
  GPUI_WASM_EXAMPLES,
  type GpuiWasmExample,
} from '../../data/examples';

interface GpuiWasmWorkbenchProps {
  baseUrl: string;
  initialSlug?: GpuiWasmExample['slug'];
  singleSlug?: GpuiWasmExample['slug'];
  autoStart?: boolean;
  compact?: boolean;
}

type CodeTab = 'tsx' | 'rust' | 'config';

function buildAssetUrl(baseUrl: string, path: string): string {
  const base = (baseUrl || '/').replace(/\/+$/, '');
  const clean = path.startsWith('/') ? path : `/${path}`;
  return `${base}${clean}`;
}

export default function GpuiWasmWorkbench({
  baseUrl,
  initialSlug = 'counter',
  singleSlug,
  autoStart = false,
  compact = false,
}: GpuiWasmWorkbenchProps) {
  const [activeSlug, setActiveSlug] = useState<GpuiWasmExample['slug']>(
    singleSlug ?? initialSlug,
  );
  const [mounted, setMounted] = useState<boolean>(autoStart);
  const [reloadNonce, setReloadNonce] = useState(0);
  const [status, setStatus] = useState<'idle' | 'loading' | 'ready' | 'error'>(
    autoStart ? 'loading' : 'idle',
  );
  const [errorMsg, setErrorMsg] = useState<string | null>(null);
  const [showCode, setShowCode] = useState(false);
  const [codeTab, setCodeTab] = useState<CodeTab>('tsx');
  const [copied, setCopied] = useState(false);

  const current =
    GPUI_WASM_EXAMPLES.find((ex) => ex.slug === activeSlug) ??
    GPUI_WASM_EXAMPLES[0];

  const iframeUrl = buildAssetUrl(
    baseUrl,
    `/wasm-examples/${current.slug}/index.html`,
  );
  const docUrl = buildAssetUrl(baseUrl, current.docPath);

  useEffect(() => {
    const onMessage = (event: MessageEvent) => {
      const data = event.data;
      if (!data || typeof data !== 'object') return;
      if (data.type === 'draki-wasm-ready' && data.slug === activeSlug) {
        setStatus('ready');
        setErrorMsg(null);
      } else if (data.type === 'draki-wasm-error' && data.slug === activeSlug) {
        setStatus('error');
        setErrorMsg(
          typeof data.message === 'string'
            ? data.message
            : 'WebGPU/WebGL2 initialization failed',
        );
      }
    };
    window.addEventListener('message', onMessage);
    return () => window.removeEventListener('message', onMessage);
  }, [activeSlug]);

  const handleSelectSlug = (slug: GpuiWasmExample['slug']) => {
    if (slug === activeSlug && mounted) return;
    setActiveSlug(slug);
    setMounted(true);
    setStatus('loading');
    setErrorMsg(null);
    setReloadNonce((n) => n + 1);
  };

  const handleLaunch = () => {
    setMounted(true);
    setStatus('loading');
    setErrorMsg(null);
    setReloadNonce((n) => n + 1);
  };

  const handleReload = () => {
    setMounted(true);
    setStatus('loading');
    setErrorMsg(null);
    setReloadNonce((n) => n + 1);
  };

  const activeSnippet =
    codeTab === 'tsx'
      ? current.tsxSnippet
      : codeTab === 'rust'
        ? current.rustSnippet
        : current.configSnippet;

  const handleCopy = async () => {
    try {
      await navigator.clipboard.writeText(activeSnippet);
      setCopied(true);
      window.setTimeout(() => setCopied(false), 1600);
    } catch {
      // Clipboard API may be blocked in non-secure contexts
    }
  };

  const stageHeight = mounted
    ? compact
      ? 'h-[480px] sm:h-[540px]'
      : 'h-[520px] sm:h-[620px]'
    : compact
      ? 'min-h-[480px] sm:h-[540px]'
      : 'min-h-[520px] sm:h-[620px]';

  return (
    <div className="not-content overflow-hidden rounded-2xl border border-white/[0.1] bg-[#12141a] text-[#f3f3f6] shadow-[0_28px_72px_-28px_rgba(0,0,0,0.9)]">
      {/* Embedded Studio Header Bar */}
      <div className="flex flex-wrap items-center justify-between gap-3 border-b border-white/[0.08] bg-[#161922] px-4 py-3">
        <div className="flex flex-wrap items-center gap-2">
          {!singleSlug ? (
            <div
              className="inline-flex flex-wrap items-center gap-1 rounded-xl border border-white/[0.08] bg-[#0d0e13] p-1"
              role="tablist"
              aria-label="GPUI WebAssembly examples"
            >
              {GPUI_WASM_EXAMPLES.map((example) => {
                const isSelected = example.slug === activeSlug;
                return (
                  <button
                    key={example.slug}
                    type="button"
                    role="tab"
                    aria-selected={isSelected}
                    onClick={() => handleSelectSlug(example.slug)}
                    className={`cursor-pointer rounded-lg px-3 py-1.5 text-xs font-medium transition-colors ${
                      isSelected
                        ? 'bg-[#e85d3f] text-white shadow-sm'
                        : 'text-[#a1a5b5] hover:bg-white/[0.06] hover:text-white'
                    }`}
                  >
                    {example.shortTitle}
                  </button>
                );
              })}
            </div>
          ) : (
            <div className="flex items-center gap-2">
              <span className="inline-flex items-center gap-1.5 rounded-md border border-[#e85d3f]/35 bg-[#e85d3f]/15 px-2 py-0.5 font-mono text-[11px] font-semibold text-[#ff967f]">
                <Layers className="h-3 w-3" />
                GPUI 0.3 WASM
              </span>
              <span className="text-sm font-semibold text-[#f8f8fa]">
                {current.title}
              </span>
            </div>
          )}

          {/* Live Runtime Status Indicator */}
          <span className="inline-flex items-center gap-1.5 rounded-full border border-white/[0.08] bg-white/[0.03] px-2.5 py-1 font-mono text-[11px] text-[#b4b8c8]">
            <span
              className={`h-2 w-2 rounded-full ${
                status === 'ready'
                  ? 'bg-[#10b981]'
                  : status === 'loading'
                    ? 'animate-pulse bg-[#f59e0b]'
                    : status === 'error'
                      ? 'bg-[#ef4444]'
                      : 'bg-[#6b7280]'
              }`}
              aria-hidden="true"
            />
            {status === 'ready'
              ? 'WebGPU / WebGL2 Live'
              : status === 'loading'
                ? 'Booting WASM...'
                : status === 'error'
                  ? 'Canvas Error'
                  : 'Ready to Launch'}
          </span>
        </div>

        <div className="flex items-center gap-2">
          <button
            type="button"
            onClick={() => setShowCode((v) => !v)}
            className={`inline-flex cursor-pointer items-center gap-1.5 rounded-lg border px-2.5 py-1.5 text-xs font-medium transition-colors ${
              showCode
                ? 'border-[#e85d3f]/50 bg-[#e85d3f]/15 text-[#ffad99]'
                : 'border-white/[0.1] bg-white/[0.03] text-[#c8ccd8] hover:border-white/[0.2] hover:text-white'
            }`}
          >
            <Code2 className="h-3.5 w-3.5" />
            <span>{showCode ? 'Hide Source' : 'Source'}</span>
          </button>

          {mounted && (
            <button
              type="button"
              onClick={handleReload}
              aria-label="Reload GPUI WASM canvas"
              className="inline-flex cursor-pointer items-center gap-1.5 rounded-lg border border-white/[0.1] bg-white/[0.03] px-2.5 py-1.5 text-xs font-medium text-[#c8ccd8] transition-colors hover:border-white/[0.2] hover:text-white"
            >
              <RotateCw className="h-3.5 w-3.5" />
              <span className="hidden sm:inline">Reload</span>
            </button>
          )}

          <a
            href={iframeUrl}
            target="_blank"
            rel="noopener noreferrer"
            className="inline-flex items-center gap-1.5 rounded-lg border border-white/[0.1] bg-white/[0.03] px-2.5 py-1.5 text-xs font-medium text-[#c8ccd8] no-underline transition-colors hover:border-white/[0.2] hover:text-white"
          >
            <ExternalLink className="h-3.5 w-3.5" />
            <span className="hidden sm:inline">Fullscreen</span>
          </a>
        </div>
      </div>

      {/* Main Split: Live GPUI Canvas + Optional Source Inspector */}
      <div className={`grid ${showCode ? 'lg:grid-cols-[1.35fr_0.85fr]' : 'grid-cols-1'}`}>
        <div className={`relative w-full bg-[#0d0e12] ${stageHeight}`}>
          {mounted ? (
            <iframe
              key={`${current.slug}-${reloadNonce}`}
              src={iframeUrl}
              title={`${current.title} — Live GPUI WASM Demo`}
              className="h-full w-full border-0 bg-[#0d0e12]"
              loading="eager"
              allow="clipboard-read; clipboard-write"
            />
          ) : (
            <div className="flex h-full w-full flex-col items-center justify-center bg-[radial-gradient(65%_65%_at_50%_30%,rgba(232,93,63,0.14)_0%,rgba(13,14,18,0)_72%)] px-5 py-8 text-center sm:px-6 sm:py-0">
              <div className="mb-3 inline-flex items-center gap-2 rounded-full border border-[#e85d3f]/35 bg-[#e85d3f]/12 px-3 py-1 font-mono text-[11px] font-medium text-[#ff967f]">
                <Sparkles className="h-3.5 w-3.5" />
                {current.eyebrow}
              </div>
              <h3 className="max-w-lg text-xl font-semibold tracking-tight text-[#f8f8fa] sm:text-2xl">
                {current.title}
              </h3>
              <p className="mt-2.5 max-w-xl text-sm leading-relaxed text-[#9ea3b4]">
                {current.summary}
              </p>

              <ul className="mt-5 grid max-w-xl grid-cols-1 gap-2 text-left text-xs text-[#c8ccd8] sm:grid-cols-2">
                {current.highlights.map((item) => (
                  <li
                    key={item}
                    className="flex items-start gap-2 rounded-lg border border-white/[0.07] bg-white/[0.025] px-3 py-2"
                  >
                    <span className="mt-1 h-1.5 w-1.5 shrink-0 rounded-full bg-[#e85d3f]" />
                    <span>{item}</span>
                  </li>
                ))}
              </ul>

              <div className="mt-7 flex flex-wrap items-center justify-center gap-3">
                <button
                  type="button"
                  onClick={handleLaunch}
                  className="inline-flex cursor-pointer items-center gap-2 rounded-full border border-[#ffa088]/45 bg-gradient-to-b from-[#ee6b4d] to-[#d94c2d] px-5 py-2.5 text-sm font-medium text-white shadow-[0_12px_28px_-10px_rgba(232,93,63,0.7)] transition-transform hover:-translate-y-0.5"
                >
                  <Play className="h-4 w-4 fill-current" />
                  Launch Live GPUI WASM
                </button>
                <a
                  href={docUrl}
                  className="inline-flex items-center gap-1.5 rounded-full border border-white/[0.12] bg-white/[0.03] px-4 py-2.5 text-sm font-medium text-[#d4d7e2] no-underline transition-colors hover:border-white/[0.24] hover:text-white"
                >
                  Walkthrough Docs
                </a>
              </div>

              <p className="mt-4 font-mono text-[11px] text-[#6d7285]">
                wasm32-unknown-unknown · gpui_platform::single_threaded_web() · -49.3% raw / -31.6% gzip · zero COOP/COEP
              </p>
            </div>
          )}

          {errorMsg && (
            <div className="pointer-events-none absolute right-4 bottom-4 left-4 rounded-xl border border-[#ef4444]/40 bg-[#1a1012]/95 px-4 py-3 text-xs text-[#fecaca]">
              <strong>WASM runtime note:</strong> {errorMsg}
            </div>
          )}
        </div>

        {/* Source Code Inspector */}
        {showCode && (
          <div className="flex flex-col border-t border-white/[0.08] bg-[#0e1015] lg:border-t-0 lg:border-l">
            <div className="flex items-center justify-between border-b border-white/[0.08] px-3.5 py-2.5">
              <div className="flex items-center gap-1">
                {(
                  [
                    ['tsx', 'app/page.tsx'],
                    ['rust', 'app/page.rs'],
                    ['config', 'draki.json'],
                  ] as const
                ).map(([tab, label]) => (
                  <button
                    key={tab}
                    type="button"
                    onClick={() => setCodeTab(tab)}
                    className={`cursor-pointer rounded-md px-2.5 py-1 font-mono text-[11px] transition-colors ${
                      codeTab === tab
                        ? 'bg-white/[0.1] font-semibold text-white'
                        : 'text-[#8e94a7] hover:text-white'
                    }`}
                  >
                    {label}
                  </button>
                ))}
              </div>

              <button
                type="button"
                onClick={handleCopy}
                aria-label="Copy code snippet"
                className="inline-flex cursor-pointer items-center gap-1 rounded-md border border-white/[0.1] bg-white/[0.03] px-2 py-1 font-mono text-[11px] text-[#c8ccd8] hover:text-white"
              >
                {copied ? (
                  <>
                    <Check className="h-3 w-3 text-[#10b981]" />
                    <span>Copied</span>
                  </>
                ) : (
                  <>
                    <Copy className="h-3 w-3" />
                    <span>Copy</span>
                  </>
                )}
              </button>
            </div>

            <pre className="m-0 flex-1 overflow-auto p-4 font-mono text-[12px] leading-relaxed text-[#d4d7e2]">
              <code>{activeSnippet}</code>
            </pre>

            <div className="flex items-center justify-between border-t border-white/[0.08] px-4 py-2.5 font-mono text-[11px] text-[#8e94a7]">
              <span>crate: {current.crateName}</span>
              <a
                href={docUrl}
                className="text-[#ff967f] no-underline hover:underline"
              >
                Read tutorial →
              </a>
            </div>
          </div>
        )}
      </div>

      {/* Footer Info Strip */}
      <div className="flex flex-wrap items-center justify-between gap-2 border-t border-white/[0.08] bg-[#14161e] px-4 py-2.5 text-xs text-[#9ea3b4]">
        <span>{current.summary}</span>
        <span className="font-mono text-[11px] text-[#7c8194]">
          examples/{current.crateName}
        </span>
      </div>
    </div>
  );
}
