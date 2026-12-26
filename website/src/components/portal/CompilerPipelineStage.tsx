import { useState } from 'react';
import { ENGINE_SPECS, type EngineSpec } from '../../data/site';

export default function CompilerPipelineStage() {
  const [selectedId, setSelectedId] = useState<EngineSpec['id']>('gpui');
  const active =
    ENGINE_SPECS.find((e) => e.id === selectedId) ?? ENGINE_SPECS[0];

  return (
    <div className="dk-surface-deep mx-auto w-full max-w-[1080px] overflow-hidden rounded-2xl">
      {/* Embedded Control Header */}
      <div className="flex flex-wrap items-center justify-between gap-3 border-b border-white/[0.08] bg-[#161922]/90 px-4 py-3 sm:px-5">
        <div className="flex items-center gap-2.5">
          <span className="h-2.5 w-2.5 rounded-full bg-[#e85d3f]" aria-hidden="true" />
          <span className="font-mono text-xs font-medium text-[#d4d7e2]">
            draki build · compile-time partial evaluation
          </span>
        </div>

        <div
          className="inline-flex flex-wrap items-center gap-1 rounded-xl border border-white/[0.08] bg-[#0b0c0f] p-1"
          role="tablist"
          aria-label="Target rendering engine"
        >
          {ENGINE_SPECS.map((engine) => {
            const isSelected = engine.id === selectedId;
            return (
              <button
                key={engine.id}
                type="button"
                role="tab"
                aria-selected={isSelected}
                onClick={() => setSelectedId(engine.id)}
                className={`cursor-pointer rounded-lg px-2.5 py-1 font-mono text-[11px] font-medium transition-colors sm:px-3 ${
                  isSelected
                    ? 'bg-[#e85d3f] text-white'
                    : 'text-[#9ea3b4] hover:bg-white/[0.06] hover:text-white'
                }`}
              >
                {engine.name}
              </button>
            );
          })}
        </div>
      </div>

      {/* Pipeline Visual Grid */}
      <div className="grid gap-5 p-4 sm:p-6 lg:grid-cols-[0.95fr_0.45fr_1.15fr] lg:items-center">
        {/* Source TSX + Rust Contract */}
        <div className="min-w-0 space-y-3">
          <div className="rounded-xl border border-white/[0.08] bg-[#0d0e13] p-3.5">
            <div className="mb-2 flex items-center justify-between font-mono text-[11px] text-[#8e94a7]">
              <span>app/page.tsx</span>
              <span className="text-[#ff967f]">Compile-time TSX</span>
            </div>
            <pre className="m-0 overflow-x-auto font-mono text-[11.5px] leading-relaxed text-[#d4d7e2]">
              <code>{`const [query, setQuery] = useUiState("");
const visible = model.items.filter((it) =>
  it.containsCi(query.trim())
);

return (
  <Column class="gap-3 p-5">
    <Text>{visible.len()} matches</Text>
    <Button onClick={actions.increment}>+</Button>
  </Column>
);`}</code>
            </pre>
          </div>

          <div className="flex items-center justify-between rounded-xl border border-white/[0.07] bg-white/[0.02] px-3.5 py-2.5 font-mono text-[11px]">
            <span className="text-[#9ea3b4]">app/page.rs</span>
            <span className="text-[#34d399]">#[draki_model] · GUI-free Rust</span>
          </div>
        </div>

        {/* Unified SVG Pipeline Bridge */}
        <div className="flex flex-col items-center justify-center py-1">
          {/* Desktop horizontal SVG */}
          <svg
            viewBox="0 0 180 150"
            className="hidden h-36 w-full max-w-[180px] lg:block"
            aria-hidden="true"
          >
            <path
              d="M8 50 C 48 50, 52 75, 90 75"
              stroke="rgba(232,93,63,0.7)"
              strokeWidth="2"
              fill="none"
              className="dk-flow-line"
            />
            <path
              d="M8 108 C 48 108, 52 75, 90 75"
              stroke="rgba(16,185,129,0.65)"
              strokeWidth="2"
              fill="none"
              className="dk-flow-line"
            />
            <path
              d="M90 75 L 172 75"
              stroke="#e85d3f"
              strokeWidth="2.2"
              fill="none"
              className="dk-flow-line"
            />
            <polygon points="174,75 166,70 166,80" fill="#e85d3f" />

            <rect
              x="44"
              y="52"
              width="92"
              height="46"
              rx="10"
              fill="#171a24"
              stroke="rgba(232,93,63,0.5)"
              strokeWidth="1.25"
            />
            <text
              x="90"
              y="72"
              textAnchor="middle"
              fill="#f8f8fa"
              fontSize="10.5"
              fontFamily="JetBrains Mono Variable, monospace"
              fontWeight="600"
            >
              H-Tree IR
            </text>
            <text
              x="90"
              y="87"
              textAnchor="middle"
              fill="#ff967f"
              fontSize="9"
              fontFamily="JetBrains Mono Variable, monospace"
            >
              CSE · Zero JS
            </text>
          </svg>

          {/* Mobile compact vertical badge */}
          <div className="flex items-center gap-2 rounded-full border border-[#e85d3f]/40 bg-[#e85d3f]/12 px-3.5 py-1.5 font-mono text-[11px] text-[#ffb09c] lg:hidden">
            <span>H-Tree IR · Partial Eval · {active.npmPackage}</span>
          </div>
        </div>

        {/* Emitted Native Rust Output */}
        <div className="min-w-0 space-y-3">
          <div className="rounded-xl border border-[#e85d3f]/28 bg-[#0d0e13] p-3.5">
            <div className="mb-2 flex flex-wrap items-center justify-between gap-2 font-mono text-[11px]">
              <span className="text-[#c8ccd8]">src/generated/mod.rs</span>
              <span className="rounded bg-[#e85d3f]/18 px-2 py-0.5 text-[#ff967f]">
                {active.cfgFlag}
              </span>
            </div>
            <pre className="m-0 overflow-x-auto font-mono text-[11.5px] leading-relaxed text-[#eceef4]">
              <code>{active.emittedRust}</code>
            </pre>
          </div>

          <div className="flex flex-wrap items-center justify-between gap-2 rounded-xl border border-white/[0.07] bg-white/[0.02] px-3.5 py-2.5 text-xs">
            <span className="font-mono text-[11px] text-[#9ea3b4]">
              {active.companionCrate}
            </span>
            <div className="flex flex-wrap items-center gap-1.5">
              {active.targets.map((target) => (
                <span
                  key={target}
                  className="rounded-md border border-white/[0.09] bg-white/[0.04] px-2 py-0.5 font-mono text-[10.5px] text-[#d4d7e2]"
                >
                  {target}
                </span>
              ))}
            </div>
          </div>
        </div>
      </div>
    </div>
  );
}
