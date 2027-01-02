import { CheckCircle2, MinusCircle } from 'lucide-react';
import { useState } from 'react';
import { ENGINE_SPECS, type EngineSpec } from '../../data/site';

export default function EngineComparisonPanel() {
  const [selected, setSelected] = useState<EngineSpec['id']>('gpui');
  const active =
    ENGINE_SPECS.find((e) => e.id === selected) ?? ENGINE_SPECS[0];

  return (
    <div className="dk-surface overflow-hidden rounded-2xl">
      <div className="flex flex-wrap items-center justify-between gap-3 border-b border-white/[0.08] bg-[#161922] px-5 py-3.5">
        <div className="flex flex-wrap items-center gap-1.5" role="tablist" aria-label="Draki rendering engines">
          {ENGINE_SPECS.map((engine) => {
            const isSelected = engine.id === selected;
            return (
              <button
                key={engine.id}
                type="button"
                role="tab"
                aria-selected={isSelected}
                onClick={() => setSelected(engine.id)}
                className={`cursor-pointer rounded-full px-3.5 py-1.5 text-xs font-medium transition-colors ${
                  isSelected
                    ? 'bg-[#e85d3f] text-white'
                    : 'bg-white/[0.04] text-[#a1a5b5] hover:bg-white/[0.08] hover:text-white'
                }`}
              >
                {engine.name}
              </button>
            );
          })}
        </div>

        <span className="font-mono text-[11px] text-[#8e94a7]">
          draki targets --engine {active.id}
        </span>
      </div>

      <div className="grid gap-6 p-5 sm:p-7 lg:grid-cols-[1.1fr_0.9fr]">
        <div className="space-y-4">
          <div className="flex flex-wrap items-center gap-2.5">
            <h3 className="text-xl font-semibold tracking-tight text-[#f8f8fa]">
              {active.name}
            </h3>
            <span className="rounded-full border border-[#e85d3f]/35 bg-[#e85d3f]/12 px-2.5 py-0.5 font-mono text-[11px] text-[#ff967f]">
              {active.badge}
            </span>
          </div>

          <p className="text-sm leading-relaxed text-[#a1a5b5]">
            {active.summary}
          </p>

          <div className="grid grid-cols-1 gap-3 pt-1 sm:grid-cols-2">
            <div className="rounded-xl border border-white/[0.07] bg-[#0d0e13] p-3.5">
              <div className="font-mono text-[10.5px] text-[#7c8194]">
                NPM TARGET PACKAGE
              </div>
              <div className="mt-1 font-mono text-xs font-semibold text-[#eceef4]">
                {active.npmPackage}
              </div>
            </div>
            <div className="rounded-xl border border-white/[0.07] bg-[#0d0e13] p-3.5">
              <div className="font-mono text-[10.5px] text-[#7c8194]">
                RUST COMPANION CRATE
              </div>
              <div className="mt-1 font-mono text-xs font-semibold text-[#eceef4]">
                {active.companionCrate}
              </div>
            </div>
          </div>
        </div>

        <div className="space-y-4 rounded-xl border border-white/[0.08] bg-[#0d0e13] p-4 sm:p-5">
          <div className="flex items-center justify-between border-b border-white/[0.07] pb-3">
            <span className="font-mono text-[11px] text-[#8e94a7]">
              ENGINE CAPABILITIES
            </span>
            <code className="font-mono text-[11px] text-[#ff967f]">
              {active.cfgFlag}
            </code>
          </div>

          <div className="space-y-2.5 text-xs">
            <div className="flex flex-wrap items-center justify-between gap-2">
              <span className="text-[#a1a5b5]">WebAssembly Bundle Target</span>
              <span className="inline-flex items-center gap-1.5 font-mono text-[#eceef4]">
                {active.wasmSupport ? (
                  <>
                    <CheckCircle2 className="h-3.5 w-3.5 shrink-0 text-[#10b981]" />
                    wasm32-unknown-unknown
                  </>
                ) : (
                  <>
                    <MinusCircle className="h-3.5 w-3.5 shrink-0 text-[#6b7280]" />
                    Desktop only
                  </>
                )}
              </span>
            </div>

            <div className="flex flex-wrap items-center justify-between gap-2">
              <span className="text-[#a1a5b5]">Raw Window Handle</span>
              <span className="inline-flex items-center gap-1.5 font-mono text-[#eceef4]">
                {active.rawWindowHandle ? (
                  <>
                    <CheckCircle2 className="h-3.5 w-3.5 shrink-0 text-[#10b981]" />
                    Supported
                  </>
                ) : (
                  <>
                    <MinusCircle className="h-3.5 w-3.5 shrink-0 text-[#6b7280]" />
                    Headless / DOM
                  </>
                )}
              </span>
            </div>

            <div className="flex flex-wrap items-center justify-between gap-2">
              <span className="text-[#a1a5b5]">120Hz &amp; DevTools Profile</span>
              <span className="inline-flex items-center gap-1.5 font-mono text-[#eceef4]">
                <CheckCircle2 className="h-3.5 w-3.5 shrink-0 text-[#10b981]" />
                <span>{active.runtimeHighlight}</span>
              </span>
            </div>
          </div>

          <div className="pt-1">
            <div className="mb-2 font-mono text-[10.5px] text-[#7c8194]">
              BUNDLE FORMATS
            </div>
            <div className="flex flex-wrap gap-1.5">
              {active.bundles.map((fmt) => (
                <span
                  key={fmt}
                  className="rounded-md border border-white/[0.08] bg-white/[0.03] px-2 py-0.5 font-mono text-[11px] text-[#c8ccd8]"
                >
                  .{fmt}
                </span>
              ))}
            </div>
          </div>
        </div>
      </div>
    </div>
  );
}
